//! Explorador de solo lectura de las carpetas del equipo (ADR-030): listar y dar rutas
//! de archivos para entregar al visor. Nunca escribe, borra ni renombra.

use fastvnc_protocolo::{
    ContenidoCarpeta, ENTRADAS_MAXIMAS, EntradaCarpeta, NOMBRE_ARCHIVO_MAXIMO, RUTA_MAXIMA,
};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

fn texto(ruta: &Path) -> String {
    ruta.to_string_lossy().into_owned()
}

fn casa() -> Option<PathBuf> {
    #[cfg(windows)]
    let var = "USERPROFILE";
    #[cfg(not(windows))]
    let var = "HOME";
    std::env::var_os(var).map(PathBuf::from)
}

/// Carpetas de inicio: las del usuario que existan y, en Windows, las unidades.
fn raices() -> Vec<EntradaCarpeta> {
    let mut lista: Vec<(String, PathBuf)> = Vec::new();
    if let Some(casa) = casa() {
        for (nombre, opciones) in [
            ("Escritorio", ["Desktop", "Escritorio"]),
            ("Documentos", ["Documents", "Documentos"]),
            ("Descargas", ["Downloads", "Descargas"]),
        ] {
            if let Some(r) = opciones.iter().map(|o| casa.join(o)).find(|r| r.is_dir()) {
                lista.push((nombre.to_string(), r));
            }
        }
        lista.push(("Carpeta del usuario".to_string(), casa));
    }
    #[cfg(windows)]
    for letra in b'A'..=b'Z' {
        let unidad = PathBuf::from(format!("{}:\\", letra as char));
        if unidad.is_dir() {
            lista.push((format!("Unidad {}:", letra as char), unidad));
        }
    }
    #[cfg(not(windows))]
    lista.push(("Sistema de archivos (/)".to_string(), PathBuf::from("/")));
    lista
        .into_iter()
        .map(|(nombre, ruta)| EntradaCarpeta {
            nombre,
            carpeta: true,
            tamano: 0,
            modificado: 0,
            destino: texto(&ruta),
        })
        .collect()
}

#[cfg(windows)]
fn oculto(nombre: &str, metadatos: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const OCULTO: u32 = 0x2;
    const SISTEMA: u32 = 0x4;
    nombre.starts_with('.') || metadatos.file_attributes() & (OCULTO | SISTEMA) != 0
}

#[cfg(not(windows))]
fn oculto(nombre: &str, _metadatos: &std::fs::Metadata) -> bool {
    nombre.starts_with('.')
}

/// Ruta absoluta, sin `..` y de largo razonable.
pub fn validar(ruta: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(ruta);
    if ruta.len() > RUTA_MAXIMA || !p.is_absolute() {
        return Err("La ruta no es válida.".into());
    }
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("La ruta no es válida.".into());
    }
    Ok(p)
}

/// Contenido de una carpeta: carpetas primero y luego archivos, por nombre; sin ocultos.
pub fn listar(id: u32, ruta: &str) -> ContenidoCarpeta {
    let mut respuesta = ContenidoCarpeta {
        id,
        ruta: ruta.to_string(),
        padre: None,
        entradas: Vec::new(),
        recortada: false,
        error: String::new(),
    };
    if ruta.is_empty() {
        respuesta.entradas = raices();
        return respuesta;
    }
    let carpeta = match validar(ruta) {
        Ok(c) => c,
        Err(e) => {
            respuesta.error = e;
            return respuesta;
        }
    };
    respuesta.padre = carpeta
        .parent()
        .map(texto)
        .filter(|p| p.len() <= RUTA_MAXIMA);
    let lector = match std::fs::read_dir(&carpeta) {
        Ok(l) => l,
        Err(e) => {
            respuesta.error = match e.kind() {
                std::io::ErrorKind::NotFound => "La carpeta no existe.".into(),
                std::io::ErrorKind::PermissionDenied => {
                    "Sin permiso para abrir esta carpeta.".into()
                }
                _ => format!("No se pudo abrir la carpeta: {e}"),
            };
            return respuesta;
        }
    };
    for entrada in lector.flatten() {
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        if nombre.is_empty() || nombre.len() > NOMBRE_ARCHIVO_MAXIMO {
            continue;
        }
        // Sigue los enlaces para saber si apuntan a carpeta o archivo.
        let Ok(metadatos) = std::fs::metadata(entrada.path()) else {
            continue;
        };
        if oculto(&nombre, &metadatos) {
            continue;
        }
        if respuesta.entradas.len() >= ENTRADAS_MAXIMAS {
            respuesta.recortada = true;
            break;
        }
        respuesta.entradas.push(EntradaCarpeta {
            nombre,
            carpeta: metadatos.is_dir(),
            tamano: if metadatos.is_dir() {
                0
            } else {
                metadatos.len()
            },
            modificado: metadatos
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0),
            destino: String::new(),
        });
    }
    respuesta.entradas.sort_by(|a, b| {
        b.carpeta
            .cmp(&a.carpeta)
            .then_with(|| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });
    respuesta
}

/// Comprueba que la ruta pedida sea un archivo que se pueda entregar.
pub fn archivo_entregable(ruta: &str, maximo: u64) -> Result<PathBuf, String> {
    let p = validar(ruta)?;
    let metadatos = std::fs::metadata(&p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "El archivo ya no existe.".to_string(),
        std::io::ErrorKind::PermissionDenied => "Sin permiso para leer el archivo.".to_string(),
        _ => format!("No se pudo leer el archivo: {e}"),
    })?;
    if metadatos.is_dir() {
        return Err("Las carpetas no se traen: comprímela antes en el equipo remoto.".into());
    }
    if metadatos.len() > maximo {
        return Err(format!(
            "El archivo pesa {} MB y el máximo en este equipo es {} MB.",
            metadatos.len().div_ceil(1024 * 1024),
            maximo / (1024 * 1024)
        ));
    }
    Ok(p)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lista_ordenado_sin_ocultos_y_valida_rutas() {
        let c = std::env::temp_dir().join(format!("fastvnc-explorador-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        std::fs::create_dir_all(c.join("Zeta")).unwrap();
        std::fs::write(c.join("b.txt"), b"12345").unwrap();
        std::fs::write(c.join("A.txt"), b"1").unwrap();
        std::fs::write(c.join(".oculto"), b"x").unwrap();
        let l = listar(1, &texto(&c));
        assert!(l.error.is_empty(), "{}", l.error);
        let nombres: Vec<_> = l.entradas.iter().map(|e| e.nombre.as_str()).collect();
        assert_eq!(nombres, ["Zeta", "A.txt", "b.txt"]);
        assert_eq!(l.entradas[2].tamano, 5);
        assert!(l.padre.is_some());

        assert!(!listar(2, "relativa/ruta").error.is_empty());
        assert!(!listar(3, &texto(&c.join("no-existe"))).error.is_empty());
        assert!(validar(&texto(&c.join("..").join("x"))).is_err());
        assert!(!listar(4, "").entradas.is_empty(), "hay carpetas de inicio");

        assert!(archivo_entregable(&texto(&c.join("b.txt")), 1 << 20).is_ok());
        assert!(archivo_entregable(&texto(&c.join("b.txt")), 2).is_err());
        assert!(archivo_entregable(&texto(&c.join("Zeta")), 1 << 20).is_err());
        let _ = std::fs::remove_dir_all(&c);
    }
}
