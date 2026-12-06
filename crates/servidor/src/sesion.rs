//! Una sesión con un visor: TLS ya establecido → saludo → autenticación → video y entrada.

use crate::accesos::{EventoAcceso, RegistroAccesos};
use crate::adaptacion::{self, ControladorCalidad};
use crate::config::{ConfigFuente, ConfigVideo, Configuracion};
use crate::encoder::{Desglose, EncoderH264, dimensiones_codificables};
use crate::fuentes::rfb::FuenteRfb;
use crate::fuentes::{EntradaFuente, ErrorFuente, EventoFuente, FuentePantalla, ManejadorFuente};
use crate::seguridad::contrasena::HashContrasena;
use crate::seguridad::filtro::LimitadorIntentos;
use fastvnc_archivos::{EventoRecepcion, Receptor};
use fastvnc_portapapeles::{Cambio, Portapapeles};
use fastvnc_protocolo::{
    Adios, ErrorProtocolo, EstadisticasServidor, FrameVideo, Hola, InicioSesion, MaquinaEstados,
    Mensaje, Portapapeles as MensajePortapapeles, Resolucion, ResultadoAuth, VERSION_PROTOCOLO,
    capacidades, escribir_mensaje, leer_mensaje,
};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, WriteHalf};
use tokio::sync::{Notify, Semaphore, mpsc};

const TIEMPO_SALUDO: Duration = Duration::from_secs(15);
/// Si el visor no envía nada en este tiempo (envía Ping cada segundo), se cierra.
const TIEMPO_INACTIVIDAD: Duration = Duration::from_secs(15);
/// Una escritura que no avanza en este tiempo indica que el visor dejó de recibir (red
/// cortada): sin este límite la sesión quedaría colgada hasta que TCP se rinda (minutos)
/// y nadie más podría conectarse.
const TIEMPO_ESCRITURA: Duration = Duration::from_secs(10);
/// Cuánto espera una conexión nueva a que termine la sesión que reemplaza. Menor que el
/// tiempo de conexión del visor (8 s).
const TIEMPO_REEMPLAZO: Duration = Duration::from_secs(4);

/// La sesión activa: desde qué IP y cómo pedirle que termine.
pub struct SesionRegistrada {
    ip: IpAddr,
    reemplazo: Arc<Notify>,
}

/// Estado compartido entre conexiones.
pub struct EstadoServidor {
    pub config: Configuracion,
    pub hash: HashContrasena,
    pub limitador: LimitadorIntentos,
    /// Una sola sesión de control a la vez.
    pub sesion_unica: Semaphore,
    /// La sesión que tiene el permiso. Una conexión nueva y autenticada desde la misma IP
    /// la reemplaza: es el visor que vuelve tras un corte de red, mientras la sesión vieja
    /// aún no se dio cuenta de que su conexión murió.
    pub sesion_activa: std::sync::Mutex<Option<SesionRegistrada>>,
    pub nombre_equipo: String,
    /// Contraseña del VNC de origen en memoria (puente local del visor). Si es `None`, se
    /// lee del archivo de la configuración.
    pub contrasena_fuente: Option<String>,
    /// Registro de accesos en disco; `None` en el puente local del visor.
    pub accesos: Option<RegistroAccesos>,
}

impl EstadoServidor {
    pub fn registrar_acceso(&self, ip: IpAddr, visor: &str, evento: EventoAcceso) {
        if let Some(r) = &self.accesos {
            r.registrar(ip, visor, &evento);
        }
    }
}

/// Registra el fin de la sesión al soltarse, por cualquier camino de salida.
struct GuardiaAcceso<'a> {
    estado: &'a EstadoServidor,
    ip: IpAddr,
    visor: String,
    inicio: Instant,
}

