//! Puente local del modo compatibilidad (ADR-023).
//!
//! Permite que FastVNC Visor muestre un servidor VNC cualquiera (sin fastvnc-servidor del
//! otro lado): el visor arranca este puente en su propio proceso, que lee el VNC y lo sirve
//! como un servidor FastVNC más en `127.0.0.1`, con un certificado y una contraseña de un
//! solo uso que no se guardan en disco. El visor se conecta a él como a cualquier servidor.
//!
//! La conexión entre el visor y el VNC remoto viaja sin cifrar: es la del protocolo VNC.

use crate::config::{ConfigFuente, ConfigVideo, Configuracion};
use crate::fuentes::rfb::FuenteRfb;
use crate::fuentes::{ErrorFuente, FuentePantalla};
use crate::seguridad::contrasena::HashContrasena;
use crate::seguridad::filtro::LimitadorIntentos;
use crate::seguridad::tls::IdentidadTls;
use crate::sesion::EstadoServidor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// Fps máximos del puente: la imagen llega sin comprimir por VNC y se codifica por CPU.
const FPS_PUENTE: u16 = 30;

#[derive(Debug, thiserror::Error)]
pub enum ErrorPuente {
    #[error("No se pudo conectar al VNC: {0}")]
    Red(String),
    #[error("Este VNC pide contraseña.")]
    FaltaContrasena,
    #[error("Contraseña VNC incorrecta.")]
    Contrasena,
    #[error(
        "Este VNC pide un método no soportado ({0}). Activa en él la autenticación VNC clásica."
    )]
    NoSoportado(String),
    #[error("{0}")]
    Otro(String),
}

impl From<ErrorFuente> for ErrorPuente {
    fn from(e: ErrorFuente) -> Self {
        match e {
            ErrorFuente::Conexion(io) => Self::Red(io.to_string()),
            ErrorFuente::TiempoAgotado => Self::Red("no respondió a tiempo".into()),
            ErrorFuente::SinContrasena(_) => Self::FaltaContrasena,
            ErrorFuente::AutenticacionRechazada => Self::Contrasena,
            ErrorFuente::SeguridadNoSoportada(tipos) => Self::NoSoportado(tipos),
            otro => Self::Otro(otro.to_string()),
        }
    }
}

/// Puente en marcha. Al soltarlo deja de aceptar conexiones.
pub struct PuenteLocal {
    /// Puerto en `127.0.0.1` al que debe conectarse el visor.
    pub puerto: u16,
    /// Contraseña de un solo uso del puente.
    pub contrasena: String,
    /// Huella TLS del certificado de un solo uso (el visor la confía sin preguntar).
    pub huella: String,
    tarea: tokio::task::JoinHandle<()>,
}

impl Drop for PuenteLocal {
    fn drop(&mut self) {
        self.tarea.abort();
    }
}

