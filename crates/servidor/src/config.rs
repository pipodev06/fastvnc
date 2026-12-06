//! Configuración del servidor (`servidor.toml`).

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

/// Ruta de `servidor.toml` si no se pasa `--config`.
/// Linux: `/etc/fastvnc/servidor.toml`. Windows: `%LOCALAPPDATA%\FastVNC\servidor.toml`
/// (carpeta privada del usuario: ahí también van el certificado y el hash).
pub fn ruta_predeterminada() -> PathBuf {
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("FastVNC").join("servidor.toml");
    }
    PathBuf::from("/etc/fastvnc/servidor.toml")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuracion {
    /// Dirección y puerto de escucha, por ejemplo `192.168.100.240:5950`.
    pub escucha: SocketAddr,
    /// Si no está vacía, solo estas IPs pueden conectarse (además de ser privadas).
    #[serde(default)]
    pub ips_permitidas: Vec<IpAddr>,
    /// Carpeta con el certificado, la clave TLS y el hash de la contraseña.
    pub directorio_datos: PathBuf,
    pub fuente: ConfigFuente,
    #[serde(default)]
    pub video: ConfigVideo,
    /// Nombre visible en el visor, por ejemplo el de la VM. Se muestra como
    /// «nombre (equipo)»; sin él, solo el nombre del equipo.
    #[serde(default)]
    pub nombre: Option<String>,
    /// Anunciarse en la LAN (mDNS) para que el visor lo encuentre solo.
    #[serde(default = "verdadero")]
    pub anunciar: bool,
    /// Recibir archivos del visor en `Descargas/FastVNC` (solo la fuente `pantalla`).
    #[serde(default = "verdadero")]
    pub archivos: bool,
    /// Tamaño máximo de un archivo recibido, en MB.
    #[serde(default = "archivos_maximo_mb")]
    pub archivos_maximo_mb: u64,
    /// Dejar que el visor explore las carpetas (solo lectura) y traiga archivos.
    #[serde(default = "verdadero")]
    pub explorar_archivos: bool,
}

fn archivos_maximo_mb() -> u64 {
    2048
}

