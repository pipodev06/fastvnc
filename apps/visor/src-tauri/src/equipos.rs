//! Equipos recientes (`equipos.json`) y contraseñas recordadas (Administrador de credenciales).
//!
//! La lista guarda host, puerto, nombres, sistema y fecha; la contraseña nunca va al JSON.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SERVICIO_CREDENCIAL: &str = "FastVNC Visor";
const MAXIMO_EQUIPOS: usize = 50;
const ALIAS_MAXIMO: usize = 60;

#[derive(Clone, Serialize, Deserialize)]
pub struct Equipo {
    pub host: String,
    pub puerto: u16,
    /// Nombre de la pantalla que informa el servidor.
    pub nombre: String,
    /// Nombre elegido por el usuario (tiene prioridad en la UI).
    #[serde(default)]
    pub alias: Option<String>,
    /// "linux" o "windows", según lo que anunció el servidor; `None` si no se sabe.
    #[serde(default)]
    pub sistema: Option<String>,
    /// Segundos desde 1970.
    pub ultimo_uso: u64,
    /// Servidor VNC sin fastvnc-servidor: se conecta en modo compatibilidad (sin cifrar).
    #[serde(default)]
    pub vnc: bool,
    /// MAC para Wake-on-LAN (`AA:BB:CC:DD:EE:FF`): detectada al conectar a un escritorio
    /// de la misma red o escrita a mano.
    #[serde(default)]
    pub mac: Option<String>,
}

/// Equipo con el dato derivado que necesita la UI.
#[derive(Serialize)]
pub struct EquipoVista {
    #[serde(flatten)]
    pub equipo: Equipo,
    pub contrasena_guardada: bool,
}

fn usuario_credencial(host: &str, puerto: u16) -> String {
    format!("{}:{puerto}", host.trim().to_lowercase())
}

fn mismo(e: &Equipo, host: &str, puerto: u16) -> bool {
    e.puerto == puerto && e.host.eq_ignore_ascii_case(host.trim())
}

pub struct AlmacenEquipos {
    ruta: PathBuf,
}

impl AlmacenEquipos {
    pub fn nuevo(directorio: &Path) -> Self {
        Self {
            ruta: directorio.join("equipos.json"),
        }
    }

    fn leer(&self) -> Vec<Equipo> {
        std::fs::read_to_string(&self.ruta)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn escribir(&self, equipos: &[Equipo]) -> Result<(), String> {
        if let Some(padre) = self.ruta.parent() {
            std::fs::create_dir_all(padre).map_err(|e| e.to_string())?;
        }
        let texto = serde_json::to_string_pretty(equipos).map_err(|e| e.to_string())?;
        std::fs::write(&self.ruta, texto).map_err(|e| e.to_string())
    }

    pub fn listar(&self) -> Vec<EquipoVista> {
        let mut equipos = self.leer();
        equipos.sort_by_key(|e| std::cmp::Reverse(e.ultimo_uso));
        equipos
            .into_iter()
            .map(|e| EquipoVista {
                contrasena_guardada: credenciales::leer(&e.host, e.puerto).is_some(),
                equipo: e,
            })
            .collect()
    }

    /// Registra un uso correcto del equipo (lo crea o lo pone primero). Conserva el alias.
    pub fn registrar_uso(
        &self,
        host: &str,
        puerto: u16,
        nombre: &str,
        sistema: Option<&str>,
        vnc: bool,
    ) -> Result<(), String> {
        let mut equipos = self.leer();
        let anterior = equipos.iter().find(|e| mismo(e, host, puerto));
        let alias = anterior.and_then(|e| e.alias.clone());
        let mac = anterior.and_then(|e| e.mac.clone());
        equipos.retain(|e| !mismo(e, host, puerto));
        let ahora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        equipos.insert(
            0,
            Equipo {
                host: host.trim().to_string(),
                puerto,
                nombre: nombre.to_string(),
                alias,
                sistema: sistema.map(str::to_string),
                ultimo_uso: ahora,
                vnc,
                mac,
            },
        );
        equipos.truncate(MAXIMO_EQUIPOS);
        self.escribir(&equipos)
    }

    /// Cambia el nombre elegido por el usuario; vacío lo quita.
    pub fn renombrar(&self, host: &str, puerto: u16, alias: &str) -> Result<(), String> {
        let alias = alias.trim();
        if alias.chars().count() > ALIAS_MAXIMO {
            return Err(format!("El nombre admite hasta {ALIAS_MAXIMO} caracteres."));
        }
        let mut equipos = self.leer();
        let Some(e) = equipos.iter_mut().find(|e| mismo(e, host, puerto)) else {
            return Err("Ese equipo ya no está en la lista.".into());
        };
        e.alias = (!alias.is_empty()).then(|| alias.to_string());
        self.escribir(&equipos)
    }

    /// Fija la MAC para Wake-on-LAN; vacía la quita. La normaliza a `AA:BB:CC:DD:EE:FF`.
    pub fn fijar_mac(&self, host: &str, puerto: u16, mac: &str) -> Result<(), String> {
        let mac = match mac.trim() {
            "" => None,
            texto => Some(
                fastvnc_cliente::wol::Mac::leer(texto)
                    .ok_or("MAC no válida. Usa el formato AA:BB:CC:DD:EE:FF.")?
                    .to_string(),
            ),
        };
        let mut equipos = self.leer();
        let Some(e) = equipos.iter_mut().find(|e| mismo(e, host, puerto)) else {
            return Err("Ese equipo ya no está en la lista.".into());
        };
        e.mac = mac;
        self.escribir(&equipos)
    }

    pub fn mac(&self, host: &str, puerto: u16) -> Option<String> {
        self.leer()
            .into_iter()
            .find(|e| mismo(e, host, puerto))
            .and_then(|e| e.mac)
    }

    pub fn olvidar(&self, host: &str, puerto: u16) -> Result<(), String> {
        let mut equipos = self.leer();
        equipos.retain(|e| !mismo(e, host, puerto));
        credenciales::borrar(host, puerto);
        self.escribir(&equipos)
    }
}

#[cfg(windows)]
pub mod credenciales {
    use super::{SERVICIO_CREDENCIAL, usuario_credencial};

