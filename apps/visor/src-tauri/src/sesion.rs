//! Sesión activa del visor: conexión, reenvío de video a la UI y envío de entrada.
//!
//! El video y el cursor viajan a la UI por un canal binario de Tauri (sin JSON ni base64):
//! - Video:  `[1][clave u8][numero u64 LE][marca_us u64 LE][Annex B...]`
//! - Cursor: `[2][ancho u16 LE][alto u16 LE][punto_x u16 LE][punto_y u16 LE][RGBA...]`
//!
//! Los eventos pequeños (resolución, latencia, desconexión, avisos) van por un canal JSON.
//!
//! El portapapeles se comparte si el servidor lo anuncia y el usuario no lo desactivó: lo
//! copiado en Windows se envía solo con la ventana del visor enfocada.

use fastvnc_cliente::{EscritorSesion, LectorSesion};
use fastvnc_portapapeles::{Cambio, Portapapeles};
use fastvnc_protocolo::{
    Adios, Mensaje, PORTAPAPELES_MAXIMO, Ping, Portapapeles as MensajePortapapeles,
};
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::ipc::{Channel, Response};
use tokio::sync::mpsc;

pub const VIDEO: u8 = 1;
pub const CURSOR: u8 = 2;

/// El servidor responde un Pong por segundo: si en este tiempo no llega nada, la conexión
/// murió sin cerrarse (por ejemplo, se cayó el Wi-Fi) y se pasa a reconectar.
const TIEMPO_SIN_DATOS: Duration = Duration::from_secs(5);

/// Preferencia "Compartir portapapeles" de Ajustes (la UI la fija al iniciar y al cambiarla).
static COMPARTIR_PORTAPAPELES: AtomicBool = AtomicBool::new(true);

pub fn compartir_portapapeles(activo: bool) {
    COMPARTIR_PORTAPAPELES.store(activo, Ordering::Relaxed);
}

/// Sesión (pestaña) a la vista; 0 si ninguna. Solo ella comparte el portapapeles y recibe
/// las teclas del sistema, para no mezclar lo copiado entre equipos.
static SESION_A_LA_VISTA: AtomicU32 = AtomicU32::new(0);

pub fn fijar_a_la_vista(id: u32) {
    SESION_A_LA_VISTA.store(id, Ordering::Relaxed);
}

pub fn a_la_vista() -> u32 {
    SESION_A_LA_VISTA.load(Ordering::Relaxed)
}

/// El portapapeles está activo en Ajustes y la sesión `id` está a la vista.
fn compartiendo(id: u32) -> bool {
    COMPARTIR_PORTAPAPELES.load(Ordering::Relaxed) && a_la_vista() == id
}

#[derive(Clone, Serialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum EventoSesion {
    Resolucion {
        ancho: u16,
        alto: u16,
    },
    Latencia {
        rtt_ms: f64,
    },
    Desconectado {
        motivo: String,
    },
    /// Aviso para el usuario que no corta la sesión (se muestra como notificación).
    Aviso {
        mensaje: String,
    },
    /// Monitores del equipo remoto y cuál se ve; `aviso` explica un cambio fallido.
    Monitores {
        monitores: Vec<fastvnc_protocolo::InfoMonitor>,
        actual: u8,
        aviso: String,
    },
    /// Estado de un archivo enviado al equipo remoto.
    Archivo {
        id: u32,
        nombre: String,
        tamano: u64,
        /// Bytes ya guardados en el equipo remoto.
        confirmado: u64,
        estado: EstadoArchivo,
        /// Nombre final si quedó guardado; motivo si falló.
        detalle: String,
        /// Del equipo remoto a este PC (si no, de este PC al remoto).
        bajada: bool,
    },
    /// Lo que mide el servidor, una vez por segundo.
    Servidor {
        fps: f64,
        kbps: u32,
        conversion_ms: f64,
        codificacion_ms: f64,
        codificador: String,
        fps_maximo: u16,
        qp: u8,
        bitrate_kbps: u32,
        escalon: Option<u8>,
    },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoArchivo {
    EnCola,
    Enviando,
    Listo,
    Error,
    Cancelado,
}

/// Archivo que se está enviando: id y por dónde le llegan sus respuestas.
type ArchivoActivo = Arc<std::sync::Mutex<Option<(u32, mpsc::Sender<Mensaje>)>>>;

