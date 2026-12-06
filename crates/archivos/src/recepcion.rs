//! Recepción de un archivo (ADR-029): del visor en el servidor, o del servidor en el visor.
//!
//! El archivo se escribe en `<carpeta>/.<nombre>.<id>.fastvnc-parcial` y solo se renombra
//! al nombre final si llegó completo y el SHA-256 coincide. Si la sesión se corta o el
//! visor cancela, el parcial se borra al soltar la `Recepcion`.

use fastvnc_protocolo::{
    ArchivoAvance, ArchivoBloque, ArchivoInicio, ArchivoRespuesta, ArchivoResultado, Mensaje,
    NOMBRE_ARCHIVO_MAXIMO,
};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Cada cuántos bytes se confirma el avance al visor (su ventana es de 4 MiB).
pub const AVANCE_CADA: u64 = 1024 * 1024;
/// Intentos de «nombre (n).ext» antes de rendirse.
const COPIAS_MAXIMAS: u32 = 999;

/// Nombres que Windows reserva para dispositivos, con o sin extensión.
const RESERVADOS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Carpeta donde se guardan los archivos recibidos: `Descargas/FastVNC` del usuario
/// (del equipo remoto en el servidor; de este PC en el visor).
pub fn carpeta_destino() -> Option<PathBuf> {
    #[cfg(windows)]
    let descargas = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads"));
    #[cfg(not(windows))]
    let descargas = descargas_xdg();
    descargas.map(|d| d.join("FastVNC"))
}

/// `XDG_DOWNLOAD_DIR` de `~/.config/user-dirs.dirs`; si no, `~/Descargas` o `~/Downloads`.
#[cfg(not(windows))]
fn descargas_xdg() -> Option<PathBuf> {
    let casa = PathBuf::from(std::env::var_os("HOME")?);
    let configurada = std::fs::read_to_string(casa.join(".config/user-dirs.dirs"))
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))
                .map(|v| {
                    v.trim_matches('"')
                        .replace("$HOME", &casa.to_string_lossy())
                })
        })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    Some(configurada.unwrap_or_else(|| {
        let es = casa.join("Descargas");
        if es.is_dir() {
            es
        } else {
            casa.join("Downloads")
        }
    }))
}

/// Solo el nombre, válido en Windows y Linux: sin carpetas, sin caracteres de control ni
/// prohibidos, sin puntos o espacios al final y sin nombres reservados. `None` si no queda
/// nada utilizable.
pub fn limpiar_nombre(nombre: &str) -> Option<String> {
    // Lo que venga después de la última barra: nunca se aceptan rutas.
    let base = nombre.rsplit(['/', '\\']).next().unwrap_or(nombre);
    let limpio: String = base
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            otro => otro,
        })
        .collect();
    let limpio = limpio.trim().trim_end_matches(['.', ' ']).to_string();
    if limpio.is_empty() || limpio == "." || limpio == ".." {
        return None;
    }
    let raiz = limpio
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let limpio = if RESERVADOS.contains(&raiz.as_str()) {
        format!("_{limpio}")
    } else {
        limpio
    };
    // Recorta por bytes sin partir un carácter.
    let mut fin = limpio.len().min(NOMBRE_ARCHIVO_MAXIMO);
    while !limpio.is_char_boundary(fin) {
        fin -= 1;
    }
    Some(limpio[..fin].to_string())
}

/// `nombre`, o `nombre (1).ext`, `nombre (2).ext`… el primero que no exista en `carpeta`.
fn ruta_libre(carpeta: &Path, nombre: &str) -> Option<PathBuf> {
    let directa = carpeta.join(nombre);
    if !directa.exists() {
        return Some(directa);
    }
    let (raiz, extension) = match nombre.rfind('.') {
        Some(i) if i > 0 => (&nombre[..i], &nombre[i..]),
        _ => (nombre, ""),
    };
    (1..=COPIAS_MAXIMAS)
        .map(|n| carpeta.join(format!("{raiz} ({n}){extension}")))
        .find(|r| !r.exists())
}

pub struct Recepcion {
    pub nombre: String,
    pub tamano: u64,
    pub recibido: u64,
    carpeta: PathBuf,
    parcial: PathBuf,
    archivo: Option<std::fs::File>,
    hash: Sha256,
    ultimo_avance: u64,
    terminada: bool,
}

