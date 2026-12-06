//! Barrido de la red local en busca de servidores VNC sin FastVNC (ADR-024).
//!
//! Los servidores FastVNC se anuncian por mDNS; un VNC cualquiera no, así que se buscan
//! abriendo los puertos VNC habituales de cada equipo de las redes locales. Por cada puerto
//! abierto se lee el saludo `RFB` y los métodos de seguridad, y se cierra la conexión antes
//! de iniciar sesión: no expulsa a otros visores ni ocupa el servidor.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Puertos que se prueban: los de QEMU/libvirt y la mayoría de servidores VNC (5900 + n).
pub const PUERTOS_VNC: std::ops::RangeInclusive<u16> = 5900..=5920;
/// Conexiones abiertas a la vez.
const SIMULTANEAS: usize = 1024;
/// Espera para abrir un puerto: en la LAN un equipo responde en milisegundos.
const ESPERA_CONEXION: Duration = Duration::from_millis(300);
/// Espera para el saludo y los métodos de seguridad.
const ESPERA_SALUDO: Duration = Duration::from_millis(1500);
/// Límite de resultados: protege la UI en redes raras.
const MAXIMO_RESULTADOS: usize = 256;
/// Máximo de métodos de seguridad que se leen (RFB usa un byte de longitud).
const MAXIMO_TIPOS: usize = 32;

/// Qué pide el servidor VNC para entrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeguridadVnc {
    /// Ofrece entrar sin contraseña (tipo None).
    SinContrasena,
    /// Pide la contraseña VNC clásica.
    ConContrasena,
    /// Solo ofrece métodos que el modo compatibilidad no soporta (VeNCrypt, ARD...).
    NoSoportada,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VncEncontrado {
    pub ip: Ipv4Addr,
    pub puerto: u16,
    pub seguridad: SeguridadVnc,
    /// Métodos de seguridad que ofrece el servidor (números RFB), para explicar un «no soportado».
    pub metodos: Vec<u8>,
    /// Motivo que envía el servidor cuando rechaza la conexión antes de elegir método.
    pub motivo: Option<String>,
}

/// Lo que se averigua de un puerto VNC sin iniciar sesión.
struct Sondeo {
    seguridad: SeguridadVnc,
    metodos: Vec<u8>,
    motivo: Option<String>,
}

/// Largo máximo del motivo de rechazo que se lee.
const MAXIMO_MOTIVO: u32 = 512;

/// Direcciones a barrer: la red /24 de cada IPv4 local (sin loopback ni 169.254.x.x).
/// Una red más grande que /24 se limita a la /24 propia para que el barrido sea breve.
pub fn direcciones_locales() -> Vec<Ipv4Addr> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut redes: Vec<(Ipv4Addr, u8)> = interfaces
        .iter()
        .filter_map(|i| match &i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => {
                Some((v4.ip, prefijo(v4.netmask)))
            }
            _ => None,
        })
        .collect();
    redes.sort();
    redes.dedup();
    let mut direcciones: Vec<Ipv4Addr> = redes
        .into_iter()
        .flat_map(|(ip, prefijo)| hosts_de(ip, prefijo))
        .collect();
    direcciones.sort();
    direcciones.dedup();
    direcciones
}

/// Prefijo más corto que se acepta al escribir una red a mano (/20: 4094 equipos).
const PREFIJO_MINIMO_MANUAL: u8 = 20;
/// Equipos como máximo en una búsqueda manual.
const MAXIMO_HOSTS_MANUAL: usize = 8192;
/// Puertos como máximo en una búsqueda manual.
const MAXIMO_PUERTOS_MANUAL: u16 = 64;