/// Cola de archivos por enviar, de uno en uno (ADR-029).
struct Envios {
    cola: mpsc::UnboundedSender<(u32, PathBuf)>,
    activo: ArchivoActivo,
    cancelados: Arc<std::sync::Mutex<HashSet<u32>>>,
    siguiente: AtomicU32,
}

fn nombre_y_tamano(ruta: &std::path::Path) -> (String, u64) {
    let nombre = ruta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ruta.to_string_lossy().into_owned());
    (
        nombre,
        std::fs::metadata(ruta).map(|m| m.len()).unwrap_or(0),
    )
}

pub fn evento_archivo(
    id: u32,
    nombre: &str,
    tamano: u64,
    confirmado: u64,
    estado: EstadoArchivo,
    detalle: String,
    bajada: bool,
) -> EventoSesion {
    EventoSesion::Archivo {
        id,
        nombre: nombre.to_string(),
        tamano,
        confirmado,
        estado,
        detalle,
        bajada,
    }
}

/// Id del envío al que pertenece una respuesta del servidor.
fn id_archivo(m: &Mensaje) -> Option<u32> {
    match m {
        Mensaje::ArchivoRespuesta(r) => Some(r.id),
        Mensaje::ArchivoAvance(a) => Some(a.id),
        Mensaje::ArchivoResultado(r) => Some(r.id),
        Mensaje::ArchivoCancelar(c) => Some(c.id),
        _ => None,
    }
}

/// Los bloques van por la cola de comandos de la sesión; las respuestas, por el lector.
struct CanalVisor<'a> {
    comandos: &'a mpsc::Sender<Comando>,
    respuestas: &'a mut mpsc::Receiver<Mensaje>,
}

impl fastvnc_cliente::archivos::CanalArchivo for CanalVisor<'_> {
    async fn enviar(&mut self, m: Mensaje) -> Result<(), String> {
        self.comandos
            .send(Comando::Mensaje(m))
            .await
            .map_err(|_| "La sesión terminó.".to_string())
    }

    async fn recibir(&mut self, espera: Duration) -> Result<Option<Mensaje>, String> {
        match tokio::time::timeout(espera, self.respuestas.recv()).await {
            Ok(Some(m)) => Ok(Some(m)),
            Ok(None) => Err("La sesión terminó.".to_string()),
            Err(_) => Ok(None),
        }
    }
}

/// Envía los archivos de la cola uno tras otro e informa su avance a la UI.
async fn trabajar_envios(
    mut cola: mpsc::UnboundedReceiver<(u32, PathBuf)>,
    activo: ArchivoActivo,
    cancelados: Arc<std::sync::Mutex<HashSet<u32>>>,
    comandos: mpsc::Sender<Comando>,
    eventos: Channel<EventoSesion>,
) {
    while let Some((id, ruta)) = cola.recv().await {
        let (nombre, tamano) = nombre_y_tamano(&ruta);
        let cancelado = cancelados
            .lock()
            .map(|mut c| c.remove(&id))
            .unwrap_or(false);
        if cancelado {
            let _ = eventos.send(evento_archivo(
                id,
                &nombre,
                tamano,
                0,
                EstadoArchivo::Cancelado,
                String::new(),
                false,
            ));
            continue;
        }
        let (tx_respuestas, mut rx_respuestas) = mpsc::channel::<Mensaje>(64);
        if let Ok(mut a) = activo.lock() {
            *a = Some((id, tx_respuestas));
        }
        let _ = eventos.send(evento_archivo(
            id,
            &nombre,
            tamano,
            0,
            EstadoArchivo::Enviando,
            String::new(),
            false,
        ));
        let mut ultimo_aviso = Instant::now();
        let resultado = fastvnc_cliente::archivos::enviar_archivo(
            &ruta,
            id,
            &mut CanalVisor {
                comandos: &comandos,
                respuestas: &mut rx_respuestas,
            },
            |confirmado, total| {
                // Como mucho 5 avisos por segundo a la UI.
                if confirmado == total || ultimo_aviso.elapsed() >= Duration::from_millis(200) {
                    ultimo_aviso = Instant::now();
                    let _ = eventos.send(evento_archivo(
                        id,
                        &nombre,
                        total,
                        confirmado,
                        EstadoArchivo::Enviando,
                        String::new(),
                        false,
                    ));
                }
            },
        )
        .await;
        if let Ok(mut a) = activo.lock() {
            *a = None;
        }
        let evento = match resultado {
            Ok(guardado) => evento_archivo(
                id,
                &nombre,
                tamano,
                tamano,
                EstadoArchivo::Listo,
                guardado,
                false,
            ),
            Err(fastvnc_cliente::archivos::ErrorEnvio::Cancelado) => evento_archivo(
                id,
                &nombre,
                tamano,
                0,
                EstadoArchivo::Cancelado,
                String::new(),
                false,
            ),
            Err(e) => evento_archivo(
                id,
                &nombre,
                tamano,
                0,
                EstadoArchivo::Error,
                e.to_string(),
                false,
            ),
        };
        let _ = eventos.send(evento);
    }
}

