//! Fuentes de pantalla intercambiables.
//!
//! La sesión y el encoder solo dependen de [`ManejadorFuente`]: el framebuffer
//! compartido, un contador de versión que avanza con cada actualización, un
//! canal de eventos y un canal para enviar teclado y mouse. Cada fuente
//! (RFB, la pantalla de Windows) implementa [`FuentePantalla`].

#[cfg(any(windows, target_os = "linux"))]
pub mod local;
pub mod rfb;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "linux")]
pub mod x11;

use crate::framebuffer::Framebuffer;
use fastvnc_protocolo::{FormaCursor, Mouse, Tecla};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};

/// Eventos discretos de la fuente (las actualizaciones de imagen van por `version`).
#[derive(Debug)]
pub enum EventoFuente {
    /// La pantalla cambió de tamaño; el framebuffer ya tiene las nuevas dimensiones.
    Resolucion {
        ancho: u16,
        alto: u16,
    },
    Cursor(FormaCursor),
    Campana,
}

/// Entrada dirigida a la pantalla de origen.
#[derive(Debug, Clone, Copy)]
pub enum EntradaFuente {
    Tecla(Tecla),
    Mouse(Mouse),
    /// Suelta todas las teclas y botones presionados (al desconectar).
    SoltarTodo,
}

#[derive(Debug, Clone, Copy)]
pub struct Capacidades {
    /// La fuente muestra arranque y pantalla de login (no solo el escritorio).
    pub ve_login: bool,
    /// La forma del cursor llega aparte de la imagen.
    pub cursor_separado: bool,
}

pub struct ManejadorFuente {
    pub nombre: String,
    pub framebuffer: Arc<Mutex<Framebuffer>>,
    /// Avanza cada vez que el framebuffer termina de actualizarse.
    pub version: watch::Receiver<u64>,
    pub eventos: mpsc::Receiver<EventoFuente>,
    pub entrada: mpsc::Sender<EntradaFuente>,
    /// Termina cuando la fuente se cae; su resultado explica el motivo.
    pub tarea: tokio::task::JoinHandle<Result<(), ErrorFuente>>,
}

impl Drop for ManejadorFuente {
    fn drop(&mut self) {
        self.tarea.abort();
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorFuente {
    #[error("no se pudo conectar a la pantalla de origen: {0}")]
    Conexion(std::io::Error),
    #[error("tiempo de espera agotado con la pantalla de origen")]
    TiempoAgotado,
    #[error("la pantalla de origen rechazó la autenticación")]
    AutenticacionRechazada,
    #[error("falta la contraseña de la pantalla de origen ({0})")]
    SinContrasena(String),
    #[error("la pantalla de origen pide un método de seguridad no soportado: {0}")]
    SeguridadNoSoportada(String),
    #[error("protocolo de la pantalla de origen: {0}")]
    Protocolo(String),
    #[error("la pantalla de origen cerró la conexión")]
    Cerrada,
    #[error("captura de pantalla: {0}")]
    Sistema(String),
}

impl From<std::io::Error> for ErrorFuente {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            ErrorFuente::Cerrada
        } else {
            ErrorFuente::Conexion(e)
        }
    }
}

/// Monitores de este equipo, en el orden del índice `monitor` (el principal primero).
pub fn listar_monitores() -> Result<Vec<fastvnc_protocolo::InfoMonitor>, String> {
    #[cfg(windows)]
    return windows::captura::listar();
    #[cfg(target_os = "linux")]
    return x11::captura::listar();
    #[cfg(not(any(windows, target_os = "linux")))]
    Err("sin monitores en esta plataforma".into())
}

/// Arranca la fuente `pantalla` de este equipo (Windows o X11) en el monitor indicado.
pub async fn iniciar_pantalla(monitor: u32) -> Result<ManejadorFuente, ErrorFuente> {
    #[cfg(windows)]
    {
        tracing::info!("fuente: pantalla de este equipo, monitor {monitor}");
        windows::FuenteWindows { monitor }.iniciar().await
    }
    #[cfg(target_os = "linux")]
    {
        tracing::info!("fuente: escritorio X11 de este equipo, monitor {monitor}");
        x11::FuenteX11 { monitor }.iniciar().await
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = monitor;
        Err(ErrorFuente::Sistema(
            "la fuente `pantalla` solo está disponible en Windows y Linux (X11)".into(),
        ))
    }
}

/// Contrato de toda fuente de pantalla.
pub trait FuentePantalla: Send + Sync {
    fn capacidades(&self) -> Capacidades;
    fn iniciar(
        &self,
    ) -> impl std::future::Future<Output = Result<ManejadorFuente, ErrorFuente>> + Send;
}
