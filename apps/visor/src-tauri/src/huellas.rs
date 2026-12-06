//! Huellas de servidores conocidos (`huellas.json` en la carpeta de configuración de la app).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn clave(host: &str, puerto: u16) -> String {
    format!("{}:{puerto}", host.trim().to_lowercase())
}

pub struct AlmacenHuellas {
    ruta: PathBuf,
}

impl AlmacenHuellas {
    pub fn nuevo(directorio: &Path) -> Self {
        Self {
            ruta: directorio.join("huellas.json"),
        }
    }

    fn leer(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.ruta)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn obtener(&self, host: &str, puerto: u16) -> Option<String> {
        self.leer().get(&clave(host, puerto)).cloned()
    }

    pub fn guardar(&self, host: &str, puerto: u16, huella: &str) -> Result<(), String> {
        let mut mapa = self.leer();
        mapa.insert(clave(host, puerto), huella.to_uppercase());
        self.escribir(&mapa)
    }

    /// Olvida la huella de un servidor: la próxima conexión la pide confirmar como nueva.
    pub fn borrar(&self, host: &str, puerto: u16) -> Result<(), String> {
        let mut mapa = self.leer();
        if mapa.remove(&clave(host, puerto)).is_none() {
            return Ok(());
        }
        self.escribir(&mapa)
    }

    fn escribir(&self, mapa: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(padre) = self.ruta.parent() {
            std::fs::create_dir_all(padre).map_err(|e| e.to_string())?;
        }
        let texto = serde_json::to_string_pretty(mapa).map_err(|e| e.to_string())?;
        std::fs::write(&self.ruta, texto).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn borrar_quita_solo_ese_servidor() {
        let dir = std::env::temp_dir().join(format!("fastvnc-huellas-{}", std::process::id()));
        let almacen = AlmacenHuellas::nuevo(&dir);
        almacen.guardar("10.0.0.1", 5950, "aa:bb").unwrap();
        almacen.guardar("10.0.0.2", 5950, "cc:dd").unwrap();
        almacen.borrar(" 10.0.0.1 ", 5950).unwrap();
        assert_eq!(almacen.obtener("10.0.0.1", 5950), None);
        assert_eq!(almacen.obtener("10.0.0.2", 5950).as_deref(), Some("CC:DD"));
        almacen.borrar("10.0.0.9", 1).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
