//! Envío de un archivo al equipo remoto (ADR-029), común al visor y a `fastvnc-sonda`.
//!
//! Bloques de 256 KiB con como mucho 4 MiB sin confirmar: el archivo no ahoga la
//! conexión que también lleva el video. Al final, el servidor comprueba el SHA-256.

use fastvnc_protocolo::{
    ArchivoBloque, ArchivoCancelar, ArchivoFin, ArchivoInicio, BLOQUE_ARCHIVO_MAXIMO, Mensaje,
};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

/// Bytes enviados sin confirmar como máximo.
pub const VENTANA: u64 = 4 * 1024 * 1024;
/// Espera máxima de una respuesta del servidor antes de darlo por perdido.
const ESPERA_RESPUESTA: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorEnvio {
    /// El usuario (o el servidor) canceló.
    Cancelado,
    /// Motivo legible para el usuario.
    Fallo(String),
}

impl std::fmt::Display for ErrorEnvio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelado => f.write_str("Envío cancelado."),
            Self::Fallo(m) => f.write_str(m),
        }
    }
}

fn fallo(m: impl Into<String>) -> ErrorEnvio {
    ErrorEnvio::Fallo(m.into())
}

/// Lo que se manda y lo que llega de la conexión para este envío.
pub trait CanalArchivo: Send {
    /// Escribe un mensaje en la conexión.
    fn enviar(&mut self, m: Mensaje) -> impl Future<Output = Result<(), String>> + Send;
    /// El siguiente mensaje de este envío (`ArchivoRespuesta`, `ArchivoAvance`,
    /// `ArchivoResultado` o `ArchivoCancelar`; este último también puede ser la cancelación
    /// del usuario). `Ok(None)` si no llegó nada en `espera`; `Err` si la conexión se cerró.
    fn recibir(
        &mut self,
        espera: Duration,
    ) -> impl Future<Output = Result<Option<Mensaje>, String>> + Send;
}

/// Envía el archivo. `progreso(confirmado, total)`: bytes ya guardados en el equipo remoto.
/// Devuelve el nombre con que quedó guardado.
pub async fn enviar_archivo(
    ruta: &Path,
    id: u32,
    canal: &mut impl CanalArchivo,
    mut progreso: impl FnMut(u64, u64) + Send,
) -> Result<String, ErrorEnvio> {
    let datos =
        std::fs::metadata(ruta).map_err(|e| fallo(format!("No se pudo leer el archivo: {e}")))?;
    if datos.is_dir() {
        return Err(fallo("Las carpetas no se envían: comprímela antes."));
    }
    let tamano = datos.len();
    let nombre = ruta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| fallo("El archivo no tiene nombre."))?;
    let mut archivo = std::fs::File::open(ruta)
        .map_err(|e| fallo(format!("No se pudo abrir el archivo: {e}")))?;

    canal
        .enviar(Mensaje::ArchivoInicio(ArchivoInicio { id, nombre, tamano }))
        .await
        .map_err(fallo)?;
    loop {
        match esperar(canal, ESPERA_RESPUESTA).await? {
            Mensaje::ArchivoRespuesta(r) if r.aceptado => break,
            Mensaje::ArchivoRespuesta(r) => return Err(fallo(r.motivo)),
            Mensaje::ArchivoCancelar(_) => return Err(ErrorEnvio::Cancelado),
            _ => {}
        }
    }

    let resultado = async {
        let mut hash = Sha256::new();
        let mut enviado = 0u64;
        let mut confirmado = 0u64;
        let mut bufer = vec![0u8; BLOQUE_ARCHIVO_MAXIMO];
        while enviado < tamano {
            // Lo que haya llegado mientras tanto, sin esperar; si la ventana está llena, se espera.
            let espera = if enviado - confirmado >= VENTANA {
                ESPERA_RESPUESTA
            } else {
                Duration::ZERO
            };
            let llegado = if espera.is_zero() {
                canal.recibir(espera).await.map_err(fallo)?
            } else {
                Some(esperar(canal, espera).await?)
            };
            if let Some(m) = llegado {
                confirmado = atender(m, confirmado, tamano, &mut progreso)?;
                continue;
            }
            let n = (tamano - enviado).min(BLOQUE_ARCHIVO_MAXIMO as u64) as usize;
            archivo
                .read_exact(&mut bufer[..n])
                .map_err(|e| fallo(format!("No se pudo leer el archivo: {e}")))?;
            hash.update(&bufer[..n]);
            canal
                .enviar(Mensaje::ArchivoBloque(ArchivoBloque {
                    id,
                    desplazamiento: enviado,
                    datos: bufer[..n].to_vec(),
                }))
                .await
                .map_err(fallo)?;
            enviado += n as u64;
        }
        canal
            .enviar(Mensaje::ArchivoFin(ArchivoFin {
                id,
                sha256: hash.finalize().into(),
            }))
            .await
            .map_err(fallo)?;
        loop {
            match esperar(canal, ESPERA_RESPUESTA).await? {
                Mensaje::ArchivoResultado(r) if r.correcto => {
                    progreso(tamano, tamano);
                    return Ok(r.detalle);
                }
                otro => confirmado = atender(otro, confirmado, tamano, &mut progreso)?,
            }
        }
    }
    .await;
    if resultado.is_err() {
        // El servidor borra lo parcial; si ya lo descartó, lo ignora.
        let _ = canal
            .enviar(Mensaje::ArchivoCancelar(ArchivoCancelar { id }))
            .await;
    }
    resultado
}

async fn esperar(canal: &mut impl CanalArchivo, espera: Duration) -> Result<Mensaje, ErrorEnvio> {
    canal
        .recibir(espera)
        .await
        .map_err(fallo)?
        .ok_or_else(|| fallo("El equipo remoto dejó de responder."))
}

/// Avance, error o cancelación que llega en medio del envío. Devuelve lo confirmado.
fn atender(
    mensaje: Mensaje,
    confirmado: u64,
    tamano: u64,
    progreso: &mut impl FnMut(u64, u64),
) -> Result<u64, ErrorEnvio> {
    match mensaje {
        Mensaje::ArchivoAvance(a) => {
            let confirmado = a.recibido.min(tamano).max(confirmado);
            progreso(confirmado, tamano);
            Ok(confirmado)
        }
        Mensaje::ArchivoResultado(r) if !r.correcto => Err(fallo(r.detalle)),
        Mensaje::ArchivoResultado(_) => {
            Err(fallo("El equipo remoto cerró el envío antes de tiempo."))
        }
        Mensaje::ArchivoCancelar(_) => Err(ErrorEnvio::Cancelado),
        _ => Ok(confirmado),
    }
}
