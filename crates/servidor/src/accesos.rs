//! Registro de accesos (ADR-025): quién se conectó, desde qué IP, cuándo y cómo terminó.
//!
//! Una línea por evento en `<directorio_datos>/accesos.log`, en hora UTC. Nunca guarda
//! contraseñas. El nombre del visor lo envía el otro extremo: se limpia de caracteres de
//! control y se recorta para que no pueda falsear líneas del registro.

use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Tamaño a partir del cual `accesos.log` se renombra a `accesos.log.1`.
const TAMANO_MAXIMO: u64 = 1024 * 1024;
/// Largo máximo del nombre del visor en el registro.
const NOMBRE_MAXIMO: usize = 64;
/// Líneas que muestra `fastvnc-servidor accesos` por defecto.
pub const LINEAS_PREDETERMINADAS: usize = 30;
/// Máximo que se lee del final del archivo al listar (protege de archivos enormes).
const LECTURA_MAXIMA: u64 = 2 * TAMANO_MAXIMO;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventoAcceso {
    Entro,
    ContrasenaIncorrecta,
    Bloqueado,
    Ocupado,
    Reemplazo,
    IpNoPermitida,
    Termino(Duration),
    Archivo { nombre: String, bytes: u64 },
    Descarga { nombre: String, bytes: u64 },
}

impl EventoAcceso {
    fn texto(&self) -> String {
        match self {
            Self::Entro => "entró".into(),
            Self::ContrasenaIncorrecta => "contraseña incorrecta".into(),
            Self::Bloqueado => "bloqueado por intentos fallidos".into(),
            Self::Ocupado => "rechazado: ya había otra sesión".into(),
            Self::Reemplazo => "entró y reemplazó su sesión anterior".into(),
            Self::IpNoPermitida => "rechazado: IP no permitida".into(),
            Self::Termino(d) => format!("terminó ({})", duracion(*d)),
            Self::Descarga { nombre, bytes } => {
                format!(
                    "descargó el archivo {} ({})",
                    limpiar(nombre),
                    tamano(*bytes)
                )
            }
            Self::Archivo { nombre, bytes } => {
                format!("envió el archivo {} ({})", limpiar(nombre), tamano(*bytes))
            }
        }
    }
}

pub struct RegistroAccesos {
    ruta: PathBuf,
    escritura: Mutex<()>,
}

impl RegistroAccesos {
    pub fn nuevo(directorio_datos: &Path) -> Self {
        Self {
            ruta: ruta(directorio_datos),
            escritura: Mutex::new(()),
        }
    }

    /// Añade una línea. Un fallo de disco no detiene la sesión: queda en el log del servidor.
    pub fn registrar(&self, ip: IpAddr, visor: &str, evento: &EventoAcceso) {
        let linea = format!(
            "{}  {:<15}  {}  {}\n",
            fecha_utc(SystemTime::now()),
            ip,
            limpiar(visor),
            evento.texto()
        );
        let _guardia = self.escritura.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = self.escribir(&linea) {
            tracing::warn!("no se pudo escribir {}: {e}", self.ruta.display());
        }
    }

    fn escribir(&self, linea: &str) -> std::io::Result<()> {
        if std::fs::metadata(&self.ruta).is_ok_and(|m| m.len() > TAMANO_MAXIMO) {
            let _ = std::fs::rename(&self.ruta, self.ruta.with_extension("log.1"));
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.ruta)?
            .write_all(linea.as_bytes())
    }
}

pub fn ruta(directorio_datos: &Path) -> PathBuf {
    directorio_datos.join("accesos.log")
}

/// Las últimas `n` líneas del registro (vacío si aún no hay accesos).
pub fn ultimas(directorio_datos: &Path, n: usize) -> std::io::Result<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut archivo = match std::fs::File::open(ruta(directorio_datos)) {
        Ok(a) => a,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let largo = archivo.metadata()?.len();
    archivo.seek(SeekFrom::Start(largo.saturating_sub(LECTURA_MAXIMA)))?;
    let mut bytes = Vec::new();
    archivo.take(LECTURA_MAXIMA).read_to_end(&mut bytes)?;
    let texto = String::from_utf8_lossy(&bytes);
    let lineas: Vec<String> = texto.lines().map(str::to_string).collect();
    Ok(lineas[lineas.len().saturating_sub(n)..].to_vec())
}