    fn entrada(host: &str, puerto: u16) -> Option<keyring::Entry> {
        keyring::Entry::new(SERVICIO_CREDENCIAL, &usuario_credencial(host, puerto)).ok()
    }

    pub fn leer(host: &str, puerto: u16) -> Option<String> {
        entrada(host, puerto)?.get_password().ok()
    }

    pub fn guardar(host: &str, puerto: u16, contrasena: &str) -> Result<(), String> {
        entrada(host, puerto)
            .ok_or("Administrador de credenciales no disponible")?
            .set_password(contrasena)
            .map_err(|e| format!("No se pudo guardar la contraseña: {e}"))
    }

    pub fn borrar(host: &str, puerto: u16) {
        if let Some(e) = entrada(host, puerto) {
            let _ = e.delete_credential();
        }
    }
}

/// Fuera de Windows no se recuerdan contraseñas.
#[cfg(not(windows))]
pub mod credenciales {
    pub fn leer(_host: &str, _puerto: u16) -> Option<String> {
        None
    }
    pub fn guardar(_host: &str, _puerto: u16, _contrasena: &str) -> Result<(), String> {
        Err("Recordar contraseña solo está disponible en Windows.".into())
    }
    pub fn borrar(_host: &str, _puerto: u16) {}
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn registra_ordena_y_olvida() {
        let dir = std::env::temp_dir().join(format!("fastvnc-equipos-{}", std::process::id()));
        let a = AlmacenEquipos::nuevo(&dir);
        a.registrar_uso("10.0.0.1", 5950, "uno", Some("linux"), false)
            .unwrap();
        a.renombrar("10.0.0.1", 5950, "  Servidor de casa ")
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        a.registrar_uso("10.0.0.2", 5950, "dos", None, true)
            .unwrap();
        a.fijar_mac("10.0.0.1", 5950, "aa-bb-cc-00-11-22").unwrap();
        assert!(a.fijar_mac("10.0.0.1", 5950, "no-es-mac").is_err());
        a.registrar_uso(" 10.0.0.1 ", 5950, "uno-bis", Some("linux"), false)
            .unwrap();
        let lista = a.listar();
        assert_eq!(lista.len(), 2);
        assert_eq!(lista[0].equipo.nombre, "uno-bis");
        assert_eq!(lista[0].equipo.alias.as_deref(), Some("Servidor de casa"));
        assert_eq!(lista[0].equipo.sistema.as_deref(), Some("linux"));
        assert_eq!(
            lista[0].equipo.mac.as_deref(),
            Some("AA:BB:CC:00:11:22"),
            "la MAC se conserva y se normaliza"
        );
        assert!(a.renombrar("10.0.0.1", 5950, &"x".repeat(61)).is_err());
        a.renombrar("10.0.0.1", 5950, "").unwrap();
        assert!(a.listar()[0].equipo.alias.is_none());
        a.olvidar("10.0.0.1", 5950).unwrap();
        assert_eq!(a.listar().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
