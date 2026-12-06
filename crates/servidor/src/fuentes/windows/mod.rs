//! Fuente `pantalla` en Windows: captura con DXGI Desktop Duplication y entrada con
//! `SendInput` (ADR-013).
//!
//! Corre en la sesión del usuario que inició el servidor: ve su escritorio, no la pantalla
//! de inicio de sesión ni el escritorio seguro de UAC (ahí la captura espera y se reanuda).

pub(super) mod captura;
mod cursor;
mod entrada;

use super::local::{self, Zona};
use super::{Capacidades, ErrorFuente, FuentePantalla, ManejadorFuente};

/// Posición y tamaño del monitor capturado en el escritorio virtual de Windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Geometria {
    pub x: i32,
    pub y: i32,
    pub ancho: u32,
    pub alto: u32,
}

impl Zona for Geometria {
    fn tamano(&self) -> (u16, u16) {
        // `abrir` ya rechaza los monitores de más de DIMENSION_MAXIMA.
        (self.ancho as u16, self.alto as u16)
    }
}

pub struct FuenteWindows {
    /// 0 = monitor principal.
    pub monitor: u32,
}

/// Hace que el proceso trabaje en píxeles reales en todos los monitores. Sin esto, con la
/// escala de Windows al 125 % las coordenadas del mouse no coincidirían con la captura.
pub fn activar_dpi_por_monitor() {
    #[allow(unsafe_code)]
    // SAFETY: llamada sin punteros; falla sin efectos si el proceso ya fijó su DPI.
    let r = unsafe {
        windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    };
    if let Err(e) = r {
        tracing::debug!("no se cambió el modo DPI: {e}");
    }
}

impl FuentePantalla for FuenteWindows {
    fn capacidades(&self) -> Capacidades {
        Capacidades {
            ve_login: false,
            cursor_separado: true,
        }
    }

    async fn iniciar(&self) -> Result<ManejadorFuente, ErrorFuente> {
        let monitor = self.monitor;
        // Los objetos DXGI y D3D11 se crean y usan siempre en el mismo hilo.
        local::arrancar(
            move |destino, listo| captura::ejecutar(monitor, destino, listo),
            |rx, geometria| {
                tokio::spawn(entrada::ejecutar(rx, geometria));
            },
        )
        .await
    }
}
