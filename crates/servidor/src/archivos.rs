//! Escritura de archivos sensibles con permisos restringidos.

use std::io::Write;
use std::path::Path;

/// Escribe `datos` en `ruta` con permisos 600 (solo el dueño), reemplazando el archivo.
pub fn escribir_privado(ruta: &Path, datos: &[u8]) -> std::io::Result<()> {
    if let Some(padre) = ruta.parent() {
        std::fs::create_dir_all(padre)?;
    }
    let temporal = ruta.with_extension("tmp");
    let mut opciones = std::fs::OpenOptions::new();
    opciones.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opciones.mode(0o600);
    }
    let mut archivo = opciones.open(&temporal)?;
    archivo.write_all(datos)?;
    archivo.sync_all()?;
    drop(archivo);
    #[cfg(unix)]
    mismo_dueno_que_la_carpeta(&temporal);
    std::fs::rename(&temporal, ruta)
}

/// Si se ejecutó con `sudo` (por ejemplo `sudo fastvnc-servidor contrasena`), el archivo
/// quedaría de root con permisos 600 y el servicio, que corre como `fastvnc`, no podría
/// leerlo. Se le da el dueño de la carpeta de datos, que es el usuario del servicio.
#[cfg(unix)]
fn mismo_dueno_que_la_carpeta(ruta: &Path) {
    use std::os::unix::fs::MetadataExt;
    let (Some(padre), Ok(archivo)) = (ruta.parent(), std::fs::metadata(ruta)) else {
        return;
    };
    let Ok(carpeta) = std::fs::metadata(padre) else {
        return;
    };
    if (archivo.uid(), archivo.gid()) == (carpeta.uid(), carpeta.gid()) {
        return;
    }
    if let Err(e) = std::os::unix::fs::chown(ruta, Some(carpeta.uid()), Some(carpeta.gid())) {
        tracing::warn!(
            "no se pudo dar a {} el dueño de su carpeta: {e}",
            ruta.display()
        );
    }
}