impl Recepcion {
    pub fn iniciar(carpeta: &Path, inicio: &ArchivoInicio, maximo: u64) -> Result<Self, String> {
        let nombre = limpiar_nombre(&inicio.nombre).ok_or("El nombre del archivo no es válido.")?;
        if inicio.tamano > maximo {
            return Err(format!(
                "El archivo pesa {} MB y el máximo en este equipo es {} MB.",
                inicio.tamano.div_ceil(1024 * 1024),
                maximo / (1024 * 1024)
            ));
        }
        std::fs::create_dir_all(carpeta)
            .map_err(|e| format!("No se pudo crear la carpeta de destino: {e}"))?;
        let parcial = carpeta.join(format!(".{nombre}.{}.fastvnc-parcial", inicio.id));
        let archivo = std::fs::File::create(&parcial)
            .map_err(|e| format!("No se pudo crear el archivo: {e}"))?;
        Ok(Self {
            nombre,
            tamano: inicio.tamano,
            recibido: 0,
            carpeta: carpeta.to_path_buf(),
            parcial,
            archivo: Some(archivo),
            hash: Sha256::new(),
            ultimo_avance: 0,
            terminada: false,
        })
    }

    /// Escribe un bloque. Devuelve los bytes recibidos si toca confirmar el avance.
    pub fn escribir(&mut self, bloque: &ArchivoBloque) -> Result<Option<u64>, String> {
        if bloque.desplazamiento != self.recibido {
            return Err("Los datos del archivo llegaron desordenados.".into());
        }
        let total = self.recibido + bloque.datos.len() as u64;
        if total > self.tamano {
            return Err("El archivo es más grande de lo anunciado.".into());
        }
        let archivo = self.archivo.as_mut().ok_or("El archivo ya se cerró.")?;
        archivo
            .write_all(&bloque.datos)
            .map_err(|e| format!("No se pudo escribir el archivo: {e}"))?;
        self.hash.update(&bloque.datos);
        self.recibido = total;
        if self.recibido - self.ultimo_avance >= AVANCE_CADA || self.recibido == self.tamano {
            self.ultimo_avance = self.recibido;
            return Ok(Some(self.recibido));
        }
        Ok(None)
    }

    /// Comprueba tamaño y SHA-256 y deja el archivo con su nombre final, que devuelve.
    pub fn terminar(mut self, sha256: &[u8; 32]) -> Result<String, String> {
        if self.recibido != self.tamano {
            return Err("El archivo llegó incompleto.".into());
        }
        let calculado: [u8; 32] = self.hash.clone().finalize().into();
        if &calculado != sha256 {
            return Err("El archivo llegó dañado (el SHA-256 no coincide).".into());
        }
        let archivo = self.archivo.take().ok_or("El archivo ya se cerró.")?;
        archivo
            .sync_all()
            .map_err(|e| format!("No se pudo guardar el archivo: {e}"))?;
        drop(archivo);
        let destino = ruta_libre(&self.carpeta, &self.nombre)
            .ok_or("Ya hay demasiadas copias con ese nombre.")?;
        std::fs::rename(&self.parcial, &destino)
            .map_err(|e| format!("No se pudo guardar el archivo: {e}"))?;
        self.terminada = true;
        Ok(destino
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default())
    }
}

impl Drop for Recepcion {
    /// Cancelada, cortada o fallida: no queda nada a medias en la carpeta.
    fn drop(&mut self) {
        if !self.terminada {
            drop(self.archivo.take());
            let _ = std::fs::remove_file(&self.parcial);
        }
    }
}

/// Lo que pasó con una recepción, para el registro, avisos o la interfaz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventoRecepcion {
    Iniciado {
        id: u32,
        nombre: String,
        tamano: u64,
    },
    Avance {
        id: u32,
        recibido: u64,
        tamano: u64,
    },
    /// `nombre`: con el que quedó guardado.
    Guardado {
        id: u32,
        nombre: String,
        bytes: u64,
    },
    Fallido {
        id: u32,
        motivo: String,
    },
    Cancelado {
        id: u32,
    },
}

/// Un parcial sin tocar desde hace este tiempo ya no pertenece a ningún envío activo.
const PARCIAL_ABANDONADO: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Borra de `carpeta` los `*.fastvnc-parcial` sin modificar desde hace más de `edad`.
pub fn limpiar_parciales(carpeta: &Path, edad: std::time::Duration) {
    let Ok(lector) = std::fs::read_dir(carpeta) else {
        return;
    };
    for entrada in lector.flatten() {
        let es_parcial = entrada
            .file_name()
            .to_string_lossy()
            .ends_with(".fastvnc-parcial");
        let viejo = entrada
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|e| e >= edad);
        if es_parcial && viejo {
            let _ = std::fs::remove_file(entrada.path());
        }
    }
}

/// Envíos simultáneos que se aceptan como máximo.
const RECEPCIONES_MAXIMAS: usize = 4;