fn verdadero() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConfigFuente {
    /// Un servidor VNC local (por ejemplo, el integrado de QEMU).
    Rfb {
        host: String,
        puerto: u16,
        /// Archivo con la contraseña del VNC de origen. Por defecto `<directorio_datos>/fuente.pass`.
        #[serde(default)]
        archivo_contrasena: Option<PathBuf>,
    },
    /// La pantalla del propio equipo: en Windows con DXGI y SendInput; en Linux, el
    /// escritorio X11 de la sesión con DAMAGE y XTEST.
    Pantalla {
        /// Monitor a capturar: 0 es el principal; 1, 2… los demás en el orden del sistema.
        #[serde(default)]
        monitor: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModoVideo {
    /// VDEnc de bajo consumo con calidad constante (CQP): menor latencia.
    Lp,
    /// Encoder completo con bitrate constante (CBR).
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoEncoder {
    /// VAAPI si está disponible; si no, OpenH264 por CPU.
    Auto,
    Vaapi,
    /// Encoder por hardware de Windows (Intel QuickSync, NVIDIA NVENC, AMD AMF).
    MediaFoundation,
    Openh264,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ConfigVideo {
    pub encoder: TipoEncoder,
    /// Solo VAAPI.
    pub modo: ModoVideo,
    /// Parámetro de cuantización en modo `lp` (menor = más calidad).
    pub qp: u8,
    /// Bitrate en modo `normal` de VAAPI y en OpenH264.
    pub bitrate_kbps: u32,
    pub fps_maximo: u16,
    /// Nodo DRM para VAAPI.
    pub dispositivo: PathBuf,
}

impl ConfigVideo {
    /// Parámetros efectivos para un nivel pedido por el visor, a partir de esta configuración.
    pub fn con_nivel(&self, nivel: fastvnc_protocolo::NivelCalidad) -> ConfigVideo {
        use fastvnc_protocolo::NivelCalidad::*;
        // (cambio de QP, factor de bitrate, fps máximos)
        let (qp, factor, fps) = match nivel {
            Automatica => return self.clone(),
            Alta => (-4i16, 1.5f64, self.fps_maximo),
            Equilibrada => (4, 0.6, self.fps_maximo.min(30)),
            Baja => (10, 0.3, self.fps_maximo.min(15)),
        };
        ConfigVideo {
            qp: (self.qp as i16 + qp).clamp(10, 51) as u8,
            bitrate_kbps: ((self.bitrate_kbps as f64 * factor) as u32).max(300),
            fps_maximo: fps,
            ..self.clone()
        }
    }
}

impl Default for ConfigVideo {
    fn default() -> Self {
        Self {
            encoder: TipoEncoder::Auto,
            modo: ModoVideo::Lp,
            qp: 24,
            bitrate_kbps: 8000,
            fps_maximo: 60,
            dispositivo: PathBuf::from("/dev/dri/renderD128"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorConfig {
    #[error("no se pudo leer {ruta}: {error}")]
    Lectura {
        ruta: PathBuf,
        error: std::io::Error,
    },
    #[error("configuración inválida en {ruta}: {error}")]
    Formato {
        ruta: PathBuf,
        error: toml::de::Error,
    },
    #[error("valor inválido: {0}")]
    Valor(String),
}

impl Configuracion {
    pub fn cargar(ruta: &Path) -> Result<Self, ErrorConfig> {
        let texto = std::fs::read_to_string(ruta).map_err(|error| ErrorConfig::Lectura {
            ruta: ruta.to_path_buf(),
            error,
        })?;
        let config: Configuracion =
            toml::from_str(&texto).map_err(|error| ErrorConfig::Formato {
                ruta: ruta.to_path_buf(),
                error,
            })?;
        config.validar()?;
        Ok(config)
    }

    fn validar(&self) -> Result<(), ErrorConfig> {
        if self.escucha.ip().is_unspecified() {
            return Err(ErrorConfig::Valor(
                "`escucha` no puede ser 0.0.0.0 ni ::; usa la IP de la LAN".into(),
            ));
        }
        if let Some(n) = &self.nombre
            && (n.trim().is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control))
        {
            return Err(ErrorConfig::Valor(
                "`nombre` debe tener entre 1 y 40 caracteres, sin caracteres de control".into(),
            ));
        }
        if self.video.fps_maximo == 0 || self.video.fps_maximo > 120 {
            return Err(ErrorConfig::Valor(
                "`video.fps_maximo` debe estar entre 1 y 120".into(),
            ));
        }
        if self.archivos_maximo_mb == 0 || self.archivos_maximo_mb > 1_048_576 {
            return Err(ErrorConfig::Valor(
                "`archivos_maximo_mb` debe estar entre 1 y 1048576".into(),
            ));
        }
        if self.video.qp == 0 || self.video.qp > 51 {
            return Err(ErrorConfig::Valor(
                "`video.qp` debe estar entre 1 y 51".into(),
            ));
        }
        Ok(())
    }

    pub fn ruta_certificado(&self) -> PathBuf {
        self.directorio_datos.join("certificado.der")
    }
    pub fn ruta_clave(&self) -> PathBuf {
        self.directorio_datos.join("clave.der")
    }
    pub fn ruta_hash_contrasena(&self) -> PathBuf {
        self.directorio_datos.join("contrasena.hash")
    }
    pub fn ruta_contrasena_fuente(&self) -> PathBuf {
        match &self.fuente {
            ConfigFuente::Rfb {
                archivo_contrasena: Some(ruta),
                ..
            } => ruta.clone(),
            ConfigFuente::Rfb { .. } | ConfigFuente::Pantalla { .. } => {
                self.directorio_datos.join("fuente.pass")
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn carga_minima_con_valores_por_defecto() {
        let c: Configuracion = toml::from_str(
            r#"
            escucha = "192.168.100.240:5950"
            directorio_datos = "/var/lib/fastvnc"
            [fuente]
            tipo = "rfb"
            host = "127.0.0.1"
            puerto = 5900
            "#,
        )
        .unwrap();
        c.validar().unwrap();
        assert_eq!(c.video.modo, ModoVideo::Lp);
        assert_eq!(
            c.ruta_contrasena_fuente(),
            PathBuf::from("/var/lib/fastvnc/fuente.pass")
        );
    }

    #[test]
    fn rechaza_escuchar_en_todas_las_interfaces() {
        let c: Configuracion = toml::from_str(
            r#"
            escucha = "0.0.0.0:5950"
            directorio_datos = "/tmp"
            [fuente]
            tipo = "rfb"
            host = "127.0.0.1"
            puerto = 5900
            "#,
        )
        .unwrap();
        assert!(c.validar().is_err());
    }

    #[test]
    fn niveles_de_calidad() {
        use fastvnc_protocolo::NivelCalidad;
        let base = ConfigVideo::default(); // qp 24, 8000 kbps, 60 fps
        let alta = base.con_nivel(NivelCalidad::Alta);
        assert_eq!(
            (alta.qp, alta.bitrate_kbps, alta.fps_maximo),
            (20, 12000, 60)
        );
        let baja = base.con_nivel(NivelCalidad::Baja);
        assert_eq!(
            (baja.qp, baja.bitrate_kbps, baja.fps_maximo),
            (34, 2400, 15)
        );
        let eq = base.con_nivel(NivelCalidad::Equilibrada);
        assert_eq!((eq.qp, eq.fps_maximo), (28, 30));
        assert_eq!(base.con_nivel(NivelCalidad::Automatica).qp, 24);
    }

    #[test]
    fn fuente_pantalla_con_monitor_por_defecto() {
        let c: Configuracion = toml::from_str(
            r#"
            escucha = "192.168.100.239:5950"
            directorio_datos = 'C:\Users\x\AppData\Local\FastVNC'
            [fuente]
            tipo = "pantalla"
            "#,
        )
        .unwrap();
        c.validar().unwrap();
        assert!(matches!(c.fuente, ConfigFuente::Pantalla { monitor: 0 }));
    }

    #[test]
    fn rechaza_campos_desconocidos() {
        let r: Result<Configuracion, _> = toml::from_str(
            r#"
            escucha = "10.0.0.1:5950"
            directorio_datos = "/tmp"
            contrasena = "no-va-aqui"
            [fuente]
            tipo = "rfb"
            host = "127.0.0.1"
            puerto = 5900
            "#,
        );
        assert!(r.is_err());
    }
}