/// Interpreta las redes escritas por el usuario: `192.168.100.0/24`, o una IP suelta,
/// separadas por comas, espacios o saltos de línea.
pub fn parsear_redes(texto: &str) -> Result<Vec<Ipv4Addr>, String> {
    let mut direcciones = Vec::new();
    for parte in texto.split([',', ' ', ';', '\n']).filter(|p| !p.is_empty()) {
        let (ip, prefijo) = match parte.split_once('/') {
            Some((ip, n)) => (
                ip,
                n.parse::<u8>()
                    .map_err(|_| format!("«{parte}»: el prefijo debe ser un número"))?,
            ),
            None => (parte, 32),
        };
        let ip: Ipv4Addr = ip
            .parse()
            .map_err(|_| format!("«{parte}» no es una red válida (ejemplo: 192.168.100.0/24)"))?;
        if !(PREFIJO_MINIMO_MANUAL..=32).contains(&prefijo) {
            return Err(format!(
                "«{parte}»: usa un prefijo entre /{PREFIJO_MINIMO_MANUAL} y /32"
            ));
        }
        direcciones.extend(hosts_en(ip, prefijo));
        if direcciones.len() > MAXIMO_HOSTS_MANUAL {
            return Err(format!(
                "Demasiados equipos: el máximo es {MAXIMO_HOSTS_MANUAL}"
            ));
        }
    }
    direcciones.sort();
    direcciones.dedup();
    if direcciones.is_empty() {
        return Err("Escribe al menos una red".into());
    }
    Ok(direcciones)
}

/// Interpreta los puertos escritos por el usuario: `5900-5920` o `5905`.
pub fn parsear_puertos(texto: &str) -> Result<std::ops::RangeInclusive<u16>, String> {
    let texto = texto.trim();
    let (ini, fin) = texto.split_once('-').unwrap_or((texto, texto));
    let leer = |t: &str| {
        t.trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p >= 1)
            .ok_or_else(|| format!("«{texto}» no es un puerto o rango válido (ejemplo: 5900-5920)"))
    };
    let (ini, fin) = (leer(ini)?, leer(fin)?);
    if fin < ini {
        return Err("El rango de puertos está al revés".into());
    }
    if fin - ini >= MAXIMO_PUERTOS_MANUAL {
        return Err(format!("Máximo {MAXIMO_PUERTOS_MANUAL} puertos"));
    }
    Ok(ini..=fin)
}

fn prefijo(mascara: Ipv4Addr) -> u8 {
    // Una máscara válida es una serie de unos: se cuentan.
    u32::from(mascara).leading_ones().min(32) as u8
}

/// Equipos de la red de `ip` (sin la dirección de red ni la de difusión), como mucho la /24.
fn hosts_de(ip: Ipv4Addr, prefijo: u8) -> Vec<Ipv4Addr> {
    hosts_en(ip, prefijo.clamp(24, 32))
}

/// Equipos de la red `ip/prefijo` (sin la dirección de red ni la de difusión).
fn hosts_en(ip: Ipv4Addr, prefijo: u8) -> Vec<Ipv4Addr> {
    if prefijo >= 31 {
        return vec![ip];
    }
    let bits_host = 32 - u32::from(prefijo);
    let mascara = u32::MAX << bits_host;
    let red = u32::from(ip) & mascara;
    let difusion = red | !mascara;
    (red + 1..difusion).map(Ipv4Addr::from).collect()
}

/// Barre `direcciones` × `puertos` y devuelve los servidores VNC que respondieron,
/// ordenados por IP y puerto.
pub async fn buscar_vnc(
    direcciones: &[Ipv4Addr],
    puertos: std::ops::RangeInclusive<u16>,
) -> Vec<VncEncontrado> {
    let limite = Arc::new(tokio::sync::Semaphore::new(SIMULTANEAS));
    let mut tareas = tokio::task::JoinSet::new();
    for &ip in direcciones {
        for puerto in puertos.clone() {
            let limite = Arc::clone(&limite);
            tareas.spawn(async move {
                let _permiso = limite.acquire_owned().await.ok()?;
                let sondeo = sondear(SocketAddr::new(IpAddr::V4(ip), puerto)).await?;
                Some(VncEncontrado {
                    ip,
                    puerto,
                    seguridad: sondeo.seguridad,
                    metodos: sondeo.metodos,
                    motivo: sondeo.motivo,
                })
            });
        }
    }
    let mut encontrados = Vec::new();
    while let Some(resultado) = tareas.join_next().await {
        if let Ok(Some(vnc)) = resultado
            && encontrados.len() < MAXIMO_RESULTADOS
        {
            encontrados.push(vnc);
        }
    }
    encontrados.sort_by_key(|v| (v.ip, v.puerto));
    encontrados
}