/// Comandos que la UI envía a la sesión.
pub enum Comando {
    Mensaje(Mensaje),
    Cerrar,
}

pub struct SesionActiva {
    pub comandos: mpsc::Sender<Comando>,
    /// Cierre pedido por el visor: el lector no debe reportarlo como desconexión inesperada.
    cerrando: Arc<AtomicBool>,
    tareas: Vec<tauri::async_runtime::JoinHandle<()>>,
    /// `None` si el servidor no recibe archivos.
    envios: Option<Envios>,
    /// `None` si el servidor no deja explorar ni traer archivos.
    pub descargas: Option<crate::descargas::Descargas>,
    eventos: Channel<EventoSesion>,
}

impl SesionActiva {
    /// Pone los archivos en la cola de envío. Error si este servidor no recibe archivos.
    pub fn enviar_archivos(&self, rutas: Vec<PathBuf>) -> Result<(), String> {
        let envios = self
            .envios
            .as_ref()
            .ok_or("Este equipo no recibe archivos.")?;
        for ruta in rutas {
            let id = envios.siguiente.fetch_add(1, Ordering::Relaxed);
            let (nombre, tamano) = nombre_y_tamano(&ruta);
            let _ = self.eventos.send(evento_archivo(
                id,
                &nombre,
                tamano,
                0,
                EstadoArchivo::EnCola,
                String::new(),
                false,
            ));
            envios
                .cola
                .send((id, ruta))
                .map_err(|_| "La sesión terminó.".to_string())?;
        }
        Ok(())
    }

    /// Cancela un envío en curso o en cola.
    pub fn cancelar_archivo(&self, id: u32) {
        let Some(envios) = &self.envios else { return };
        let en_curso = envios.activo.lock().ok().and_then(|a| {
            a.as_ref()
                .filter(|(i, _)| *i == id)
                .map(|(_, tx)| tx.clone())
        });
        match en_curso {
            // Le llega como si el servidor lo hubiera cancelado: avisa al servidor y termina.
            Some(tx) => {
                let _ = tx.try_send(Mensaje::ArchivoCancelar(
                    fastvnc_protocolo::ArchivoCancelar { id },
                ));
            }
            None => {
                if let Ok(mut c) = envios.cancelados.lock() {
                    c.insert(id);
                }
            }
        }
    }

    pub async fn cerrar(&self) {
        self.cerrando.store(true, Ordering::SeqCst);
        let _ = self.comandos.send(Comando::Cerrar).await;
    }
}

impl Drop for SesionActiva {
    fn drop(&mut self) {
        for t in &self.tareas {
            t.abort();
        }
    }
}

fn paquete_video(f: &fastvnc_protocolo::FrameVideo) -> Vec<u8> {
    let mut v = Vec::with_capacity(18 + f.datos.len());
    v.push(VIDEO);
    v.push(f.clave as u8);
    v.extend_from_slice(&f.numero.to_le_bytes());
    v.extend_from_slice(&f.marca_us.to_le_bytes());
    v.extend_from_slice(&f.datos);
    v
}

fn paquete_cursor(c: &fastvnc_protocolo::FormaCursor) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + c.rgba.len());
    v.push(CURSOR);
    for n in [c.ancho, c.alto, c.punto_x, c.punto_y] {
        v.extend_from_slice(&n.to_le_bytes());
    }
    v.extend_from_slice(&c.rgba);
    v
}