/// Comprueba que el VNC responde y acepta la contraseña, y arranca el puente.
///
/// Debe llamarse dentro de un runtime tokio multihilo (el de Tauri lo es).
pub async fn iniciar(
    host: &str,
    puerto: u16,
    contrasena: Option<String>,
) -> Result<PuenteLocal, ErrorPuente> {
    // Prueba previa: así un error de contraseña o de seguridad llega claro al visor, en vez
    // de un cierre genérico de la sesión.
    let prueba = FuenteRfb {
        host: host.to_string(),
        puerto,
        contrasena: contrasena.clone(),
    }
    .iniciar()
    .await?;
    let nombre_pantalla = prueba.nombre.clone();
    prueba.tarea.abort();
    drop(prueba);

    let (identidad, secreto) =
        IdentidadTls::temporal().map_err(|e| ErrorPuente::Otro(e.to_string()))?;
    let hash =
        HashContrasena::desde_contrasena(&secreto).map_err(|e| ErrorPuente::Otro(e.to_string()))?;
    let aceptador = TlsAcceptor::from(
        identidad
            .configuracion_servidor()
            .map_err(|e| ErrorPuente::Otro(e.to_string()))?,
    );
    let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let escucha = TcpListener::bind(SocketAddr::new(local, 0))
        .await
        .map_err(|e| ErrorPuente::Otro(format!("no se pudo abrir el puerto local: {e}")))?;
    let direccion = escucha
        .local_addr()
        .map_err(|e| ErrorPuente::Otro(e.to_string()))?;

    let config = Configuracion {
        escucha: direccion,
        // Solo el propio equipo puede usar el puente.
        ips_permitidas: vec![local],
        directorio_datos: std::env::temp_dir(),
        fuente: ConfigFuente::Rfb {
            host: host.to_string(),
            puerto,
            archivo_contrasena: None,
        },
        video: ConfigVideo {
            fps_maximo: FPS_PUENTE,
            ..ConfigVideo::default()
        },
        nombre: None,
        anunciar: false,
        archivos: false,
        archivos_maximo_mb: 1,
        explorar_archivos: false,
    };
    let nombre_equipo = if nombre_pantalla.trim().is_empty() {
        format!("{host} (VNC)")
    } else {
        nombre_pantalla
    };
    let estado = Arc::new(EstadoServidor {
        config,
        hash,
        limitador: LimitadorIntentos::default(),
        sesion_unica: tokio::sync::Semaphore::new(1),
        sesion_activa: std::sync::Mutex::new(None),
        nombre_equipo,
        contrasena_fuente: contrasena,
        // El puente vive en el visor: los accesos son del propio usuario.
        accesos: None,
    });
    let tarea = tokio::spawn(crate::servidor::aceptar(
        escucha,
        aceptador,
        estado,
        std::future::pending(),
    ));
    Ok(PuenteLocal {
        puerto: direccion.port(),
        contrasena: secreto,
        huella: identidad.huella,
        tarea,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::fuentes::rfb::respuesta_vnc;
    use fastvnc_cliente::{OpcionesConexion, conectar};
    use fastvnc_protocolo::Mensaje;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const ANCHO: u16 = 64;
    const ALTO: u16 = 32;

    /// Servidor VNC falso en 127.0.0.1: ofrece `tipos` de seguridad, exige `clave` con VNC
    /// Auth y envía un frame completo. Atiende varias conexiones (la prueba previa del puente
    /// y la de la sesión).
    async fn vnc_falso(tipos: &'static [u8], clave: &'static str) -> u16 {
        let escucha = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let puerto = escucha.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = escucha.accept().await {
                tokio::spawn(async move {
                    s.write_all(b"RFB 003.008\n").await.ok()?;
                    let mut v = [0u8; 12];
                    s.read_exact(&mut v).await.ok()?;
                    s.write_all(&[tipos.len() as u8]).await.ok()?;
                    s.write_all(tipos).await.ok()?;
                    let elegido = s.read_u8().await.ok()?;
                    if elegido == 2 {
                        let reto = [9u8; 16];
                        s.write_all(&reto).await.ok()?;
                        let mut resp = [0u8; 16];
                        s.read_exact(&mut resp).await.ok()?;
                        if resp != respuesta_vnc(clave, &reto) {
                            s.write_u32(1).await.ok()?;
                            s.write_u32(5).await.ok()?;
                            s.write_all(b"falla").await.ok()?;
                            return None;
                        }
                    }
                    s.write_u32(0).await.ok()?;
                    s.read_u8().await.ok()?; // ClientInit
                    s.write_u16(ANCHO).await.ok()?;
                    s.write_u16(ALTO).await.ok()?;
                    s.write_all(&[0u8; 16]).await.ok()?;
                    s.write_u32(6).await.ok()?;
                    s.write_all(b"falso1").await.ok()?;
                    // Frame completo en Raw (el visor pide 32 bpp).
                    let mut fbu = vec![0u8, 0, 0, 1, 0, 0, 0, 0];
                    fbu.extend_from_slice(&ANCHO.to_be_bytes());
                    fbu.extend_from_slice(&ALTO.to_be_bytes());
                    fbu.extend_from_slice(&0i32.to_be_bytes());
                    fbu.extend(std::iter::repeat_n(
                        0x80u8,
                        ANCHO as usize * ALTO as usize * 4,
                    ));
                    s.write_all(&fbu).await.ok()?;
                    // Descarta lo que envíe el cliente hasta que cierre.
                    let mut basura = [0u8; 4096];
                    while s.read(&mut basura).await.ok()? > 0 {}
                    Some(())
                });
            }
        });
        puerto
    }

    // Multihilo, como el runtime de Tauri: la sesión codifica con `block_in_place`.
    #[tokio::test(flavor = "multi_thread")]
    async fn el_visor_ve_el_vnc_a_traves_del_puente() {
        let puerto = vnc_falso(&[2], "secreta").await;
        let puente = iniciar("127.0.0.1", puerto, Some("secreta".into()))
            .await
            .unwrap();
        let mut conexion = conectar(OpcionesConexion {
            host: "127.0.0.1".into(),
            puerto: puente.puerto,
            contrasena: puente.contrasena.clone(),
            huella_esperada: Some(puente.huella.clone()),
            nombre_visor: "prueba".into(),
        })
        .await
        .unwrap();
        assert_eq!(conexion.nombre_servidor, "falso1");
        assert_eq!(
            (
                conexion.inicio.resolucion.ancho,
                conexion.inicio.resolucion.alto
            ),
            (ANCHO, ALTO)
        );
        let frame = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match conexion.lector.siguiente().await {
                    Ok(Mensaje::FrameVideo(f)) => return f,
                    Ok(_) => continue,
                    Err(e) => panic!("sesión cortada: {e}"),
                }
            }
        })
        .await
        .unwrap();
        assert!(frame.clave, "el primer frame es un keyframe");

        // El visor pidió las estadísticas: llegan una vez por segundo.
        let estadisticas = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match conexion.lector.siguiente().await {
                    Ok(Mensaje::EstadisticasServidor(e)) => return e,
                    Ok(_) => continue,
                    Err(e) => panic!("sesión cortada: {e}"),
                }
            }
        })
        .await
        .unwrap();
        // VAAPI en el host KVM, Media Foundation en Windows con GPU, OpenH264 en el resto.
        let c = estadisticas.codificador.as_str();
        assert!(
            ["VAAPI (GPU)", "OpenH264 (CPU)"].contains(&c)
                || c.starts_with("Media Foundation (GPU"),
            "codificador inesperado: {c}"
        );
        assert_eq!(estadisticas.fps_maximo, FPS_PUENTE);
        assert_eq!(estadisticas.escalon, Some(0), "empieza en Automática");
        assert_ne!(
            conexion.capacidades & fastvnc_protocolo::capacidades::ESTADISTICAS,
            0
        );
    }

    #[tokio::test]
    async fn errores_claros_de_contrasena_y_seguridad() {
        let puerto = vnc_falso(&[2], "secreta").await;
        let error = iniciar("127.0.0.1", puerto, Some("otra".into()))
            .await
            .err();
        assert!(matches!(error, Some(ErrorPuente::Contrasena)), "{error:?}");
        let error = iniciar("127.0.0.1", puerto, None).await.err();
        assert!(
            matches!(error, Some(ErrorPuente::FaltaContrasena)),
            "{error:?}"
        );

        // Ofrece contraseña y "None": sin contraseña entra por "None".
        let puerto = vnc_falso(&[2, 1], "secreta").await;
        assert!(iniciar("127.0.0.1", puerto, None).await.is_ok());

        let puerto = vnc_falso(&[19, 30], "x").await;
        match iniciar("127.0.0.1", puerto, None).await.err() {
            Some(ErrorPuente::NoSoportado(t)) => assert_eq!(t, "VeNCrypt, ARD (macOS)"),
            otro => panic!("{otro:?}"),
        }
    }

    #[tokio::test]
    async fn el_puente_solo_acepta_al_propio_equipo() {
        let puerto = vnc_falso(&[1], "").await;
        let puente = iniciar("127.0.0.1", puerto, None).await.unwrap();
        let direccion = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), puente.puerto);
        assert!(crate::seguridad::filtro::ip_aceptada(
            direccion.ip(),
            &[direccion.ip()]
        ));
        assert!(!crate::seguridad::filtro::ip_aceptada(
            "192.168.1.5".parse().unwrap(),
            &[direccion.ip()]
        ));
    }
}