/// Abre el puerto y, si es un VNC, lee qué seguridad pide. `None` si no es un VNC.
async fn sondear(destino: SocketAddr) -> Option<Sondeo> {
    let mut tcp = tokio::time::timeout(ESPERA_CONEXION, TcpStream::connect(destino))
        .await
        .ok()?
        .ok()?;
    let seguridad = tokio::time::timeout(ESPERA_SALUDO, leer_seguridad(&mut tcp))
        .await
        .ok()?;
    // Se cierra antes del ClientInit: para el servidor es un cliente que se fue.
    let _ = tcp.shutdown().await;
    seguridad
}

async fn leer_seguridad<S: AsyncReadExt + AsyncWriteExt + Unpin>(s: &mut S) -> Option<Sondeo> {
    let mut saludo = [0u8; 12];
    s.read_exact(&mut saludo).await.ok()?;
    if !super::es_saludo_rfb(&saludo) {
        return None;
    }
    let menor = std::str::from_utf8(&saludo[8..11])
        .ok()?
        .parse::<u16>()
        .ok()?;
    let mayor = std::str::from_utf8(&saludo[4..7])
        .ok()?
        .parse::<u16>()
        .ok()?;
    if mayor == 3 && menor < 7 {
        // RFB 3.3: el servidor elige el método y lo envía como u32.
        s.write_all(b"RFB 003.003\n").await.ok()?;
        let tipo = s.read_u32().await.ok()?;
        let metodos = vec![u8::try_from(tipo).unwrap_or(0)];
        let motivo = if tipo == 0 {
            leer_motivo(s).await
        } else {
            None
        };
        return Some(Sondeo {
            seguridad: clasificar(&metodos),
            metodos,
            motivo,
        });
    }
    s.write_all(b"RFB 003.008\n").await.ok()?;
    let cantidad = usize::from(s.read_u8().await.ok()?);
    if cantidad == 0 {
        // El servidor rechaza la conexión (envía un motivo): existe pero no deja entrar.
        return Some(Sondeo {
            seguridad: SeguridadVnc::NoSoportada,
            metodos: Vec::new(),
            motivo: leer_motivo(s).await,
        });
    }
    let mut tipos = vec![0u8; cantidad.min(MAXIMO_TIPOS)];
    s.read_exact(&mut tipos).await.ok()?;
    Some(Sondeo {
        seguridad: clasificar(&tipos),
        metodos: tipos,
        motivo: None,
    })
}

/// Motivo de rechazo (u32 de largo + texto). Si es muy largo o no llega, se omite.
async fn leer_motivo<S: AsyncReadExt + Unpin>(s: &mut S) -> Option<String> {
    let largo = s.read_u32().await.ok()?;
    if largo == 0 || largo > MAXIMO_MOTIVO {
        return None;
    }
    let mut texto = vec![0u8; largo as usize];
    s.read_exact(&mut texto).await.ok()?;
    let texto = String::from_utf8_lossy(&texto).trim().to_owned();
    (!texto.is_empty()).then_some(texto)
}