/// Sin caracteres de control ni saltos de línea, entre comillas y recortado.
fn limpiar(nombre: &str) -> String {
    let limpio: String = nombre
        .chars()
        .filter(|c| !c.is_control())
        .take(NOMBRE_MAXIMO)
        .collect();
    let limpio = limpio.trim();
    if limpio.is_empty() {
        "\"(sin nombre)\"".into()
    } else {
        format!("\"{}\"", limpio.replace('"', "'"))
    }
}

fn tamano(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..MB => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / MB as f64),
    }
}

fn duracion(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// `2026-12-04 15:22:07 UTC` sin dependencias de fechas.
fn fecha_utc(t: SystemTime) -> String {
    let segundos = t
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dias = (segundos / 86_400) as i64;
    let resto = segundos % 86_400;
    let (anio, mes, dia) = civil_desde_dias(dias);
    format!(
        "{anio:04}-{mes:02}-{dia:02} {:02}:{:02}:{:02} UTC",
        resto / 3600,
        (resto % 3600) / 60,
        resto % 60
    )
}

/// Días desde 1970-01-01 a fecha del calendario gregoriano (algoritmo de H. Hinnant).
fn civil_desde_dias(dias: i64) -> (i64, u32, u32) {
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let anio = yoe + era * 400 + i64::from(mes <= 2);
    (anio, mes, dia)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn fechas_utc() {
        assert_eq!(fecha_utc(UNIX_EPOCH), "1970-01-01 00:00:00 UTC");
        // 2026-12-04 15:22:07 UTC
        let t = UNIX_EPOCH + Duration::from_secs(1_796_397_727);
        assert_eq!(fecha_utc(t), "2026-12-04 15:22:07 UTC");
        // 29 de febrero de 2024
        let t = UNIX_EPOCH + Duration::from_secs(1_709_164_800);
        assert_eq!(fecha_utc(t), "2024-02-29 00:00:00 UTC");
    }

    #[test]
    fn el_nombre_no_puede_falsear_lineas() {
        assert_eq!(limpiar("FastVNC Visor (PC)"), "\"FastVNC Visor (PC)\"");
        assert_eq!(
            limpiar("x\n2026-01-01 entró"),
            "\"x2026-01-01 entró\"",
            "sin saltos de línea"
        );
        assert_eq!(limpiar("\u{7}\t "), "\"(sin nombre)\"");
        assert_eq!(limpiar(&"a".repeat(500)).len(), NOMBRE_MAXIMO + 2);
    }

    #[test]
    fn registra_rota_y_lista() {
        let carpeta = std::env::temp_dir().join(format!("fastvnc-accesos-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let registro = RegistroAccesos::nuevo(&carpeta);
        let ip: IpAddr = "192.168.100.18".parse().unwrap();
        registro.registrar(ip, "Visor", &EventoAcceso::ContrasenaIncorrecta);
        registro.registrar(ip, "Visor", &EventoAcceso::Entro);
        registro.registrar(
            ip,
            "Visor",
            &EventoAcceso::Termino(Duration::from_secs(125)),
        );
        let lineas = ultimas(&carpeta, 2).unwrap();
        assert_eq!(lineas.len(), 2);
        assert!(lineas[0].contains("192.168.100.18") && lineas[0].ends_with("entró"));
        assert!(lineas[1].ends_with("terminó (2 min 5 s)"));

        std::fs::write(ruta(&carpeta), vec![b'x'; TAMANO_MAXIMO as usize + 1]).unwrap();
        registro.registrar(ip, "Visor", &EventoAcceso::Entro);
        assert!(carpeta.join("accesos.log.1").exists());
        assert_eq!(ultimas(&carpeta, 10).unwrap().len(), 1, "empieza uno nuevo");

        std::fs::remove_dir_all(&carpeta).unwrap();
        assert!(ultimas(&carpeta, 10).unwrap().is_empty());
    }
}
