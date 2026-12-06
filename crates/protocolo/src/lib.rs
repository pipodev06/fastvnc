//! Protocolo FastVNC v1.
//!
//! Cada mensaje viaja como `[tipo: u8][longitud: u32 BE][cuerpo postcard]`.
//! El tipo determina la estructura del cuerpo y su longitud máxima; cualquier
//! mensaje que exceda el límite o no se pueda decodificar cierra la conexión.
//!
//! Este crate no hace IO de plataforma: solo define tipos, valida y lee/escribe
//! sobre cualquier `AsyncRead`/`AsyncWrite`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod estado;
mod framing;
mod mensajes;

pub use estado::{Direccion, Fase, MaquinaEstados};
pub use framing::{ErrorProtocolo, codificar, es_cierre, escribir_mensaje, leer_mensaje};
pub use mensajes::*;

/// Versión del protocolo. Un cambio incompatible la incrementa.
pub const VERSION_PROTOCOLO: u16 = 1;

/// Puerto TCP predeterminado del servidor FastVNC (no se usa 5900 para no chocar con VNC).
pub const PUERTO_PREDETERMINADO: u16 = 5950;