impl Drop for GuardiaAcceso<'_> {
    fn drop(&mut self) {
        self.estado.registrar_acceso(
            self.ip,
            &self.visor,
            EventoAcceso::Termino(self.inicio.elapsed()),
        );
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorSesion {
    #[error(transparent)]
    Protocolo(#[from] ErrorProtocolo),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("tiempo de espera agotado durante el saludo")]
    TiempoAgotado,
    #[error("{0}")]
    Otro(String),
}

impl ErrorSesion {
    /// El visor cortó la conexión a mitad de una escritura: no es un fallo del servidor.
    pub fn es_cierre_del_visor(&self) -> bool {
        match self {
            ErrorSesion::Io(e) | ErrorSesion::Protocolo(ErrorProtocolo::Io(e)) => {
                fastvnc_protocolo::es_cierre(e)
            }
            ErrorSesion::Protocolo(ErrorProtocolo::Cerrada) => true,
            _ => false,
        }
    }
}

pub async fn atender<S>(
    flujo: S,
    ip: IpAddr,
    estado: Arc<EstadoServidor>,
) -> Result<(), ErrorSesion>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut lector, mut escritor) = tokio::io::split(flujo);
    let mut maquina = MaquinaEstados::para_servidor();

    let resultado = tokio::time::timeout(TIEMPO_SALUDO, async {
        // Saludo
        let hola = leer_mensaje(&mut lector).await?;
        maquina.recibir(&hola)?;
        let (nombre_visor, capacidades_visor) = match &hola {
            Mensaje::Hola(h) => (h.nombre.clone(), h.capacidades),
            _ => (String::new(), 0),
        };
        enviar(
            &mut escritor,
            &Mensaje::Hola(Hola {
                version: VERSION_PROTOCOLO,
                nombre: estado.nombre_equipo.clone(),
                capacidades: capacidades_servidor(&estado.config),
            }),
        )
        .await?;

        // Autenticación (un intento por conexión)
        let auth = leer_mensaje(&mut lector).await?;
        maquina.recibir(&auth)?;
        let Mensaje::Autenticar(auth) = auth else {
            return Err(ErrorSesion::Otro("se esperaba Autenticar".into()));
        };
        if let Err(restante) = estado.limitador.verificar(ip, Instant::now()) {
            tracing::warn!(%ip, "intento de autenticación durante bloqueo ({}s restantes)", restante.as_secs());
            estado.registrar_acceso(ip, &nombre_visor, EventoAcceso::Bloqueado);
            rechazar(&mut escritor, "Demasiados intentos fallidos. Espera un minuto e inténtalo de nuevo.").await?;
            return Ok(None);
        }
        let hash = estado.hash.clone();
        let valida = tokio::task::spawn_blocking(move || hash.verificar(&auth.contrasena))
            .await
            .map_err(|e| ErrorSesion::Otro(format!("verificación interrumpida: {e}")))?;
        if !valida {
            estado.limitador.registrar_fallo(ip, Instant::now());
            tracing::warn!(%ip, "autenticación fallida");
            estado.registrar_acceso(ip, &nombre_visor, EventoAcceso::ContrasenaIncorrecta);
            rechazar(&mut escritor, "Contraseña incorrecta.").await?;
            return Ok(None);
        }
        estado.limitador.registrar_exito(ip);
        let mut reemplaza = false;
        let permiso = match estado.sesion_unica.try_acquire() {
            Ok(p) => p,
            Err(_) => {
                let anterior = registro(&estado)
                    .as_ref()
                    .filter(|s| s.ip == ip)
                    .map(|s| s.reemplazo.clone());
                let Some(anterior) = anterior else {
                    tracing::warn!(%ip, "rechazada: ya hay una sesión activa");
                    estado.registrar_acceso(ip, &nombre_visor, EventoAcceso::Ocupado);
                    rechazar(&mut escritor, "Ya hay otra sesión activa en este equipo.").await?;
                    return Ok(None);
                };
                tracing::info!(%ip, "reemplaza la sesión anterior del mismo equipo");
                anterior.notify_one();
                reemplaza = true;
                match tokio::time::timeout(TIEMPO_REEMPLAZO, estado.sesion_unica.acquire()).await {
                    Ok(Ok(p)) => p,
                    _ => {
                        rechazar(&mut escritor, "La sesión anterior aún no terminó. Inténtalo de nuevo.").await?;
                        return Ok(None);
                    }
                }
            }
        };
        tracing::info!(%ip, "autenticación correcta");
        Ok(Some((permiso, nombre_visor, capacidades_visor, reemplaza)))
    })
    .await
    .map_err(|_| ErrorSesion::TiempoAgotado)??;

    let Some((_permiso, nombre_visor, capacidades_visor, reemplaza)) = resultado else {
        return Ok(());
    };
    estado.registrar_acceso(
        ip,
        &nombre_visor,
        if reemplaza {
            EventoAcceso::Reemplazo
        } else {
            EventoAcceso::Entro
        },
    );
    let _guardia_acceso = GuardiaAcceso {
        estado: &estado,
        ip,
        visor: nombre_visor.clone(),
        inicio: Instant::now(),
    };
    // Aviso en el equipo controlado (bandeja o notificación); se retira al terminar.
    let aviso = crate::aviso::iniciar(&estado.config, ip, &nombre_visor);
    enviar(
        &mut escritor,
        &Mensaje::ResultadoAuth(ResultadoAuth {
            aceptado: true,
            mensaje: String::new(),
        }),
    )
    .await?;
    maquina.autenticado();

    let fuente =
        match iniciar_fuente(&estado.config, estado.contrasena_fuente.as_deref(), None).await {
            Ok(f) => f,
            Err(motivo) => {
                tracing::error!("no se pudo iniciar la fuente: {motivo}");
                let _ = enviar(
                    &mut escritor,
                    &Mensaje::Adios(Adios {
                        motivo: motivo_para_visor(&motivo, &estado.config.fuente),
                    }),
                )
                .await;
                return Ok(());
            }
        };

    // Lector en su propia tarea: así una lectura nunca se cancela a medias.
    let (tx_cliente, rx_cliente) = mpsc::channel::<Result<Mensaje, ErrorProtocolo>>(256);
    let lectura = tokio::spawn(async move {
        loop {
            let r = match tokio::time::timeout(TIEMPO_INACTIVIDAD, leer_mensaje(&mut lector)).await
            {
                Ok(r) => r,
                Err(_) => Err(ErrorProtocolo::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "visor inactivo",
                ))),
            };
            let fin = r.is_err() || matches!(r, Ok(Mensaje::Adios(_)));
            if tx_cliente.send(r).await.is_err() || fin {
                break;
            }
        }
    });

    let reemplazo = Arc::new(Notify::new());
    *registro(&estado) = Some(SesionRegistrada {
        ip,
        reemplazo: reemplazo.clone(),
    });
    let mut fuente = fuente;
    let mut reemplazada = false;
    let resultado = tokio::select! {
        r = bucle_sesion(
            &mut escritor,
            maquina,
            rx_cliente,
            &mut fuente,
            &estado,
            capacidades_visor,
            Participante { ip, visor: &nombre_visor, aviso: aviso.as_ref() },
        ) => r,
        // Cancela el bucle aunque esté bloqueado escribiendo a una conexión muerta.
        _ = reemplazo.notified() => {
            tracing::info!(%ip, "sesión reemplazada por una conexión nueva del mismo equipo");
            reemplazada = true;
            Ok(())
        }
    };
    {
        let mut r = registro(&estado);
        if r.as_ref()
            .is_some_and(|s| Arc::ptr_eq(&s.reemplazo, &reemplazo))
        {
            *r = None;
        }
    }
    // Se sueltan las teclas y botones del visor en toda salida, también por error de red:
    // si no, una tecla como Ctrl quedaría presionada en el equipo remoto.
    let _ = fuente.entrada.send(EntradaFuente::SoltarTodo).await;
    // Pequeña espera para que el SoltarTodo llegue a la fuente antes de cerrarla.
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(fuente);
    lectura.abort();
    // Una sesión reemplazada no espera a cerrar su conexión (seguramente muerta): la nueva
    // está esperando el permiso.
    if !reemplazada {
        let _ = tokio::time::timeout(TIEMPO_ESCRITURA, escritor.shutdown()).await;
    }
    tracing::info!(%ip, "sesión terminada");
    resultado
}

