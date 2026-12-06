#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
//! Descubrimiento de servidores FastVNC en la LAN con mDNS / DNS-SD (ADR-021).
//!
//! El servidor se anuncia como `_fastvnc._tcp` en la IP en la que escucha; el visor busca
//! ese servicio y lista lo que encuentra. El anuncio solo lleva datos públicos (nombre,
//! tipo de fuente y el inicio de la huella TLS): nunca la contraseña. La huella completa
//! se sigue verificando al conectar.
//!
//! Lo que llega de la red se limita en tamaño y cantidad: cualquier equipo de la LAN puede
//! anunciar lo que quiera.

use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Tipo de servicio DNS-SD.
pub const SERVICIO: &str = "_fastvnc._tcp.local.";
/// Versión del formato del anuncio (clave `v`).
const VERSION_ANUNCIO: &str = "1";
/// Máximo de equipos que guarda una búsqueda.
const EQUIPOS_MAXIMO: usize = 256;
/// Largo máximo, en caracteres, de cada texto recibido.
const TEXTO_MAXIMO: usize = 64;
/// Caracteres de la huella que viajan en el anuncio (`AB:CD:EF:12`).
const HUELLA_CORTA: usize = 11;
/// Vigencia del anuncio en las cachés de la red.
const TTL_SEGUNDOS: u32 = 120;

/// Qué muestra el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoFuente {
    Windows,
    X11,
    Vnc,
}

impl TipoFuente {
    fn clave(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::X11 => "x11",
            Self::Vnc => "vnc",
        }
    }
}

/// Un servidor encontrado en la red.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Equipo {
    pub nombre: String,
    pub ip: IpAddr,
    pub puerto: u16,
    /// `windows`, `x11`, `vnc` u otro texto si el servidor es más nuevo.
    pub fuente: String,
    /// Inicio de la huella TLS anunciada (solo orientativo).
    pub huella_corta: String,
}

fn recortar(texto: &str) -> String {
    texto
        .chars()
        .filter(|c| !c.is_control())
        .take(TEXTO_MAXIMO)
        .collect()
}

/// Nombre de host mDNS propio de FastVNC, para no chocar con el del sistema.
fn nombre_host(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let limpio = limpio.trim_matches('-');
    if limpio.is_empty() {
        "fastvnc.local.".into()
    } else {
        format!("fastvnc-{limpio}.local.")
    }
}

/// El servidor anunciado. Al soltarlo, se retira el anuncio.
pub struct Anuncio {
    daemon: ServiceDaemon,
    nombre_completo: String,
}

impl Anuncio {
    /// Anuncia el servidor en la interfaz de `ip`.
    pub fn nuevo(
        nombre_equipo: &str,
        ip: IpAddr,
        puerto: u16,
        fuente: TipoFuente,
        huella: &str,
    ) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS no disponible: {e}"))?;
        // Solo la interfaz de escucha: no se anuncia en otras redes del equipo.
        let interfaz = if ip.is_loopback() {
            IfKind::LoopbackV4
        } else {
            IfKind::Addr(ip)
        };
        daemon
            .disable_interface(IfKind::All)
            .and_then(|()| daemon.enable_interface(interfaz))
            .map_err(|e| format!("mDNS: no se pudo elegir la interfaz: {e}"))?;
        let nombre = recortar(nombre_equipo);
        let instancia: String = format!("{nombre} {puerto}").chars().take(60).collect();
        let huella_corta: String = huella.chars().take(HUELLA_CORTA).collect();
        let propiedades = [
            ("v", VERSION_ANUNCIO),
            ("nombre", nombre.as_str()),
            ("fuente", fuente.clave()),
            ("huella", huella_corta.as_str()),
        ];
        let mut info = ServiceInfo::new(
            SERVICIO,
            &instancia,
            &nombre_host(&nombre),
            ip,
            puerto,
            &propiedades[..],
        )
        .map_err(|e| format!("mDNS: anuncio inválido: {e}"))?;
        // Si el servidor se cae sin despedirse, desaparece de las listas en 2 minutos
        // (el valor por defecto de DNS-SD es más de una hora).
        info.set_other_ttl(TTL_SEGUNDOS)
            .and_then(|()| info.set_host_ttl(TTL_SEGUNDOS))
            .map_err(|e| format!("mDNS: TTL inválido: {e}"))?;
        let nombre_completo = info.get_fullname().to_string();
        daemon
            .register(info)
            .map_err(|e| format!("mDNS: no se pudo anunciar: {e}"))?;
        Ok(Self {
            daemon,
            nombre_completo,
        })
    }
}