/// Abre el portapapeles compartido: lo copiado aquí va a la sesión por `tx`.
fn abrir_portapapeles(
    app: tauri::AppHandle,
    id: u32,
    tx: mpsc::Sender<Comando>,
    eventos: Channel<EventoSesion>,
) -> Option<Portapapeles> {
    let al_cambiar = move |cambio| match cambio {
        Cambio::Texto(texto) => tx
            .blocking_send(Comando::Mensaje(Mensaje::Portapapeles(
                MensajePortapapeles { texto },
            )))
            .is_ok(),
        Cambio::Demasiado { bytes } => {
            let _ = eventos.send(EventoSesion::Aviso {
                mensaje: format!(
                    "El texto copiado ({:.1} MB) supera el límite de {} MB y no se envió.",
                    bytes as f64 / 1_048_576.0,
                    PORTAPAPELES_MAXIMO / 1_048_576
                ),
            });
            true
        }
    };
    // Solo con la ventana enfocada: lo que se copie con el visor en segundo plano (por
    // ejemplo, una contraseña) no viaja al equipo remoto.
    let puede_leer = move || {
        compartiendo(id)
            && app
                .get_webview_window("main")
                .and_then(|v| v.is_focused().ok())
                .unwrap_or(false)
    };
    // El visor sí envía lo que ya estaba copiado: copiar y luego conectar es lo habitual.
    match Portapapeles::iniciar(true, al_cambiar, puede_leer) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("Portapapeles no disponible: {e}");
            None
        }
    }
}