fn registro(estado: &EstadoServidor) -> std::sync::MutexGuard<'_, Option<SesionRegistrada>> {
    estado
        .sesion_activa
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Quién está conectado: para el registro de accesos y el aviso en el equipo.
struct Participante<'a> {
    ip: std::net::IpAddr,
    visor: &'a str,
    aviso: Option<&'a crate::aviso::Aviso>,
}

/// Lo que la tarea de una entrega pide al bucle de la sesión.
enum SalidaEntrega {
    Mensaje(Mensaje),
    Fin {
        id: u32,
        nombre: String,
        resultado: Result<u64, String>,
    },
}

/// Archivo que se entrega al visor (ADR-030), en su propia tarea. Se aborta al soltarla.
struct Entrega {
    id: u32,
    nombre: String,
    tamano: u64,
    respuestas: mpsc::Sender<Mensaje>,
    tarea: tokio::task::JoinHandle<()>,
}

impl Entrega {
    fn iniciar(id: u32, ruta: std::path::PathBuf, salida: mpsc::Sender<SalidaEntrega>) -> Self {
        let (respuestas, rx_respuestas) = mpsc::channel(64);
        let nombre = ruta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tamano = std::fs::metadata(&ruta).map(|m| m.len()).unwrap_or(0);
        let nombre_tarea = nombre.clone();
        let tarea = tokio::spawn(async move {
            let nombre = nombre_tarea;
            let mut canal = CanalEntrega {
                salida: salida.clone(),
                respuestas: rx_respuestas,
            };
            let resultado = fastvnc_archivos::enviar_archivo(&ruta, id, &mut canal, |_, _| {})
                .await
                .map(|_| tamano)
                .map_err(|e| e.to_string());
            let _ = salida
                .send(SalidaEntrega::Fin {
                    id,
                    nombre,
                    resultado,
                })
                .await;
        });
        Self {
            id,
            nombre,
            tamano,
            respuestas,
            tarea,
        }
    }
}

impl Drop for Entrega {
    fn drop(&mut self) {
        self.tarea.abort();
    }
}

struct CanalEntrega {
    salida: mpsc::Sender<SalidaEntrega>,
    respuestas: mpsc::Receiver<Mensaje>,
}

