//! Fuente `pantalla` en Linux con X11: captura con GetImage sobre las zonas que informa
//! DAMAGE y entrada con XTEST (ADR-016).
//!
//! Corre en la sesión gráfica del usuario (usa `DISPLAY` y `XAUTHORITY` del entorno): ve su
//! escritorio, no la pantalla de inicio de sesión ni el bloqueo. Wayland no es compatible.

pub(super) mod captura;
mod cursor;
mod entrada;
mod teclado;

use super::local::{self, Zona};
use super::{Capacidades, ErrorFuente, FuentePantalla, ManejadorFuente};

/// Zona del escritorio X11 que se captura (un monitor de RandR o la pantalla entera).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Geometria {
    pub x: i16,
    pub y: i16,
    pub ancho: u16,
    pub alto: u16,
}

impl Zona for Geometria {
    fn tamano(&self) -> (u16, u16) {
        (self.ancho, self.alto)
    }
}

pub struct FuenteX11 {
    /// 0 = monitor principal; 1, 2… los demás en el orden de RandR.
    pub monitor: u32,
}

impl FuentePantalla for FuenteX11 {
    fn capacidades(&self) -> Capacidades {
        Capacidades {
            ve_login: false,
            cursor_separado: true,
        }
    }

    async fn iniciar(&self) -> Result<ManejadorFuente, ErrorFuente> {
        if std::env::var_os("DISPLAY").is_none() {
            return Err(ErrorFuente::Sistema(
                "no hay DISPLAY: el servidor debe correr dentro de la sesión gráfica X11".into(),
            ));
        }
        // Con Wayland, DISPLAY apunta a XWayland: la captura saldría negra y la entrada
        // solo llegaría a las apps X. Se rechaza en vez de mostrar una sesión vacía.
        if es_wayland(
            std::env::var_os("WAYLAND_DISPLAY").is_some(),
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
        ) {
            return Err(ErrorFuente::Sistema(
                "la sesión gráfica es Wayland; FastVNC solo captura sesiones X11 \
                 (elige X11 o Xorg al iniciar sesión)"
                    .into(),
            ));
        }
        // La entrada usa otra conexión X, así no espera a la captura. Se abre antes de
        // capturar: sin XTEST no habría teclado ni mouse y la sesión no sirve.
        let conexion_entrada = tokio::task::spawn_blocking(entrada::abrir)
            .await
            .map_err(|e| ErrorFuente::Sistema(e.to_string()))??;
        let monitor = self.monitor;
        // La conexión X de captura es bloqueante: vive en un hilo propio, y la de entrada
        // en otro.
        local::arrancar(
            move |destino, listo| captura::ejecutar(monitor, destino, listo),
            move |rx, geometria| {
                tokio::task::spawn_blocking(move || {
                    entrada::ejecutar(conexion_entrada, rx, geometria)
                });
            },
        )
        .await
    }
}

/// Sesión Wayland: hay `WAYLAND_DISPLAY` o el tipo de sesión lo dice.
fn es_wayland(wayland_display: bool, tipo_sesion: Option<&str>) -> bool {
    wayland_display || tipo_sesion.is_some_and(|t| t.eq_ignore_ascii_case("wayland"))
}

#[cfg(test)]
mod pruebas {
    use super::es_wayland;

    #[test]
    fn detecta_wayland() {
        assert!(es_wayland(true, Some("x11")));
        assert!(es_wayland(false, Some("wayland")));
        assert!(!es_wayland(false, Some("x11")));
        // Sin variables (por ejemplo, arrancado a mano con DISPLAY): se intenta X11.
        assert!(!es_wayland(false, None));
        assert!(!es_wayland(false, Some("tty")));
    }
}