impl Drop for Anuncio {
    fn drop(&mut self) {
        // Avisa a la red que el servidor se fue y espera un poco a que salga el aviso.
        if let Ok(rx) = self.daemon.unregister(&self.nombre_completo) {
            let _ = rx.recv_timeout(Duration::from_millis(500));
        }
        let _ = self.daemon.shutdown();
    }
}

/// Búsqueda continua de servidores. Al soltarla, se detiene.
pub struct Busqueda {
    daemon: ServiceDaemon,
    equipos: Arc<Mutex<HashMap<String, Equipo>>>,
}

impl Busqueda {
    pub fn iniciar() -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS no disponible: {e}"))?;
        let rx = daemon
            .browse(SERVICIO)
            .map_err(|e| format!("mDNS: no se pudo buscar: {e}"))?;
        let equipos = Arc::new(Mutex::new(HashMap::new()));
        let compartidos = equipos.clone();
        std::thread::Builder::new()
            .name("descubrimiento".into())
            .spawn(move || {
                // Termina cuando el daemon se apaga y el canal se cierra.
                while let Ok(evento) = rx.recv() {
                    let mut mapa = compartidos.lock().unwrap_or_else(|e| e.into_inner());
                    aplicar(&mut mapa, evento);
                }
            })
            .map_err(|e| format!("no se pudo iniciar la búsqueda: {e}"))?;
        Ok(Self { daemon, equipos })
    }

    /// Equipos vistos ahora, ordenados por nombre.
    pub fn equipos(&self) -> Vec<Equipo> {
        let mapa = self.equipos.lock().unwrap_or_else(|e| e.into_inner());
        let mut lista: Vec<Equipo> = mapa.values().cloned().collect();
        lista.sort_by_key(|e| e.nombre.to_lowercase());
        lista
    }
}

impl Drop for Busqueda {
    fn drop(&mut self) {
        let _ = self.daemon.stop_browse(SERVICIO);
        let _ = self.daemon.shutdown();
    }
}

fn aplicar(mapa: &mut HashMap<String, Equipo>, evento: ServiceEvent) {
    match evento {
        ServiceEvent::ServiceResolved(s) => {
            let texto = |clave: &str| s.get_property_val_str(clave).map(recortar);
            // Preferimos IPv4: es la que usa la escucha del servidor.
            let mut ips: Vec<IpAddr> = s.get_addresses().iter().map(|ip| ip.to_ip_addr()).collect();
            ips.sort_by_key(|ip| (!ip.is_ipv4(), *ip));
            let Some(ip) = ips.first().copied() else {
                return;
            };
            if !mapa.contains_key(&s.fullname) && mapa.len() >= EQUIPOS_MAXIMO {
                return;
            }
            let equipo = Equipo {
                nombre: texto("nombre")
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| recortar(&s.fullname)),
                ip,
                puerto: s.port,
                fuente: texto("fuente").unwrap_or_default(),
                huella_corta: texto("huella").unwrap_or_default(),
            };
            mapa.insert(s.fullname.clone(), equipo);
        }
        ServiceEvent::ServiceRemoved(_, nombre_completo) => {
            mapa.remove(&nombre_completo);
        }
        _ => {}
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::time::Instant;

    #[test]
    fn nombre_de_host_seguro() {
        assert_eq!(nombre_host("ROOT"), "fastvnc-root.local.");
        assert_eq!(nombre_host("Mi PC ñ.1"), "fastvnc-mi-pc---1.local.");
        assert_eq!(nombre_host("ññ"), "fastvnc.local.");
    }

    #[test]
    fn recorta_textos_recibidos() {
        assert_eq!(recortar("a\u{0}b\nc"), "abc");
        assert_eq!(recortar(&"x".repeat(500)).len(), TEXTO_MAXIMO);
    }

    /// Anuncia y busca en el mismo equipo por loopback.
    #[test]
    fn anuncia_y_descubre() {
        let ip: IpAddr = [127, 0, 0, 1].into();
        let _anuncio = Anuncio::nuevo(
            "Equipo de prueba",
            ip,
            5987,
            TipoFuente::X11,
            "AB:CD:EF:12:34",
        )
        .unwrap();
        let busqueda = Busqueda::iniciar().unwrap();
        let limite = Instant::now() + Duration::from_secs(10);
        let encontrado = loop {
            if let Some(e) = busqueda.equipos().into_iter().find(|e| e.puerto == 5987) {
                break e;
            }
            assert!(Instant::now() < limite, "no se descubrió el anuncio");
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(encontrado.nombre, "Equipo de prueba");
        assert_eq!(encontrado.fuente, "x11");
        assert_eq!(encontrado.huella_corta, "AB:CD:EF:12");
    }
}