/// Atiende los mensajes del lado que recibe: `ArchivoInicio`, `ArchivoBloque`, `ArchivoFin`
/// y `ArchivoCancelar`. Las operaciones de disco son bloqueantes: en tokio, llamar dentro de
/// `block_in_place`.
pub struct Receptor {
    carpeta: Option<PathBuf>,
    maximo: u64,
    recepciones: HashMap<u32, Recepcion>,
    /// Si es `Some`, solo se aceptan estos ids (el visor solo recibe lo que pidió).
    esperados: Option<HashSet<u32>>,
}

impl Receptor {
    /// Acepta cualquier envío hasta `maximo` bytes. Sin carpeta, los rechaza todos.
    /// Borra los parciales viejos que dejó un proceso que terminó a la fuerza.
    pub fn nuevo(carpeta: Option<PathBuf>, maximo: u64) -> Self {
        if let Some(c) = &carpeta {
            limpiar_parciales(c, PARCIAL_ABANDONADO);
        }
        Self {
            carpeta,
            maximo,
            recepciones: HashMap::new(),
            esperados: None,
        }
    }

    /// Solo acepta los ids anunciados con `esperar`.
    pub fn solo_pedidos(mut self) -> Self {
        self.esperados = Some(HashSet::new());
        self
    }

    pub fn esperar(&mut self, id: u32) {
        if let Some(e) = &mut self.esperados {
            e.insert(id);
        }
    }

    /// Abandona una recepción (borra lo parcial). `true` si estaba en curso.
    pub fn cancelar(&mut self, id: u32) -> bool {
        if let Some(e) = &mut self.esperados {
            e.remove(&id);
        }
        self.recepciones.remove(&id).is_some()
    }

    /// ¿Este mensaje es de una recepción (en curso o por empezar)?
    pub fn es_suyo(&self, m: &Mensaje) -> bool {
        match m {
            Mensaje::ArchivoInicio(_) => true,
            Mensaje::ArchivoBloque(b) => self.recepciones.contains_key(&b.id),
            Mensaje::ArchivoFin(f) => self.recepciones.contains_key(&f.id),
            Mensaje::ArchivoCancelar(c) => self.recepciones.contains_key(&c.id),
            _ => false,
        }
    }

