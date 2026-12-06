//! Lado visor de la conexión FastVNC.
//!
//! Seguridad: la contraseña solo se envía después de verificar que la huella del
//! certificado coincide con la guardada. Si no hay huella guardada, la conexión
//! se corta tras el handshake TLS y se devuelve la huella para que el usuario la confirme.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

/// Transferencia de archivos (el crate común, reexportado para la sonda y el visor).
pub use fastvnc_archivos as archivos;
pub mod escaneo;
mod verificador;
pub mod wol;

use fastvnc_protocolo::{
    Autenticar, ErrorProtocolo, Hola, InicioSesion, MaquinaEstados, Mensaje, VERSION_PROTOCOLO,
    escribir_mensaje, leer_mensaje,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
pub use verificador::huella;

const TIEMPO_CONEXION: Duration = Duration::from_secs(8);

pub struct OpcionesConexion {
    pub host: String,
    pub puerto: u16,
    pub contrasena: String,
    /// Huella SHA-256 (`AB:CD:...`) guardada de una conexión anterior.
    pub huella_esperada: Option<String>,
    pub nombre_visor: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorConexion {
    #[error("No se pudo conectar a {0}. {1}")]
    Red(String, std::io::Error),
    #[error("El equipo no responde. Revisa que esté encendido y en la misma red.")]
    TiempoAgotado,
    #[error("Servidor nuevo. Confirma su huella para continuar.")]
    HuellaDesconocida(String),
    #[error("La huella del servidor cambió. Puede ser otro equipo; verifícala antes de continuar.")]
    HuellaCambiada { esperada: String, recibida: String },
    #[error("Falló la conexión segura: {0}")]
    Tls(std::io::Error),
    #[error(
        "Ese puerto es un servidor VNC, no FastVNC. Conéctate al puerto de fastvnc-servidor (por defecto 5950)."
    )]
    EsVnc,
    #[error("{0}")]
    Rechazada(String),
    #[error("Sesión cerrada por el servidor: {0}")]
    CerradaPorServidor(String),
    #[error("Respuesta inesperada del servidor: {0}")]
    Protocolo(#[from] ErrorProtocolo),
    #[error("Se perdió la conexión: {0}")]
    Io(#[from] std::io::Error),
}

/// Sesión establecida: autenticada y con `InicioSesion` recibido.
pub struct Conexion {
    pub inicio: InicioSesion,
    pub nombre_servidor: String,
    /// Bits de `fastvnc_protocolo::capacidades` anunciados por el servidor.
    pub capacidades: u32,
    pub huella: String,
    pub lector: LectorSesion,
    pub escritor: EscritorSesion,
}

pub struct LectorSesion {
    lector: ReadHalf<TlsStream<TcpStream>>,
    maquina: MaquinaEstados,
}

impl LectorSesion {
    /// Siguiente mensaje del servidor, validado por la máquina de estados.
    /// No es seguro cancelarlo a mitad: úsalo desde una tarea dedicada.
    pub async fn siguiente(&mut self) -> Result<Mensaje, ErrorProtocolo> {
        let m = leer_mensaje(&mut self.lector).await?;
        self.maquina.recibir(&m)?;
        Ok(m)
    }
}

pub struct EscritorSesion {
    escritor: WriteHalf<TlsStream<TcpStream>>,
}

impl EscritorSesion {
    pub async fn enviar(&mut self, mensaje: &Mensaje) -> Result<(), ErrorProtocolo> {
        escribir_mensaje(&mut self.escritor, mensaje).await?;
        self.escritor.flush().await?;
        Ok(())
    }

    pub async fn cerrar(&mut self) {
        let _ = self.escritor.shutdown().await;
    }
}

/// Un servidor VNC (RFB) saluda primero con `RFB xxx.yyy\n` (12 bytes).
pub async fn es_vnc(destino: &str) -> bool {
    use tokio::io::AsyncReadExt;
    let prueba = async {
        let mut tcp = TcpStream::connect(destino).await.ok()?;
        let mut saludo = [0u8; 12];
        tcp.read_exact(&mut saludo).await.ok()?;
        Some(es_saludo_rfb(&saludo))
    };
    matches!(
        tokio::time::timeout(Duration::from_millis(1500), prueba).await,
        Ok(Some(true))
    )
}

fn es_saludo_rfb(saludo: &[u8; 12]) -> bool {
    saludo.starts_with(b"RFB ") && saludo[11] == b'\n'
}

pub async fn conectar(opciones: OpcionesConexion) -> Result<Conexion, ErrorConexion> {
    tokio::time::timeout(TIEMPO_CONEXION, conectar_sin_limite(opciones))
        .await
        .map_err(|_| ErrorConexion::TiempoAgotado)?
}

async fn conectar_sin_limite(opciones: OpcionesConexion) -> Result<Conexion, ErrorConexion> {
    let destino = format!("{}:{}", opciones.host, opciones.puerto);
    let tcp = TcpStream::connect(&destino)
        .await
        .map_err(|e| ErrorConexion::Red(destino.clone(), e))?;
    let _ = tcp.set_nodelay(true);

    let vista = Arc::new(Mutex::new(None::<String>));
    let config =
        verificador::configuracion_cliente(opciones.huella_esperada.clone(), vista.clone());
    let nombre = rustls::pki_types::ServerName::try_from("fastvnc")
        .map_err(|e| ErrorConexion::Rechazada(e.to_string()))?;
    let resultado_tls = TlsConnector::from(config).connect(nombre, tcp).await;
    let recibida = vista.lock().ok().and_then(|g| g.clone());

    let tls = match (resultado_tls, &opciones.huella_esperada, recibida) {
        (Ok(tls), Some(_), Some(h)) => (tls, h),
        (Ok(_), None, Some(h)) => return Err(ErrorConexion::HuellaDesconocida(h)),
        (Err(_), Some(esperada), Some(recibida)) if !esperada.eq_ignore_ascii_case(&recibida) => {
            return Err(ErrorConexion::HuellaCambiada {
                esperada: esperada.clone(),
                recibida,
            });
        }
        (Err(e), _, _) => {
            // Solo tras un fallo TLS: no suma tiempo a las conexiones normales.
            if es_vnc(&destino).await {
                return Err(ErrorConexion::EsVnc);
            }
            return Err(ErrorConexion::Tls(e));
        }
        (Ok(_), _, None) => {
            return Err(ErrorConexion::Rechazada(
                "el servidor no presentó certificado".into(),
            ));
        }
    };
    let (tls, huella) = tls;

    let (mut lector, mut escritor) = tokio::io::split(tls);
    let mut maquina = MaquinaEstados::para_visor();

    escribir_mensaje(
        &mut escritor,
        &Mensaje::Hola(Hola {
            version: VERSION_PROTOCOLO,
            nombre: opciones.nombre_visor.clone(),
            // Pide las estadísticas del servidor; uno anterior ignora el bit.
            capacidades: fastvnc_protocolo::capacidades::ESTADISTICAS
                | fastvnc_protocolo::capacidades::MONITORES
                | fastvnc_protocolo::capacidades::ARCHIVOS
                | fastvnc_protocolo::capacidades::EXPLORAR
                | fastvnc_protocolo::capacidades::PAUSA_VIDEO,
        }),
    )
    .await?;
    escritor.flush().await?;
    let hola = leer_mensaje(&mut lector).await?;
    maquina.recibir(&hola)?;
    let Mensaje::Hola(hola) = hola else {
        unreachable_protocolo()?
    };

    escribir_mensaje(
        &mut escritor,
        &Mensaje::Autenticar(Autenticar {
            contrasena: opciones.contrasena,
        }),
    )
    .await?;
    escritor.flush().await?;
    let resultado = leer_mensaje(&mut lector).await?;
    if let Mensaje::Adios(a) = &resultado {
        return Err(ErrorConexion::CerradaPorServidor(a.motivo.clone()));
    }
    maquina.recibir(&resultado)?;
    match resultado {
        Mensaje::ResultadoAuth(r) if r.aceptado => {}
        Mensaje::ResultadoAuth(r) => return Err(ErrorConexion::Rechazada(r.mensaje)),
        _ => unreachable_protocolo()?,
    }

    let inicio = leer_mensaje(&mut lector).await?;
    if let Mensaje::Adios(a) = &inicio {
        return Err(ErrorConexion::CerradaPorServidor(a.motivo.clone()));
    }
    maquina.recibir(&inicio)?;
    let Mensaje::InicioSesion(inicio) = inicio else {
        unreachable_protocolo()?
    };

    Ok(Conexion {
        inicio,
        nombre_servidor: hola.nombre,
        capacidades: hola.capacidades,
        huella,
        lector: LectorSesion { lector, maquina },
        escritor: EscritorSesion { escritor },
    })
}

/// La máquina de estados ya garantiza el tipo; esto solo cubre el caso imposible sin `panic!`.
fn unreachable_protocolo<T>() -> Result<T, ErrorConexion> {
    Err(ErrorConexion::Rechazada(
        "respuesta inesperada del servidor".into(),
    ))
}

#[cfg(test)]
mod pruebas_vnc {
    use super::*;

    #[test]
    fn reconoce_el_saludo_rfb() {
        assert!(es_saludo_rfb(b"RFB 003.008\n"));
        assert!(!es_saludo_rfb(
            b"\x16\x03\x03\x00\x00\x00\x00\x00\x00\x00\x00\x00"
        ));
        assert!(!es_saludo_rfb(b"HTTP/1.1 400"));
    }

    #[tokio::test]
    async fn detecta_un_puerto_vnc() {
        use tokio::io::AsyncWriteExt;
        let escucha = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let destino = escucha.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = escucha.accept().await {
                let _ = s.write_all(b"RFB 003.008\n").await;
            }
        });
        let error = conectar(OpcionesConexion {
            host: "127.0.0.1".into(),
            puerto: destino.rsplit(':').next().unwrap().parse().unwrap(),
            contrasena: String::new(),
            huella_esperada: None,
            nombre_visor: "prueba".into(),
        })
        .await
        .err()
        .unwrap();
        assert!(matches!(error, ErrorConexion::EsVnc), "{error}");
    }
}
