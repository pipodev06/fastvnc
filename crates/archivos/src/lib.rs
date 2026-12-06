//! Transferencia de archivos de FastVNC, común al servidor, al visor y a la sonda.
//!
//! - `envio`: manda un archivo por bloques con control de flujo y SHA-256.
//! - `recepcion`: lo guarda con nombre seguro, sin dejar nada a medias si falla.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod envio;
pub mod recepcion;

pub use envio::{CanalArchivo, ErrorEnvio, enviar_archivo};
pub use recepcion::{EventoRecepcion, Receptor, carpeta_destino, limpiar_nombre};