    /// Devuelve la respuesta para el otro lado (si hay) y lo que pasó (si importa).
    pub fn atender(&mut self, m: &Mensaje) -> (Option<Mensaje>, Option<EventoRecepcion>) {
        match m {
            Mensaje::ArchivoInicio(a) => {
                let id = a.id;
                let resultado = if self.esperados.as_ref().is_some_and(|e| !e.contains(&id)) {
                    Err("Este archivo no se pidió.".to_string())
                } else if self.recepciones.contains_key(&id) {
                    Err("Ese envío ya está en curso.".to_string())
                } else if self.recepciones.len() >= RECEPCIONES_MAXIMAS {
                    Err("Hay demasiados envíos a la vez.".to_string())
                } else {
                    match &self.carpeta {
                        Some(c) => Recepcion::iniciar(c, a, self.maximo),
                        None => Err("No hay carpeta de descargas en este equipo.".to_string()),
                    }
                };
                let (aceptado, motivo, evento) = match resultado {
                    Ok(r) => {
                        let evento = EventoRecepcion::Iniciado {
                            id,
                            nombre: r.nombre.clone(),
                            tamano: r.tamano,
                        };
                        self.recepciones.insert(id, r);
                        (true, String::new(), evento)
                    }
                    Err(motivo) => {
                        if let Some(e) = &mut self.esperados {
                            e.remove(&id);
                        }
                        let evento = EventoRecepcion::Fallido {
                            id,
                            motivo: motivo.clone(),
                        };
                        (false, motivo, evento)
                    }
                };
                (
                    Some(Mensaje::ArchivoRespuesta(ArchivoRespuesta {
                        id,
                        aceptado,
                        motivo,
                    })),
                    Some(evento),
                )
            }
            Mensaje::ArchivoBloque(b) => {
                let id = b.id;
                let Some(r) = self.recepciones.get_mut(&id) else {
                    return (None, None);
                };
                let tamano = r.tamano;
                match r.escribir(b) {
                    Ok(Some(recibido)) => (
                        Some(Mensaje::ArchivoAvance(ArchivoAvance { id, recibido })),
                        Some(EventoRecepcion::Avance {
                            id,
                            recibido,
                            tamano,
                        }),
                    ),
                    Ok(None) => (None, None),
                    Err(detalle) => {
                        // Al soltar la recepción se borra el parcial.
                        self.cancelar(id);
                        (
                            Some(Mensaje::ArchivoResultado(ArchivoResultado {
                                id,
                                correcto: false,
                                detalle: detalle.clone(),
                            })),
                            Some(EventoRecepcion::Fallido {
                                id,
                                motivo: detalle,
                            }),
                        )
                    }
                }
            }
            Mensaje::ArchivoFin(f) => {
                let id = f.id;
                let Some(r) = self.recepciones.remove(&id) else {
                    return (None, None);
                };
                if let Some(e) = &mut self.esperados {
                    e.remove(&id);
                }
                let bytes = r.tamano;
                let (correcto, detalle, evento) = match r.terminar(&f.sha256) {
                    Ok(nombre) => {
                        let evento = EventoRecepcion::Guardado {
                            id,
                            nombre: nombre.clone(),
                            bytes,
                        };
                        (true, nombre, evento)
                    }
                    Err(motivo) => (
                        false,
                        motivo.clone(),
                        EventoRecepcion::Fallido { id, motivo },
                    ),
                };
                (
                    Some(Mensaje::ArchivoResultado(ArchivoResultado {
                        id,
                        correcto,
                        detalle,
                    })),
                    Some(evento),
                )
            }
            Mensaje::ArchivoCancelar(c) if self.cancelar(c.id) => {
                (None, Some(EventoRecepcion::Cancelado { id: c.id }))
            }
            _ => (None, None),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn carpeta(nombre: &str) -> PathBuf {
        let c = std::env::temp_dir().join(format!("fastvnc-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&c);
        c
    }

    fn inicio(id: u32, nombre: &str, tamano: u64) -> ArchivoInicio {
        ArchivoInicio {
            id,
            nombre: nombre.into(),
            tamano,
        }
    }

    fn enviar(r: &mut Recepcion, datos: &[u8]) {
        for (i, trozo) in datos.chunks(3).enumerate() {
            r.escribir(&ArchivoBloque {
                id: 0,
                desplazamiento: (i * 3) as u64,
                datos: trozo.to_vec(),
            })
            .unwrap();
        }
    }

    #[test]
    fn nombres_seguros() {
        assert_eq!(
            limpiar_nombre("informe.pdf").as_deref(),
            Some("informe.pdf")
        );
        assert_eq!(
            limpiar_nombre("../../etc/passwd").as_deref(),
            Some("passwd")
        );
        assert_eq!(
            limpiar_nombre("C:\\Windows\\win.ini").as_deref(),
            Some("win.ini")
        );
        assert_eq!(limpiar_nombre("a<b>c?.txt").as_deref(), Some("a_b_c_.txt"));
        assert_eq!(limpiar_nombre("con.txt").as_deref(), Some("_con.txt"));
        assert_eq!(limpiar_nombre("NUL").as_deref(), Some("_NUL"));
        assert_eq!(limpiar_nombre("nota. . ").as_deref(), Some("nota"));
        assert_eq!(
            limpiar_nombre("línea\nnueva.txt").as_deref(),
            Some("líneanueva.txt")
        );
        assert_eq!(limpiar_nombre(".."), None);
        assert_eq!(limpiar_nombre("carpeta/"), None);
        assert_eq!(limpiar_nombre(" "), None);
        let largo = limpiar_nombre(&"ñ".repeat(300)).unwrap();
        assert!(largo.len() <= NOMBRE_ARCHIVO_MAXIMO && largo.chars().all(|c| c == 'ñ'));
    }

    #[test]
    fn recibe_verifica_y_no_pisa() {
        let c = carpeta("recepcion");
        let datos = b"hola FastVNC, esto es un archivo";
        let sha: [u8; 32] = Sha256::digest(datos).into();
        for esperado in ["dato.txt", "dato (1).txt"] {
            let mut r = Recepcion::iniciar(&c, &inicio(1, "dato.txt", datos.len() as u64), 1 << 20)
                .unwrap();
            enviar(&mut r, datos);
            assert_eq!(r.terminar(&sha).unwrap(), esperado);
            assert_eq!(std::fs::read(c.join(esperado)).unwrap(), datos);
        }
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn errores_no_dejan_parciales() {
        let c = carpeta("errores");
        let datos = b"0123456789";
        let tam = datos.len() as u64;
        // SHA-256 distinto.
        let mut r = Recepcion::iniciar(&c, &inicio(2, "a.bin", tam), 1 << 20).unwrap();
        enviar(&mut r, datos);
        assert!(r.terminar(&[0; 32]).unwrap_err().contains("dañado"));
        // Cancelado a la mitad (se suelta sin terminar).
        let mut r = Recepcion::iniciar(&c, &inicio(3, "b.bin", tam), 1 << 20).unwrap();
        r.escribir(&ArchivoBloque {
            id: 3,
            desplazamiento: 0,
            datos: datos[..4].to_vec(),
        })
        .unwrap();
        drop(r);
        // Bloque desordenado y bloque que se pasa del tamaño.
        let mut r = Recepcion::iniciar(&c, &inicio(4, "c.bin", 4), 1 << 20).unwrap();
        let fuera = ArchivoBloque {
            id: 4,
            desplazamiento: 2,
            datos: vec![1],
        };
        assert!(r.escribir(&fuera).is_err());
        let grande = ArchivoBloque {
            id: 4,
            desplazamiento: 0,
            datos: vec![1; 5],
        };
        assert!(r.escribir(&grande).is_err());
        drop(r);
        // Demasiado grande para la configuración.
        assert!(Recepcion::iniciar(&c, &inicio(5, "d.bin", 2 << 20), 1 << 20).is_err());
        let restantes: Vec<_> = std::fs::read_dir(&c).unwrap().collect();
        assert!(
            restantes.is_empty(),
            "no deben quedar parciales: {restantes:?}"
        );
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn avance_cada_mib() {
        let c = carpeta("avance");
        let tam = 3 * AVANCE_CADA + 10;
        let mut r = Recepcion::iniciar(&c, &inicio(6, "e.bin", tam), u64::MAX).unwrap();
        let mut avisos = Vec::new();
        let bloque = 256 * 1024;
        let mut pos = 0u64;
        while pos < tam {
            let n = bloque.min(tam - pos);
            if let Some(a) = r
                .escribir(&ArchivoBloque {
                    id: 6,
                    desplazamiento: pos,
                    datos: vec![7; n as usize],
                })
                .unwrap()
            {
                avisos.push(a);
            }
            pos += n;
        }
        assert_eq!(
            avisos,
            vec![AVANCE_CADA, 2 * AVANCE_CADA, 3 * AVANCE_CADA, tam]
        );
        drop(r);
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn limpia_solo_parciales_viejos() {
        let c = carpeta("parciales");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join(".a.1.fastvnc-parcial"), b"x").unwrap();
        std::fs::write(c.join("a.txt"), b"x").unwrap();
        limpiar_parciales(&c, std::time::Duration::from_secs(3600));
        assert!(
            c.join(".a.1.fastvnc-parcial").exists(),
            "uno reciente se respeta"
        );
        limpiar_parciales(&c, std::time::Duration::ZERO);
        assert!(!c.join(".a.1.fastvnc-parcial").exists());
        assert!(c.join("a.txt").exists(), "lo demás no se toca");
        let _ = std::fs::remove_dir_all(&c);
    }

    #[test]
    fn receptor_solo_acepta_lo_pedido() {
        let c = carpeta("receptor");
        let mut r = Receptor::nuevo(Some(c.clone()), 1 << 20).solo_pedidos();
        let inicio_msg = |id| Mensaje::ArchivoInicio(inicio(id, "x.txt", 3));
        let (resp, _) = r.atender(&inicio_msg(9));
        assert!(matches!(resp, Some(Mensaje::ArchivoRespuesta(a)) if !a.aceptado));
        r.esperar(9);
        let (resp, ev) = r.atender(&inicio_msg(9));
        assert!(matches!(resp, Some(Mensaje::ArchivoRespuesta(a)) if a.aceptado));
        assert!(matches!(ev, Some(EventoRecepcion::Iniciado { id: 9, .. })));
        let bloque = Mensaje::ArchivoBloque(ArchivoBloque {
            id: 9,
            desplazamiento: 0,
            datos: b"abc".to_vec(),
        });
        assert!(r.es_suyo(&bloque));
        r.atender(&bloque);
        let sha: [u8; 32] = Sha256::digest(b"abc").into();
        let (resp, ev) = r.atender(&Mensaje::ArchivoFin(fastvnc_protocolo::ArchivoFin {
            id: 9,
            sha256: sha,
        }));
        assert!(matches!(resp, Some(Mensaje::ArchivoResultado(a)) if a.correcto));
        assert!(matches!(
            ev,
            Some(EventoRecepcion::Guardado { bytes: 3, .. })
        ));
        assert_eq!(std::fs::read(c.join("x.txt")).unwrap(), b"abc");
        // Ya no se espera: un segundo envío con el mismo id se rechaza.
        let (resp, _) = r.atender(&inicio_msg(9));
        assert!(matches!(resp, Some(Mensaje::ArchivoRespuesta(a)) if !a.aceptado));
        let _ = std::fs::remove_dir_all(&c);
    }
}