pub fn iniciar(
    app: tauri::AppHandle,
    id: u32,
    mut lector: LectorSesion,
    mut escritor: EscritorSesion,
    canal_video: Channel<Response>,
    canal_eventos: Channel<EventoSesion>,
    // Capacidades del servidor: portapapeles, archivos y explorar.
    capacidades: u32,
) -> SesionActiva {
    use fastvnc_protocolo::capacidades as cap;
    let con_portapapeles = capacidades & cap::PORTAPAPELES != 0;
    let con_archivos = capacidades & cap::ARCHIVOS != 0;
    let con_explorar = capacidades & cap::EXPLORAR != 0;
    let (tx, mut rx) = mpsc::channel::<Comando>(512);
    let inicio = Instant::now();
    let cerrando = Arc::new(AtomicBool::new(false));
    let cerrando_lector = cerrando.clone();
    let portapapeles = con_portapapeles
        .then(|| abrir_portapapeles(app, id, tx.clone(), canal_eventos.clone()))
        .flatten();

    let eventos_sesion = canal_eventos.clone();
    let activo_archivo: ArchivoActivo = Arc::new(std::sync::Mutex::new(None));
    let activo_lector = activo_archivo.clone();
    let mut tareas_extra = Vec::new();
    let descargas = con_explorar.then(|| {
        let (d, tarea) = crate::descargas::Descargas::iniciar(tx.clone(), canal_eventos.clone());
        tareas_extra.push(tarea);
        d
    });
    let descargas_lector = descargas.clone();
    let envios = con_archivos.then(|| {
        let (cola, rx_cola) = mpsc::unbounded_channel();
        let cancelados = Arc::new(std::sync::Mutex::new(HashSet::new()));
        tareas_extra.push(tauri::async_runtime::spawn(trabajar_envios(
            rx_cola,
            activo_archivo.clone(),
            cancelados.clone(),
            tx.clone(),
            canal_eventos.clone(),
        )));
        Envios {
            cola,
            activo: activo_archivo,
            cancelados,
            siguiente: AtomicU32::new(1),
        }
    });

    // Lector: su propia tarea, nunca se cancela a mitad de un mensaje salvo al cerrar.
    let eventos_lector = canal_eventos.clone();
    let lectura = tauri::async_runtime::spawn(async move {
        let motivo = loop {
            // Cancelar la lectura a medias no importa: si vence, la conexión se abandona.
            let Ok(leido) = tokio::time::timeout(TIEMPO_SIN_DATOS, lector.siguiente()).await else {
                break "Se perdió la conexión con el servidor.".to_string();
            };
            // Listados y descargas los atiende su módulo.
            let leido = match (leido, &descargas_lector) {
                (Ok(m), Some(d)) => match d.atender(m).await {
                    Some(m) => Ok(m),
                    None => continue,
                },
                (otro, _) => otro,
            };
            match leido {
                Ok(Mensaje::FrameVideo(f)) => {
                    if canal_video.send(Response::new(paquete_video(&f))).is_err() {
                        break "La ventana se cerró.".to_string();
                    }
                }
                Ok(Mensaje::FormaCursor(c)) => {
                    let _ = canal_video.send(Response::new(paquete_cursor(&c)));
                }
                Ok(Mensaje::CambioResolucion(r)) => {
                    let _ = eventos_lector.send(EventoSesion::Resolucion {
                        ancho: r.ancho,
                        alto: r.alto,
                    });
                }
                Ok(Mensaje::Pong(p)) => {
                    let ahora = inicio.elapsed().as_micros() as u64;
                    let rtt_ms = ahora.saturating_sub(p.marca_us) as f64 / 1000.0;
                    let _ = eventos_lector.send(EventoSesion::Latencia { rtt_ms });
                }
                Ok(Mensaje::Portapapeles(p)) => {
                    if let Some(destino) = &portapapeles
                        && compartiendo(id)
                    {
                        destino.escribir(p.texto);
                    }
                }
                Ok(Mensaje::EstadisticasServidor(e)) => {
                    let _ = eventos_lector.send(EventoSesion::Servidor {
                        fps: f64::from(e.fps_x10) / 10.0,
                        kbps: e.kbps,
                        conversion_ms: f64::from(e.conversion_us) / 1000.0,
                        codificacion_ms: f64::from(e.codificacion_us) / 1000.0,
                        codificador: e.codificador,
                        fps_maximo: e.fps_maximo,
                        qp: e.qp,
                        bitrate_kbps: e.bitrate_kbps,
                        escalon: e.escalon,
                    });
                }
                Ok(Mensaje::ListaMonitores(l)) => {
                    let _ = eventos_lector.send(EventoSesion::Monitores {
                        monitores: l.monitores,
                        actual: l.actual,
                        aviso: l.aviso,
                    });
                }
                Ok(
                    m @ (Mensaje::ArchivoRespuesta(_)
                    | Mensaje::ArchivoAvance(_)
                    | Mensaje::ArchivoResultado(_)
                    | Mensaje::ArchivoCancelar(_)),
                ) => {
                    let destino = activo_lector.lock().ok().and_then(|a| {
                        a.as_ref()
                            .filter(|(i, _)| Some(*i) == id_archivo(&m))
                            .map(|(_, tx)| tx.clone())
                    });
                    if let Some(tx) = destino {
                        let _ = tx.try_send(m);
                    }
                }
                Ok(Mensaje::Adios(a)) => break a.motivo,
                Ok(_) => {}
                Err(fastvnc_protocolo::ErrorProtocolo::Cerrada) => {
                    break "El servidor cerró la conexión.".into();
                }
                Err(e) => break format!("Error de conexión: {e}"),
            }
        };
        if !cerrando_lector.load(Ordering::SeqCst) {
            let _ = eventos_lector.send(EventoSesion::Desconectado { motivo });
        }
    });

    // Escritor: entrada de la UI y ping cada segundo.
    let escritura = tauri::async_runtime::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(1));
        loop {
            let mensaje = tokio::select! {
                _ = ping.tick() => Mensaje::Ping(Ping { marca_us: inicio.elapsed().as_micros() as u64 }),
                comando = rx.recv() => match comando {
                    Some(Comando::Mensaje(m)) => m,
                    Some(Comando::Cerrar) | None => {
                        let _ = escritor.enviar(&Mensaje::Adios(Adios { motivo: "El visor cerró la sesión.".into() })).await;
                        escritor.cerrar().await;
                        return;
                    }
                },
            };
            if escritor.enviar(&mensaje).await.is_err() {
                let _ = canal_eventos.send(EventoSesion::Desconectado {
                    motivo: "Se perdió la conexión.".into(),
                });
                return;
            }
        }
    });

    let mut tareas = vec![lectura, escritura];
    tareas.extend(tareas_extra);
    SesionActiva {
        comandos: tx,
        cerrando,
        tareas,
        envios,
        descargas,
        eventos: eventos_sesion,
    }
}