impl fastvnc_archivos::CanalArchivo for CanalEntrega {
    async fn enviar(&mut self, m: Mensaje) -> Result<(), String> {
        self.salida
            .send(SalidaEntrega::Mensaje(m))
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

/// Id de una respuesta del visor sobre un archivo.
fn id_respuesta(m: &Mensaje) -> Option<u32> {
    match m {
        Mensaje::ArchivoRespuesta(r) => Some(r.id),
        Mensaje::ArchivoAvance(a) => Some(a.id),
        Mensaje::ArchivoResultado(r) => Some(r.id),
        Mensaje::ArchivoCancelar(c) => Some(c.id),
        _ => None,
    }
}

fn capacidades_servidor(config: &Configuracion) -> u32 {
    // Recibir archivos: solo en el propio escritorio (con una VM no hay dónde dejarlos).
    let archivos = if config.archivos && fastvnc_archivos::carpeta_destino().is_some() {
        capacidades::ARCHIVOS
    } else {
        0
    } | if config.explorar_archivos {
        capacidades::EXPLORAR
    } else {
        0
    };
    let fuente = match config.fuente {
        ConfigFuente::Rfb { .. } => capacidades::FUENTE_VNC,
        // El escritorio del usuario también comparte su portapapeles. El VNC de QEMU no
        // (necesitaría qemu-vdagent en libvirt): el visor lo muestra como "No disponible".
        ConfigFuente::Pantalla { .. } if cfg!(windows) => {
            capacidades::FUENTE_WINDOWS
                | capacidades::PORTAPAPELES
                | capacidades::MONITORES
                | archivos
        }
        ConfigFuente::Pantalla { .. } if cfg!(target_os = "linux") => {
            capacidades::FUENTE_X11 | capacidades::PORTAPAPELES | capacidades::MONITORES | archivos
        }
        // En otras plataformas no hay fuente `pantalla`: no se anuncia ninguna.
        ConfigFuente::Pantalla { .. } => 0,
    };
    capacidades::PAUSA_VIDEO
        | capacidades::CALIDAD_EN_VIVO
        | capacidades::CALIDAD_ADAPTATIVA
        | capacidades::ESTADISTICAS
        | fuente
}

/// Monitores del equipo (solo la fuente `pantalla`). `None` si no se pueden listar.
async fn listar_monitores(config: &Configuracion) -> Option<Vec<fastvnc_protocolo::InfoMonitor>> {
    if !matches!(config.fuente, ConfigFuente::Pantalla { .. }) {
        return None;
    }
    match tokio::task::spawn_blocking(crate::fuentes::listar_monitores).await {
        Ok(Ok(lista)) if !lista.is_empty() => Some(lista),
        Ok(Ok(_)) => None,
        Ok(Err(e)) => {
            tracing::warn!("no se pudo listar los monitores: {e}");
            None
        }
        Err(e) => {
            tracing::warn!("no se pudo listar los monitores: {e}");
            None
        }
    }
}

/// Envía la lista de monitores (si se puede obtener) con `actual` marcado.
async fn enviar_monitores<W: AsyncWrite + Unpin>(
    escritor: &mut W,
    config: &Configuracion,
    actual: u32,
    aviso: String,
) -> Result<(), ErrorProtocolo> {
    let Some(monitores) = listar_monitores(config).await else {
        return Ok(());
    };
    let actual = u8::try_from(actual)
        .unwrap_or(u8::MAX)
        .min(u8::try_from(monitores.len() - 1).unwrap_or(u8::MAX));
    let aviso = aviso.chars().take(200).collect();
    enviar(
        escritor,
        &Mensaje::ListaMonitores(fastvnc_protocolo::ListaMonitores {
            monitores,
            actual,
            aviso,
        }),
    )
    .await
}

/// `monitor`: el monitor a capturar en vez del de la configuración (cambio en la sesión).
async fn iniciar_fuente(
    config: &Configuracion,
    contrasena_memoria: Option<&str>,
    monitor: Option<u32>,
) -> Result<ManejadorFuente, ErrorFuente> {
    let monitor_pantalla = match &config.fuente {
        ConfigFuente::Pantalla { monitor: m } => monitor.unwrap_or(*m),
        ConfigFuente::Rfb { .. } => 0,
    };
    match &config.fuente {
        ConfigFuente::Rfb { host, puerto, .. } => {
            let ruta = config.ruta_contrasena_fuente();
            let contrasena = match (contrasena_memoria, std::fs::read_to_string(&ruta)) {
                (Some(c), _) => Some(c.to_string()),
                (None, Ok(t)) => Some(t.trim_end_matches(['\r', '\n']).to_string()),
                (None, Err(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
                (None, Err(e)) => {
                    return Err(ErrorFuente::Sistema(format!(
                        "no se pudo leer {}: {e}",
                        ruta.display()
                    )));
                }
            };
            let fuente = FuenteRfb {
                host: host.clone(),
                puerto: *puerto,
                contrasena,
            };
            let capacidades = fuente.capacidades();
            tracing::info!(
                "fuente rfb {host}:{puerto} (ve login: {}, cursor separado: {})",
                capacidades.ve_login,
                capacidades.cursor_separado
            );
            fuente.iniciar().await
        }
        ConfigFuente::Pantalla { .. } => crate::fuentes::iniciar_pantalla(monitor_pantalla).await,
    }
}

/// Motivo que ve el usuario cuando la fuente no arranca. Dice qué revisar sin exponer
/// detalles internos (rutas, errores del sistema), que quedan en el registro.
fn motivo_para_visor(error: &ErrorFuente, fuente: &ConfigFuente) -> String {
    match (fuente, error) {
        (
            ConfigFuente::Rfb { host, puerto, .. },
            ErrorFuente::Conexion(_) | ErrorFuente::TiempoAgotado,
        ) => {
            format!(
                "El VNC de origen ({host}:{puerto}) no responde. Si es una VM, comprueba que esté encendida."
            )
        }
        (
            ConfigFuente::Rfb { .. },
            ErrorFuente::AutenticacionRechazada | ErrorFuente::SinContrasena(_),
        ) => "El VNC de origen rechazó la contraseña guardada en el servidor (contrasena-fuente)."
            .into(),
        _ => "La pantalla de origen no está disponible. El registro del servidor tiene el detalle."
            .into(),
    }
}

async fn enviar<W: AsyncWrite + Unpin>(
    escritor: &mut W,
    mensaje: &Mensaje,
) -> Result<(), ErrorProtocolo> {
    con_limite(async {
        escribir_mensaje(escritor, mensaje).await?;
        escritor.flush().await?;
        Ok(())
    })
    .await
}

/// Aplica `TIEMPO_ESCRITURA` a una escritura hacia el visor.
async fn con_limite<T>(
    escritura: impl std::future::Future<Output = Result<T, ErrorProtocolo>>,
) -> Result<T, ErrorProtocolo> {
    tokio::time::timeout(TIEMPO_ESCRITURA, escritura)
        .await
        .unwrap_or_else(|_| {
            Err(ErrorProtocolo::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "el visor dejó de recibir datos",
            )))
        })
}

async fn rechazar<W: AsyncWrite + Unpin>(
    escritor: &mut W,
    mensaje: &str,
) -> Result<(), ErrorProtocolo> {
    enviar(
        escritor,
        &Mensaje::ResultadoAuth(ResultadoAuth {
            aceptado: false,
            mensaje: mensaje.into(),
        }),
    )
    .await
}

fn microsegundos(inicio: Instant) -> u64 {
    inicio.elapsed().as_micros() as u64
}

async fn bucle_sesion<S: AsyncWrite>(
    escritor: &mut WriteHalf<S>,
    mut maquina: MaquinaEstados,
    mut rx_cliente: mpsc::Receiver<Result<Mensaje, ErrorProtocolo>>,
    fuente: &mut ManejadorFuente,
    estado: &EstadoServidor,
    // Bits de `capacidades` que pidió el visor en su Hola.
    capacidades_visor: u32,
    participante: Participante<'_>,
) -> Result<(), ErrorSesion> {
    let con_archivos =
        capacidades_visor & capacidades_servidor(&estado.config) & capacidades::ARCHIVOS != 0;
    let con_explorar =
        capacidades_visor & capacidades_servidor(&estado.config) & capacidades::EXPLORAR != 0;
    let maximo_archivo = estado.config.archivos_maximo_mb.saturating_mul(1024 * 1024);
    let mut receptor = Receptor::nuevo(fastvnc_archivos::carpeta_destino(), maximo_archivo);
    // Archivo que se está entregando al visor (uno a la vez) y lo que su tarea quiere enviar.
    let mut entrega: Option<Entrega> = None;
    let (tx_salida, mut rx_salida) = mpsc::channel::<SalidaEntrega>(16);
    let con_estadisticas = capacidades_visor & capacidades::ESTADISTICAS != 0;
    // Vídeo en pausa: el visor tiene la sesión en una pestaña oculta.
    let mut pausado = false;
    let con_monitores =
        capacidades_visor & capacidades_servidor(&estado.config) & capacidades::MONITORES != 0;
    let mut monitor = match estado.config.fuente {
        ConfigFuente::Pantalla { monitor } => monitor,
        ConfigFuente::Rfb { .. } => 0,
    };
    let mut video = estado.config.video.clone();
    let mut intervalo = Duration::from_secs_f64(1.0 / video.fps_maximo as f64);
    let inicio = Instant::now();

    let (ancho, alto) = {
        let fb = fuente
            .framebuffer
            .lock()
            .map_err(|_| ErrorSesion::Otro("framebuffer envenenado".into()))?;
        (fb.ancho, fb.alto)
    };
    let (ancho_cod, alto_cod) = dimensiones_codificables(ancho, alto);
    enviar(
        escritor,
        &Mensaje::InicioSesion(InicioSesion {
            resolucion: Resolucion {
                ancho: ancho_cod,
                alto: alto_cod,
            },
            fps_objetivo: video.fps_maximo,
            nombre_pantalla: fuente.nombre.chars().take(200).collect(),
        }),
    )
    .await?;

    if con_monitores {
        enviar_monitores(escritor, &estado.config, monitor, String::new()).await?;
    }

    let mut encoder = crear_encoder(ancho, alto, &video)?;
    let mut numero = 0u64;
    // Hay que esperar la primera actualización completa de la fuente antes de codificar.
    let mut pendiente = false;
    let mut proximo = tokio::time::Instant::now();
    let mut medicion = Medicion::default();
    // Calidad adaptativa: solo con el nivel "Automática" (el de inicio).
    let mut adaptativa = true;
    let mut controlador = ControladorCalidad::nuevo(Instant::now());
    let mut escalon: usize = 0;
    let mut ventana = Ventana::default();
    let mut tic = tokio::time::interval(Duration::from_secs(1));
    tic.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    // Portapapeles del escritorio remoto. Si no se puede abrir, la sesión sigue sin él.
    let (tx_portapapeles, mut rx_portapapeles) = mpsc::channel::<Cambio>(4);
    let portapapeles = if capacidades_servidor(&estado.config) & capacidades::PORTAPAPELES != 0 {
        // El texto que ya había no se envía: pisaría el portapapeles del visor al conectar.
        Portapapeles::iniciar(
            false,
            move |c| tx_portapapeles.blocking_send(c).is_ok(),
            || true,
        )
        .inspect_err(|e| tracing::warn!("portapapeles no disponible: {e}"))
        .ok()
    } else {
        None
    };
    let mut portapapeles_activo = portapapeles.is_some();

    let motivo_cierre: String = loop {
        tokio::select! {
            salida = rx_salida.recv() => {
                match salida {
                    Some(SalidaEntrega::Mensaje(m)) => enviar(escritor, &m).await?,
                    Some(SalidaEntrega::Fin { id, nombre, resultado }) => {
                        if entrega.as_ref().is_some_and(|e| e.id == id) {
                            entrega = None;
                        }
                        // El éxito ya se registró al llegar la confirmación del visor.
                        if let Err(e) = resultado {
                            tracing::info!("entrega de «{}» no completada: {e}", nombre.chars().take(80).collect::<String>());
                        }
                    }
                    // tx_salida vive en este bucle: nunca se cierra antes.
                    None => {}
                }
            }
            cambio = rx_portapapeles.recv(), if portapapeles_activo => {
                match cambio {
                    Some(Cambio::Texto(texto)) => {
                        tracing::debug!("portapapeles hacia el visor: {} bytes", texto.len());
                        enviar(escritor, &Mensaje::Portapapeles(MensajePortapapeles { texto })).await?;
                    }
                    Some(Cambio::Demasiado { bytes }) => {
                        tracing::info!("portapapeles de {bytes} bytes: supera el límite, no se envía");
                    }
                    None => portapapeles_activo = false,
                }
            }
            _ = tic.tick(), if con_estadisticas => {
                let e = ventana.estadisticas(encoder.nombre(), &video, adaptativa.then_some(escalon));
                enviar(escritor, &Mensaje::EstadisticasServidor(e)).await?;
                ventana = Ventana::default();
            }
            cambio = fuente.version.changed() => {
                if cambio.is_err() {
                    break "La pantalla de origen se desconectó.".into();
                }
                pendiente = true;
            }
            evento = fuente.eventos.recv() => {
                match evento {
                    Some(EventoFuente::Resolucion { ancho, alto }) => {
                        tracing::info!("cambio de resolución a {ancho}x{alto}");
                        encoder = crear_encoder(ancho, alto, &video)?;
                        let (a, h) = dimensiones_codificables(ancho, alto);
                        enviar(escritor, &Mensaje::CambioResolucion(Resolucion { ancho: a, alto: h })).await?;
                        pendiente = true;
                        // Puede ser un monitor conectado o quitado: la lista se actualiza.
                        if con_monitores {
                            enviar_monitores(escritor, &estado.config, monitor, String::new()).await?;
                        }
                    }
                    Some(EventoFuente::Cursor(forma)) => {
                        enviar(escritor, &Mensaje::FormaCursor(forma)).await?;
                    }
                    Some(EventoFuente::Campana) => {}
                    None => break "La pantalla de origen se desconectó.".into(),
                }
            }
            mensaje = rx_cliente.recv() => {
                let mensaje = match mensaje {
                    Some(Ok(m)) => m,
                    Some(Err(ErrorProtocolo::Cerrada)) | None => break String::new(),
                    Some(Err(e)) => {
                        tracing::warn!("error del visor: {e}");
                        break "Error de protocolo.".into();
                    }
                };
                if let Err(e) = maquina.recibir(&mensaje) {
                    tracing::warn!("mensaje rechazado: {e}");
                    break "Mensaje fuera de orden.".into();
                }
                match mensaje {
                    // Si la tarea de entrada terminó, el teclado y el mouse ya no llegan:
                    // se cierra la sesión en vez de ignorarlos en silencio.
                    Mensaje::Tecla(t) => {
                        if fuente.entrada.send(EntradaFuente::Tecla(t)).await.is_err() {
                            break "Se perdió el control de teclado y mouse.".into();
                        }
                    }
                    Mensaje::Mouse(m) => {
                        if fuente.entrada.send(EntradaFuente::Mouse(m)).await.is_err() {
                            break "Se perdió el control de teclado y mouse.".into();
                        }
                    }
                    Mensaje::PedirKeyframe => { encoder.forzar_keyframe(); pendiente = true; }
                    Mensaje::PausarVideo(p) if p.pausado != pausado => {
                        pausado = p.pausado;
                        tracing::debug!("vídeo {}", if pausado { "en pausa" } else { "reanudado" });
                        if !pausado {
                            // La imagen pudo cambiar mientras tanto: keyframe y un frame nuevo.
                            encoder.forzar_keyframe();
                            pendiente = true;
                        }
                    }
                    Mensaje::Ping(p) => enviar(escritor, &Mensaje::Pong(p)).await?,
                    Mensaje::AjusteCalidad(a) => {
                        // Un nivel elegido a mano se respeta tal cual; "Automática" vuelve a
                        // adaptarse desde la configuración del servidor.
                        adaptativa = a.nivel == fastvnc_protocolo::NivelCalidad::Automatica;
                        controlador = ControladorCalidad::nuevo(Instant::now());
                        escalon = 0;
                        video = estado.config.video.con_nivel(a.nivel);
                        intervalo = Duration::from_secs_f64(1.0 / video.fps_maximo as f64);
                        encoder = recrear_encoder(fuente, &video)?;
                        pendiente = true;
                        tracing::info!(
                            "calidad {:?}: qp {}, {} kbps, {} fps máx.",
                            a.nivel, video.qp, video.bitrate_kbps, video.fps_maximo
                        );
                    }
                    Mensaje::ElegirMonitor(e) if con_monitores && u32::from(e.indice) != monitor => {
                        let pedido = u32::from(e.indice);
                        match iniciar_fuente(&estado.config, estado.contrasena_fuente.as_deref(), Some(pedido)).await {
                            Ok(nueva) => {
                                let _ = fuente.entrada.send(EntradaFuente::SoltarTodo).await;
                                *fuente = nueva;
                                monitor = pedido;
                                encoder = recrear_encoder(fuente, &video)?;
                                let (a, h) = {
                                    let fb = fuente.framebuffer.lock().map_err(|_| ErrorSesion::Otro("framebuffer envenenado".into()))?;
                                    dimensiones_codificables(fb.ancho, fb.alto)
                                };
                                tracing::info!("cambio al monitor {pedido} ({a}x{h})");
                                enviar(escritor, &Mensaje::CambioResolucion(Resolucion { ancho: a, alto: h })).await?;
                                pendiente = true;
                                enviar_monitores(escritor, &estado.config, monitor, String::new()).await?;
                            }
                            Err(motivo) => {
                                tracing::warn!("no se pudo cambiar al monitor {pedido}: {motivo}");
                                let aviso = format!("No se pudo mostrar el monitor {}: {motivo}", pedido + 1);
                                enviar_monitores(escritor, &estado.config, monitor, aviso).await?;
                            }
                        }
                    }
                    // Respuestas del visor a un archivo que se le está entregando.
                    m @ (Mensaje::ArchivoRespuesta(_)
                    | Mensaje::ArchivoAvance(_)
                    | Mensaje::ArchivoResultado(_)
                    | Mensaje::ArchivoCancelar(_))
                        if entrega.as_ref().is_some_and(|e| Some(e.id) == id_respuesta(&m)) =>
                    {
                        if let Some(e) = &entrega {
                            // Se registra en cuanto el visor confirma, aunque cierre enseguida.
                            if let Mensaje::ArchivoResultado(r) = &m
                                && r.correcto
                            {
                                tracing::info!("archivo entregado al visor ({} bytes)", e.tamano);
                                estado.registrar_acceso(participante.ip, participante.visor, EventoAcceso::Descarga { nombre: e.nombre.clone(), bytes: e.tamano });
                            }
                            let _ = e.respuestas.try_send(m);
                        }
                    }
                    m @ (Mensaje::ArchivoInicio(_)
                    | Mensaje::ArchivoBloque(_)
                    | Mensaje::ArchivoFin(_)
                    | Mensaje::ArchivoCancelar(_)) if con_archivos => {
                        let (respuesta, evento) = tokio::task::block_in_place(|| receptor.atender(&m));
                        if let Some(r) = respuesta {
                            enviar(escritor, &r).await?;
                        }
                        match evento {
                            Some(EventoRecepcion::Iniciado { tamano, .. }) => {
                                tracing::info!("recibiendo archivo de {tamano} bytes");
                            }
                            Some(EventoRecepcion::Guardado { nombre, bytes, .. }) => {
                                tracing::info!("archivo recibido ({bytes} bytes)");
                                estado.registrar_acceso(participante.ip, participante.visor, EventoAcceso::Archivo { nombre: nombre.clone(), bytes });
                                if let Some(aviso) = participante.aviso {
                                    aviso.archivo_recibido(&nombre);
                                }
                            }
                            Some(EventoRecepcion::Cancelado { .. }) => {
                                tracing::info!("envío de archivo cancelado por el visor");
                            }
                            _ => {}
                        }
                    }
                    Mensaje::ListarCarpeta(l) if con_explorar => {
                        let contenido = tokio::task::block_in_place(|| crate::explorador::listar(l.id, &l.ruta));
                        enviar(escritor, &Mensaje::ContenidoCarpeta(contenido)).await?;
                    }
                    Mensaje::PedirArchivo(p) if con_explorar => {
                        let id = p.id;
                        let preparado = if entrega.is_some() {
                            Err("Ya hay una descarga en curso.".to_string())
                        } else {
                            tokio::task::block_in_place(|| crate::explorador::archivo_entregable(&p.ruta, maximo_archivo))
                        };
                        match preparado {
                            Ok(ruta) => entrega = Some(Entrega::iniciar(id, ruta, tx_salida.clone())),
                            Err(detalle) => {
                                enviar(escritor, &Mensaje::ArchivoResultado(fastvnc_protocolo::ArchivoResultado { id, correcto: false, detalle })).await?;
                            }
                        }
                    }
                    Mensaje::Portapapeles(p) => {
                        if let Some(destino) = &portapapeles {
                            tracing::debug!("portapapeles desde el visor: {} bytes", p.texto.len());
                            destino.escribir(p.texto);
                        }
                    }
                    Mensaje::Adios(_) => break String::new(),
                    _ => {}
                }
            }
            _ = tokio::time::sleep_until(proximo), if pendiente && !pausado => {
                pendiente = false;
                proximo = tokio::time::Instant::now() + intervalo;
                let marca_us = microsegundos(inicio);
                let t0 = Instant::now();
                // block_in_place: la codificación tarda unos ms y usa la GPU; no debe frenar otras tareas.
                let resultado = tokio::task::block_in_place(|| {
                    // El lock solo dura la conversión: el lector RFB sigue aplicando actualizaciones.
                    {
                        let fb = fuente.framebuffer.lock().map_err(|_| ErrorSesion::Otro("framebuffer envenenado".into()))?;
                        encoder.cargar(&fb).map_err(|e| ErrorSesion::Otro(e.to_string()))?;
                    }
                    let t_conversion = t0.elapsed();
                    let (paquetes, desglose) = encoder.codificar_cargado().map_err(|e| ErrorSesion::Otro(e.to_string()))?;
                    Ok((paquetes, t_conversion, desglose))
                });
                let (paquetes, t_conversion, desglose) = match resultado {
                    Ok(p) => p,
                    // Carrera con un cambio de resolución: se ignora este frame.
                    Err(ErrorSesion::Otro(e)) if e.contains("cambió de tamaño") => continue,
                    Err(e) => return Err(e),
                };
                let t_codificacion = t0.elapsed();
                let bytes: usize = paquetes.iter().map(|p| p.datos.len()).sum();
                let t_envio = Instant::now();
                con_limite(async {
                    for p in paquetes {
                        escribir_mensaje(escritor, &Mensaje::FrameVideo(FrameVideo { numero, marca_us, clave: p.clave, datos: p.datos })).await?;
                        numero += 1;
                    }
                    escritor.flush().await?;
                    Ok(())
                })
                .await?;
                ventana.registrar(bytes, t_conversion, desglose.codificacion);
                medicion.registrar(bytes, t_codificacion, t_conversion, desglose);
                medicion.informar_si_corresponde();
                if adaptativa
                    && let Some(d) = controlador.registrar_envio(t_envio.elapsed(), Instant::now())
                {
                    escalon = d.escalon;
                    let nuevo = adaptacion::video_para(&estado.config.video, d.escalon);
                    // Bajar fps no reinicia el encoder; cambiar QP o bitrate sí (con keyframe).
                    let recrear = nuevo.qp != video.qp || nuevo.bitrate_kbps != video.bitrate_kbps;
                    video = nuevo;
                    intervalo = Duration::from_secs_f64(1.0 / video.fps_maximo as f64);
                    if recrear {
                        encoder = recrear_encoder(fuente, &video)?;
                        pendiente = true;
                    }
                    tracing::info!(
                        "calidad adaptativa: escalón {} ({} fps máx., qp {}, {} kbps); escritura ocupada el {}% del tiempo",
                        d.escalon, video.fps_maximo, video.qp, video.bitrate_kbps, d.ocupacion_pct
                    );
                }
            }
        }
    };

    if !motivo_cierre.is_empty() {
        let _ = enviar(
            escritor,
            &Mensaje::Adios(Adios {
                motivo: motivo_cierre,
            }),
        )
        .await;
    }
    Ok(())
}

fn crear_encoder(ancho: u16, alto: u16, video: &ConfigVideo) -> Result<EncoderH264, ErrorSesion> {
    EncoderH264::nuevo(ancho, alto, video).map_err(|e| ErrorSesion::Otro(e.to_string()))
}

/// Encoder nuevo con el tamaño actual de la fuente. Empieza con un keyframe: el visor no
/// pierde imagen.
fn recrear_encoder(
    fuente: &ManejadorFuente,
    video: &ConfigVideo,
) -> Result<EncoderH264, ErrorSesion> {
    let (ancho, alto) = {
        let fb = fuente
            .framebuffer
            .lock()
            .map_err(|_| ErrorSesion::Otro("framebuffer envenenado".into()))?;
        (fb.ancho, fb.alto)
    };
    crear_encoder(ancho, alto, video)
}

/// Lo enviado en el último segundo, para las estadísticas del visor.
#[derive(Default)]
struct Ventana {
    frames: u32,
    bytes: usize,
    conversion: Duration,
    codificacion: Duration,
    desde: Option<Instant>,
}

impl Ventana {
    fn registrar(&mut self, bytes: usize, conversion: Duration, codificacion: Duration) {
        self.desde.get_or_insert_with(Instant::now);
        self.frames += 1;
        self.bytes += bytes;
        self.conversion += conversion;
        self.codificacion += codificacion;
    }

    fn estadisticas(
        &self,
        codificador: &str,
        video: &ConfigVideo,
        escalon: Option<usize>,
    ) -> EstadisticasServidor {
        // Sobre el tiempo real desde el primer frame (al menos 1 s): el tic puede atrasarse.
        let s = self
            .desde
            .map(|d| d.elapsed().as_secs_f64())
            .unwrap_or(1.0)
            .max(1.0);
        let media_us = |d: Duration| {
            if self.frames == 0 {
                0
            } else {
                u32::try_from(d.as_micros() / u128::from(self.frames)).unwrap_or(u32::MAX)
            }
        };
        EstadisticasServidor {
            fps_x10: (f64::from(self.frames) * 10.0 / s)
                .round()
                .min(f64::from(u16::MAX)) as u16,
            kbps: (self.bytes as f64 * 8.0 / 1000.0 / s)
                .round()
                .min(f64::from(u32::MAX)) as u32,
            conversion_us: media_us(self.conversion),
            codificacion_us: media_us(self.codificacion),
            codificador: codificador
                .chars()
                .take(fastvnc_protocolo::CODIFICADOR_MAXIMO)
                .collect(),
            fps_maximo: video.fps_maximo,
            qp: video.qp,
            bitrate_kbps: video.bitrate_kbps,
            escalon: escalon.map(|e| u8::try_from(e).unwrap_or(u8::MAX)),
        }
    }
}

/// Estadísticas que se registran en el log cada 10 s.
#[derive(Default)]
struct Medicion {
    frames: u32,
    bytes: usize,
    codificacion_total: Duration,
    conversion_total: Duration,
    encoder_total: Duration,
    desde: Option<Instant>,
}

impl Medicion {
    fn registrar(
        &mut self,
        bytes: usize,
        codificacion: Duration,
        conversion: Duration,
        d: Desglose,
    ) {
        self.desde.get_or_insert_with(Instant::now);
        self.frames += 1;
        self.bytes += bytes;
        self.codificacion_total += codificacion;
        self.conversion_total += conversion;
        self.encoder_total += d.codificacion;
    }

    fn informar_si_corresponde(&mut self) {
        let Some(desde) = self.desde else { return };
        let transcurrido = desde.elapsed();
        if transcurrido < Duration::from_secs(10) || self.frames == 0 {
            return;
        }
        let s = transcurrido.as_secs_f64();
        let media = |d: Duration| d.as_secs_f64() * 1000.0 / self.frames as f64;
        tracing::info!(
            "video: {:.1} fps, {:.2} Mbps, codificación media {:.2} ms (conversión {:.2}, encoder {:.2})",
            self.frames as f64 / s,
            self.bytes as f64 * 8.0 / s / 1e6,
            media(self.codificacion_total),
            media(self.conversion_total),
            media(self.encoder_total)
        );
        *self = Medicion::default();
    }
}

#[cfg(test)]
mod pruebas_motivo {
    use super::*;

    #[test]
    fn vnc_apagado_nombra_el_origen() {
        let fuente = ConfigFuente::Rfb {
            host: "10.0.0.5".into(),
            puerto: 5900,
            archivo_contrasena: None,
        };
        let rechazo = ErrorFuente::Conexion(std::io::ErrorKind::ConnectionRefused.into());
        let motivo = motivo_para_visor(&rechazo, &fuente);
        assert!(motivo.contains("10.0.0.5:5900"), "{motivo}");
        let otro = motivo_para_visor(&ErrorFuente::Sistema("/ruta/secreta".into()), &fuente);
        assert!(!otro.contains("/ruta/secreta"));
    }
}