/// Mismo criterio que el puente: None se prefiere si no hay contraseña.
fn clasificar(tipos: &[u8]) -> SeguridadVnc {
    if tipos.contains(&1) {
        SeguridadVnc::SinContrasena
    } else if tipos.contains(&2) {
        SeguridadVnc::ConContrasena
    } else {
        SeguridadVnc::NoSoportada
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use tokio::net::TcpListener;

    /// VNC falso que ofrece `tipos` y cuenta si alguien llegó a enviar ClientInit.
    async fn vnc_falso(version: &'static [u8; 12], tipos: &'static [u8]) -> u16 {
        let escucha = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = escucha.accept().await {
                tokio::spawn(async move {
                    s.write_all(version).await.ok()?;
                    let mut v = [0u8; 12];
                    s.read_exact(&mut v).await.ok()?;
                    if &v == b"RFB 003.003\n" {
                        s.write_u32(u32::from(tipos[0])).await.ok()?;
                    } else {
                        s.write_all(&[tipos.len() as u8]).await.ok()?;
                        s.write_all(tipos).await.ok()?;
                    }
                    // El barrido no debe elegir método: solo cierra.
                    let mut resto = [0u8; 1];
                    assert_eq!(s.read(&mut resto).await.ok()?, 0, "el barrido no cierra");
                    Some(())
                });
            }
        });
        puerto
    }

    #[tokio::test]
    async fn clasifica_la_seguridad_de_cada_vnc() {
        let sin = vnc_falso(b"RFB 003.008\n", &[1]).await;
        let con = vnc_falso(b"RFB 003.008\n", &[2]).await;
        let ambos = vnc_falso(b"RFB 003.008\n", &[2, 1]).await;
        let otro = vnc_falso(b"RFB 003.008\n", &[19]).await;
        let viejo = vnc_falso(b"RFB 003.003\n", &[2]).await;
        let local = Ipv4Addr::LOCALHOST;
        // Puerto por puerto: en Linux los puertos efímeros quedan muy separados y un rango
        // que los abarque a todos tocaría otros servicios del equipo.
        let de = async |p: u16| {
            buscar_vnc(&[local], p..=p)
                .await
                .into_iter()
                .find(|v| v.puerto == p)
                .map(|v| v.seguridad)
        };
        assert_eq!(de(sin).await, Some(SeguridadVnc::SinContrasena));
        assert_eq!(de(con).await, Some(SeguridadVnc::ConContrasena));
        assert_eq!(de(ambos).await, Some(SeguridadVnc::SinContrasena));
        assert_eq!(de(otro).await, Some(SeguridadVnc::NoSoportada));
        assert_eq!(de(viejo).await, Some(SeguridadVnc::ConContrasena));
    }

    #[tokio::test]
    async fn ignora_puertos_que_no_son_vnc() {
        let escucha = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = escucha.accept().await {
                let _ = s.write_all(b"HTTP/1.1 400\r\n\r\n").await;
            }
        });
        assert!(
            buscar_vnc(&[Ipv4Addr::LOCALHOST], puerto..=puerto)
                .await
                .is_empty()
        );
    }

    #[test]
    fn interpreta_redes_y_puertos_escritos() {
        let r = parsear_redes("192.168.100.0/24, 10.0.0.5").unwrap();
        assert_eq!(r.len(), 255);
        assert!(r.contains(&Ipv4Addr::new(10, 0, 0, 5)));
        assert!(parsear_redes("192.168.0.0/16").is_err());
        assert!(parsear_redes("hola").is_err());
        assert!(parsear_redes("  ").is_err());
        assert_eq!(parsear_puertos("5900-5920").unwrap(), 5900..=5920);
        assert_eq!(parsear_puertos("5905").unwrap(), 5905..=5905);
        assert!(parsear_puertos("5920-5900").is_err());
        assert!(parsear_puertos("1-5000").is_err());
        assert!(parsear_puertos("0").is_err());
    }

    #[test]
    fn redes_se_limitan_a_la_24() {
        let ip = Ipv4Addr::new(192, 168, 100, 18);
        let hosts = hosts_de(ip, 24);
        assert_eq!(hosts.len(), 254);
        assert_eq!(hosts[0], Ipv4Addr::new(192, 168, 100, 1));
        assert_eq!(hosts[253], Ipv4Addr::new(192, 168, 100, 254));
        // Una /16 se reduce a la /24 propia.
        assert_eq!(hosts_de(ip, 16), hosts);
        // Una /28: 14 equipos.
        assert_eq!(hosts_de(ip, 28).len(), 14);
        assert_eq!(prefijo(Ipv4Addr::new(255, 255, 255, 0)), 24);
    }
}
