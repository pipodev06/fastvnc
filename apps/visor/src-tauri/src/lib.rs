//! Backend del visor: comandos IPC tipados. La UI no hace red ni cifrado.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod descargas;
mod equipos;
mod huellas;
mod red;
mod sesion;
mod teclas_sistema;

use equipos::{AlmacenEquipos, EquipoVista, credenciales};
use fastvnc_cliente::{ErrorConexion, OpcionesConexion, conectar as conectar_servidor};
use fastvnc_protocolo::{
    AjusteCalidad, Mensaje, Mouse, NivelCalidad, PausarVideo, Tecla, capacidades,
};
use huellas::AlmacenHuellas;
use serde::Serialize;
use sesion::{Comando, EventoSesion, SesionActiva};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::Manager;
use tauri::ipc::{Channel, Response};
use tokio::sync::Mutex;

/// Datos para reconectar sin volver a pedir la contraseña (solo en memoria).
/// Nombre que ve el servidor en su registro de accesos y en el aviso del equipo controlado.
fn nombre_visor() -> String {
    match std::env::var("COMPUTERNAME") {
        Ok(equipo) if !equipo.trim().is_empty() => format!("FastVNC Visor · {}", equipo.trim()),
        _ => "FastVNC Visor".into(),
    }
}

#[derive(Clone)]
struct Destino {
    host: String,
    puerto: u16,
    /// Vacía en un VNC sin contraseña.
    contrasena: String,
    /// Modo compatibilidad: VNC directo a través del puente local.
    vnc: bool,
}

/// Sesiones abiertas a la vez como máximo.
const MAXIMO_SESIONES: usize = 6;

/// Una sesión abierta con lo que hace falta para reconectarla.
struct Entrada {
    sesion: SesionActiva,
    /// Para reconectar tras una caída de red sin volver a pedir la contraseña.
    destino: Destino,
    /// Puente local del modo compatibilidad; vive mientras dura la sesión.
    _puente: Option<fastvnc_servidor::puente::PuenteLocal>,
}

#[derive(Default)]
struct EstadoVisor {
    /// Sesiones abiertas por identificador (el primero es 1).
    sesiones: Mutex<std::collections::HashMap<u32, Entrada>>,
    siguiente: std::sync::atomic::AtomicU32,
    /// Búsqueda mDNS de servidores; corre mientras se muestra la pantalla de inicio.
    busqueda: std::sync::Mutex<Option<fastvnc_descubrimiento::Busqueda>>,
}

/// Un servidor anunciado en la LAN.
#[derive(Serialize)]
struct EquipoEnRed {
    nombre: String,
    host: String,
    puerto: u16,
    fuente: String,
    huella_corta: String,
}

#[derive(Serialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
enum ErrorVisor {
    HuellaDesconocida {
        huella: String,
    },
    HuellaCambiada {
        esperada: String,
        recibida: String,
    },
    /// La contraseña fue rechazada (se usa para pedirla de nuevo).
    ContrasenaRechazada {
        mensaje: String,
    },
    /// El puerto es un servidor VNC, no FastVNC: se puede ofrecer el modo compatibilidad.
    EsVnc {
        mensaje: String,
    },
    Error {
        mensaje: String,
    },
}

impl ErrorVisor {
    fn mensaje(m: impl Into<String>) -> Self {
        ErrorVisor::Error { mensaje: m.into() }
    }
}

#[derive(Serialize)]
struct InfoSesion {
    /// Identificador de la sesión para los demás comandos.
    id: u32,
    nombre_servidor: String,
    nombre_pantalla: String,
    ancho: u16,
    alto: u16,
    fps_objetivo: u16,
    huella: String,
    /// Bits de `fastvnc_protocolo::capacidades`.
    capacidades: u32,
    /// `false` en modo compatibilidad: la conexión con el VNC viaja sin cifrar.
    cifrado: bool,
}

fn carpeta(app: &tauri::AppHandle) -> Result<PathBuf, ErrorVisor> {
    app.path()
        .app_config_dir()
        .map_err(|e| ErrorVisor::mensaje(format!("Sin carpeta de configuración: {e}")))
}

/// Conecta, registra el equipo y arranca la sesión. Usado por `conectar` y `reconectar`.
async fn abrir_sesion(
    app: &tauri::AppHandle,
    estado: &EstadoVisor,
    destino: Destino,
    reabrir: Option<u32>,
    canal_video: Channel<Response>,
    canal_eventos: Channel<EventoSesion>,
) -> Result<InfoSesion, ErrorVisor> {
    let id = match reabrir {
        // Reconexión: la sesión vieja se cierra y la nueva conserva su identificador.
        Some(id) => {
            let anterior = estado.sesiones.lock().await.remove(&id);
            if let Some(anterior) = anterior {
                anterior.sesion.cerrar().await;
            }
            id
        }
        None => {
            if estado.sesiones.lock().await.len() >= MAXIMO_SESIONES {
                return Err(ErrorVisor::mensaje(format!(
                    "Máximo {MAXIMO_SESIONES} sesiones abiertas. Cierra una para abrir otra."
                )));
            }
            estado.siguiente.fetch_add(1, Ordering::Relaxed) + 1
        }
    };
    let mut puente_local = None;

    let dir = carpeta(app)?;
    let opciones = if destino.vnc {
        // Modo compatibilidad: el puente lee el VNC y lo sirve en 127.0.0.1 con una
        // identidad de un solo uso, que se confía sin preguntar.
        let contrasena_vnc = Some(destino.contrasena.clone()).filter(|c| !c.is_empty());
        let puente =
            fastvnc_servidor::puente::iniciar(&destino.host, destino.puerto, contrasena_vnc)
                .await
                .map_err(|e| {
                    use fastvnc_servidor::puente::ErrorPuente;
                    match e {
                        ErrorPuente::Contrasena | ErrorPuente::FaltaContrasena => {
                            ErrorVisor::ContrasenaRechazada {
                                mensaje: e.to_string(),
                            }
                        }
                        otro => ErrorVisor::mensaje(otro.to_string()),
                    }
                })?;
        let opciones = OpcionesConexion {
            host: "127.0.0.1".into(),
            puerto: puente.puerto,
            contrasena: puente.contrasena.clone(),
            huella_esperada: Some(puente.huella.clone()),
            nombre_visor: nombre_visor(),
        };
        puente_local = Some(puente);
        opciones
    } else {
        OpcionesConexion {
            host: destino.host.clone(),
            puerto: destino.puerto,
            contrasena: destino.contrasena.clone(),
            huella_esperada: AlmacenHuellas::nuevo(&dir).obtener(&destino.host, destino.puerto),
            nombre_visor: nombre_visor(),
        }
    };
    let conexion = conectar_servidor(opciones).await.map_err(|e| match e {
        ErrorConexion::HuellaDesconocida(huella) => ErrorVisor::HuellaDesconocida { huella },
        ErrorConexion::HuellaCambiada { esperada, recibida } => {
            ErrorVisor::HuellaCambiada { esperada, recibida }
        }
        ErrorConexion::Rechazada(m) => ErrorVisor::ContrasenaRechazada { mensaje: m },
        ErrorConexion::EsVnc => ErrorVisor::EsVnc {
            mensaje: ErrorConexion::EsVnc.to_string(),
        },
        otro => ErrorVisor::mensaje(otro.to_string()),
    });
    let conexion = conexion?;

    let info = InfoSesion {
        id,
        nombre_servidor: conexion.nombre_servidor.clone(),
        nombre_pantalla: conexion.inicio.nombre_pantalla.clone(),
        ancho: conexion.inicio.resolucion.ancho,
        alto: conexion.inicio.resolucion.alto,
        fps_objetivo: conexion.inicio.fps_objetivo,
        huella: if destino.vnc {
            String::new()
        } else {
            conexion.huella.clone()
        },
        capacidades: conexion.capacidades,
        cifrado: !destino.vnc,
    };
    let sistema = if conexion.capacidades & capacidades::FUENTE_WINDOWS != 0 {
        Some("windows")
    } else if conexion.capacidades & (capacidades::FUENTE_VNC | capacidades::FUENTE_X11) != 0 {
        Some("linux")
    } else {
        None
    };
    // Un fallo al guardar la lista no debe impedir la sesión.
    let _ = AlmacenEquipos::nuevo(&dir).registrar_uso(
        &destino.host,
        destino.puerto,
        &conexion.inicio.nombre_pantalla,
        sistema,
        destino.vnc,
    );
    // Wake-on-LAN: la MAC de un escritorio Windows o Linux de la misma red, desde la caché
    // ARP. No en una VM (encender el host no la enciende) ni en el modo compatibilidad,
    // donde no se sabe si el VNC es de una VM.
    if !destino.vnc
        && conexion.capacidades & (capacidades::FUENTE_WINDOWS | capacidades::FUENTE_X11) != 0
    {
        let (host, puerto, dir) = (destino.host.clone(), destino.puerto, dir.clone());
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(mac) = red::ipv4_de(&host, puerto).and_then(red::mac_de) {
                let _ = AlmacenEquipos::nuevo(&dir).fijar_mac(&host, puerto, &mac.to_string());
            }
        });
    }
    // La sesión recién abierta queda a la vista antes de empezar a compartir el portapapeles.
    sesion::fijar_a_la_vista(id);
    let activa = sesion::iniciar(
        app.clone(),
        id,
        conexion.lector,
        conexion.escritor,
        canal_video,
        canal_eventos,
        conexion.capacidades,
    );
    // La sesión recién abierta queda a la vista: recibe las teclas del sistema.
    teclas_sistema::fijar_destino(Some(activa.comandos.clone()));
    estado.sesiones.lock().await.insert(
        id,
        Entrada {
            sesion: activa,
            destino,
            _puente: puente_local,
        },
    );
    Ok(info)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn conectar(
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoVisor>,
    host: String,
    puerto: u16,
    contrasena: Option<String>,
    recordar: bool,
    vnc: bool,
    canal_video: Channel<Response>,
    canal_eventos: Channel<EventoSesion>,
) -> Result<InfoSesion, ErrorVisor> {
    let host = host.trim().to_string();
    if host.is_empty() {
        return Err(ErrorVisor::mensaje("Escribe la IP o el nombre del equipo."));
    }
    let escrita = contrasena.filter(|c| !c.is_empty());
    let guardada = if escrita.is_none() {
        credenciales::leer(&host, puerto)
    } else {
        None
    };
    let usa_guardada = guardada.is_some();
    let contrasena = match escrita.or(guardada) {
        Some(c) => c,
        // Un VNC puede no tener contraseña; si la pide, el puente lo informa.
        None if vnc => String::new(),
        // Sin contraseña: si el puerto es un VNC, se ofrece el modo compatibilidad.
        None if fastvnc_cliente::es_vnc(&format!("{host}:{puerto}")).await => {
            return Err(ErrorVisor::EsVnc {
                mensaje: ErrorConexion::EsVnc.to_string(),
            });
        }
        None => {
            // Antes de pedir la contraseña se comprueba que algo escuche en ese puerto.
            let direccion = format!("{host}:{puerto}");
            let prueba = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                tokio::net::TcpStream::connect(&direccion),
            )
            .await;
            return Err(ErrorVisor::mensaje(match prueba {
                Ok(Ok(_)) => "Falta la contraseña.".to_string(),
                Ok(Err(e)) => format!("No se pudo conectar a {direccion}. {e}"),
                Err(_) => {
                    format!("{direccion} no responde. Revisa que esté encendido y en la misma red.")
                }
            }));
        }
    };
    let destino = Destino {
        host: host.clone(),
        puerto,
        contrasena: contrasena.clone(),
        vnc,
    };
    match abrir_sesion(&app, &estado, destino, None, canal_video, canal_eventos).await {
        Ok(info) => {
            if recordar && !contrasena.is_empty() {
                // Si no se puede guardar, la sesión sigue: solo no se recordará.
                let _ = credenciales::guardar(&host, puerto, &contrasena);
            } else if !usa_guardada {
                credenciales::borrar(&host, puerto);
            }
            Ok(info)
        }
        Err(ErrorVisor::ContrasenaRechazada { mensaje }) if usa_guardada => {
            credenciales::borrar(&host, puerto);
            Err(ErrorVisor::ContrasenaRechazada {
                mensaje: format!("{mensaje} La contraseña guardada se borró; escríbela de nuevo."),
            })
        }
        Err(e) => Err(e),
    }
}

/// Reconecta una sesión con los datos en memoria (tras una caída de red).
#[tauri::command]
async fn reconectar(
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    canal_video: Channel<Response>,
    canal_eventos: Channel<EventoSesion>,
) -> Result<InfoSesion, ErrorVisor> {
    let destino = estado
        .sesiones
        .lock()
        .await
        .get(&sesion)
        .map(|e| e.destino.clone());
    let Some(destino) = destino else {
        return Err(ErrorVisor::mensaje("No hay una conexión anterior."));
    };
    abrir_sesion(
        &app,
        &estado,
        destino,
        Some(sesion),
        canal_video,
        canal_eventos,
    )
    .await
}

#[tauri::command]
fn confirmar_huella(
    app: tauri::AppHandle,
    host: String,
    puerto: u16,
    huella: String,
) -> Result<(), ErrorVisor> {
    AlmacenHuellas::nuevo(&carpeta(&app)?)
        .guardar(host.trim(), puerto, &huella)
        .map_err(ErrorVisor::mensaje)
}

#[tauri::command]
fn listar_equipos(app: tauri::AppHandle) -> Result<Vec<EquipoVista>, ErrorVisor> {
    Ok(AlmacenEquipos::nuevo(&carpeta(&app)?).listar())
}

#[tauri::command]
fn renombrar_equipo(
    app: tauri::AppHandle,
    host: String,
    puerto: u16,
    alias: String,
) -> Result<(), ErrorVisor> {
    AlmacenEquipos::nuevo(&carpeta(&app)?)
        .renombrar(&host, puerto, &alias)
        .map_err(ErrorVisor::mensaje)
}

/// MAC para Wake-on-LAN escrita a mano; vacía la quita.
#[tauri::command]
fn fijar_mac(
    app: tauri::AppHandle,
    host: String,
    puerto: u16,
    mac: String,
) -> Result<(), ErrorVisor> {
    AlmacenEquipos::nuevo(&carpeta(&app)?)
        .fijar_mac(&host, puerto, &mac)
        .map_err(ErrorVisor::mensaje)
}

/// Envía el paquete mágico de Wake-on-LAN al equipo guardado.
#[tauri::command]
async fn encender_equipo(
    app: tauri::AppHandle,
    host: String,
    puerto: u16,
) -> Result<(), ErrorVisor> {
    let mac = AlmacenEquipos::nuevo(&carpeta(&app)?)
        .mac(&host, puerto)
        .and_then(|m| fastvnc_cliente::wol::Mac::leer(&m))
        .ok_or_else(|| {
            ErrorVisor::mensaje("Falta la MAC. Agrégala con «Editar» para poder encenderlo.")
        })?;
    tauri::async_runtime::spawn_blocking(move || {
        // Si el nombre no resuelve (equipo apagado), va solo a la difusión.
        let ip = red::ipv4_de(&host, puerto);
        fastvnc_cliente::wol::despertar(mac, ip)
    })
    .await
    .map_err(|e| ErrorVisor::mensaje(e.to_string()))?
    .map(|_| ())
    .map_err(|e| ErrorVisor::mensaje(format!("No se pudo enviar el encendido: {e}")))
}

/// Servidores anunciados en la LAN. La primera llamada inicia la búsqueda; los resultados
/// llegan en uno o dos segundos.
#[tauri::command]
fn equipos_en_red(estado: tauri::State<'_, EstadoVisor>) -> Result<Vec<EquipoEnRed>, ErrorVisor> {
    let mut busqueda = estado.busqueda.lock().unwrap_or_else(|e| e.into_inner());
    if busqueda.is_none() {
        *busqueda = Some(fastvnc_descubrimiento::Busqueda::iniciar().map_err(ErrorVisor::mensaje)?);
    }
    let equipos = busqueda.as_ref().map(|b| b.equipos()).unwrap_or_default();
    Ok(equipos
        .into_iter()
        .map(|e| EquipoEnRed {
            nombre: e.nombre,
            host: e.ip.to_string(),
            puerto: e.puerto,
            fuente: e.fuente,
            huella_corta: e.huella_corta,
        })
        .collect())
}

/// Servidor VNC sin FastVNC encontrado al barrer la red.
#[derive(Serialize)]
struct VncEnRed {
    host: String,
    puerto: u16,
    /// "sin_contrasena", "con_contrasena" o "no_soportada".
    seguridad: &'static str,
    /// Métodos de seguridad ofrecidos (números RFB).
    metodos: Vec<u8>,
    /// Motivo de rechazo que envió el servidor, si lo hubo.
    motivo: Option<String>,
}

/// Barre las redes locales (puertos 5900–5920) en busca de servidores VNC.
#[tauri::command]
async fn buscar_vnc(
    redes: Option<String>,
    puertos: Option<String>,
) -> Result<Vec<VncEnRed>, ErrorVisor> {
    use fastvnc_cliente::escaneo::{self, SeguridadVnc};
    // Texto vacío: automático (la /24 de cada red local y los puertos 5900–5920).
    let vacio = |t: &Option<String>| t.as_deref().is_none_or(|t| t.trim().is_empty());
    let direcciones = if vacio(&redes) {
        escaneo::direcciones_locales()
    } else {
        escaneo::parsear_redes(redes.as_deref().unwrap_or_default()).map_err(ErrorVisor::mensaje)?
    };
    if direcciones.is_empty() {
        return Err(ErrorVisor::mensaje(
            "No hay red local para buscar. Conéctate a una red o indica una en Ajustes.",
        ));
    }
    let rango = if vacio(&puertos) {
        escaneo::PUERTOS_VNC
    } else {
        escaneo::parsear_puertos(puertos.as_deref().unwrap_or_default())
            .map_err(ErrorVisor::mensaje)?
    };
    let encontrados = escaneo::buscar_vnc(&direcciones, rango).await;
    Ok(encontrados
        .into_iter()
        .map(|v| VncEnRed {
            host: v.ip.to_string(),
            puerto: v.puerto,
            seguridad: match v.seguridad {
                SeguridadVnc::SinContrasena => "sin_contrasena",
                SeguridadVnc::ConContrasena => "con_contrasena",
                SeguridadVnc::NoSoportada => "no_soportada",
            },
            metodos: v.metodos,
            motivo: v.motivo,
        })
        .collect())
}

/// Detiene la búsqueda en la LAN (al salir de la pantalla de inicio).
#[tauri::command]
fn detener_busqueda(estado: tauri::State<'_, EstadoVisor>) {
    let anterior = estado
        .busqueda
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    drop(anterior);
}

/// Comprueba si el servidor acepta conexiones TCP (sin TLS ni contraseña).
/// Devuelve los milisegundos que tardó, o `None` si no respondió.
#[tauri::command]
async fn sondear(host: String, puerto: u16) -> Option<f64> {
    let inicio = std::time::Instant::now();
    let conexion = tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        tokio::net::TcpStream::connect((host.trim(), puerto)),
    )
    .await;
    match conexion {
        Ok(Ok(_)) => Some(inicio.elapsed().as_secs_f64() * 1000.0),
        _ => None,
    }
}

/// Pide al servidor otro nivel de calidad para la sesión en curso.
#[tauri::command]
async fn ajustar_calidad(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    nivel: NivelCalidad,
) -> Result<(), ErrorVisor> {
    enviar(
        &estado,
        sesion,
        Mensaje::AjusteCalidad(AjusteCalidad { nivel }),
    )
    .await
}

/// Envía archivos al equipo remoto (soltados sobre la ventana).
#[tauri::command]
async fn enviar_archivos(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    rutas: Vec<String>,
) -> Result<(), ErrorVisor> {
    let guardia = estado.sesiones.lock().await;
    buscar(&guardia, sesion)?
        .enviar_archivos(rutas.into_iter().map(std::path::PathBuf::from).collect())
        .map_err(ErrorVisor::mensaje)
}

/// Abre el selector de archivos de Windows y envía los elegidos. `false` si no eligió nada.
#[tauri::command]
async fn elegir_archivos(
    app: tauri::AppHandle,
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
) -> Result<bool, ErrorVisor> {
    use tauri_plugin_dialog::DialogExt;
    let dialogo = app
        .dialog()
        .file()
        .set_title("Enviar archivos al equipo remoto");
    let elegidos = tauri::async_runtime::spawn_blocking(move || dialogo.blocking_pick_files())
        .await
        .map_err(|e| ErrorVisor::mensaje(e.to_string()))?;
    let rutas: Vec<std::path::PathBuf> = elegidos
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| r.into_path().ok())
        .collect();
    if rutas.is_empty() {
        return Ok(false);
    }
    let guardia = estado.sesiones.lock().await;
    buscar(&guardia, sesion)?
        .enviar_archivos(rutas)
        .map_err(ErrorVisor::mensaje)?;
    Ok(true)
}

#[tauri::command]
async fn cancelar_archivo(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    id: u32,
) -> Result<(), ErrorVisor> {
    let guardia = estado.sesiones.lock().await;
    if let Ok(s) = buscar(&guardia, sesion) {
        match &s.descargas {
            Some(d) if descargas::es_descarga(id) => d.cancelar(id),
            _ => s.cancelar_archivo(id),
        }
    }
    Ok(())
}

/// La sesión con ese identificador, o el error para la UI.
fn buscar(
    sesiones: &std::collections::HashMap<u32, Entrada>,
    id: u32,
) -> Result<&SesionActiva, ErrorVisor> {
    sesiones
        .get(&id)
        .map(|e| &e.sesion)
        .ok_or_else(|| ErrorVisor::mensaje("No hay sesión activa."))
}

/// Las descargas de una sesión, o el error para la UI.
async fn descargas_activas(
    estado: &EstadoVisor,
    sesion: u32,
) -> Result<descargas::Descargas, ErrorVisor> {
    let guardia = estado.sesiones.lock().await;
    buscar(&guardia, sesion)?
        .descargas
        .clone()
        .ok_or_else(|| ErrorVisor::mensaje("Este equipo no deja traer archivos."))
}

/// Contenido de una carpeta del equipo remoto (ruta vacía: carpetas de inicio).
#[tauri::command]
async fn listar_carpeta(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    ruta: String,
) -> Result<fastvnc_protocolo::ContenidoCarpeta, ErrorVisor> {
    // Sin el candado de la sesión mientras espera la respuesta.
    let d = descargas_activas(&estado, sesion).await?;
    d.listar(ruta).await.map_err(ErrorVisor::mensaje)
}

/// Trae archivos del equipo remoto a Descargas\FastVNC (en cola, de uno en uno).
#[tauri::command]
async fn traer_archivos(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    rutas: Vec<String>,
) -> Result<(), ErrorVisor> {
    descargas_activas(&estado, sesion)
        .await?
        .traer(rutas)
        .map_err(ErrorVisor::mensaje)
}

/// Abre Descargas\FastVNC en el Explorador de Windows.
#[tauri::command]
fn abrir_descargas() -> Result<(), ErrorVisor> {
    let carpeta = fastvnc_cliente::archivos::carpeta_destino()
        .ok_or_else(|| ErrorVisor::mensaje("No se encontró la carpeta de descargas."))?;
    std::fs::create_dir_all(&carpeta).map_err(|e| ErrorVisor::mensaje(e.to_string()))?;
    #[cfg(windows)]
    let programa = "explorer";
    #[cfg(not(windows))]
    let programa = "xdg-open";
    std::process::Command::new(programa)
        .arg(&carpeta)
        .spawn()
        .map(|_| ())
        .map_err(|e| ErrorVisor::mensaje(format!("No se pudo abrir la carpeta: {e}")))
}

/// Pide ver otro monitor del equipo remoto (0 = el principal).
#[tauri::command]
async fn elegir_monitor(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    indice: u8,
) -> Result<(), ErrorVisor> {
    enviar(
        &estado,
        sesion,
        Mensaje::ElegirMonitor(fastvnc_protocolo::ElegirMonitor { indice }),
    )
    .await
}

#[tauri::command]
fn olvidar_equipo(app: tauri::AppHandle, host: String, puerto: u16) -> Result<(), ErrorVisor> {
    let dir = carpeta(&app)?;
    AlmacenEquipos::nuevo(&dir)
        .olvidar(&host, puerto)
        .map_err(ErrorVisor::mensaje)?;
    // Eliminar un equipo también olvida su huella: al volver a agregarlo se confirma como nuevo.
    AlmacenHuellas::nuevo(&dir)
        .borrar(host.trim(), puerto)
        .map_err(ErrorVisor::mensaje)
}

async fn enviar(estado: &EstadoVisor, sesion: u32, mensaje: Mensaje) -> Result<(), ErrorVisor> {
    let guardia = estado.sesiones.lock().await;
    let s = buscar(&guardia, sesion)?;
    // try_send: la entrada nunca debe bloquear la UI; si la cola está llena se descarta.
    let _ = s.comandos.try_send(Comando::Mensaje(mensaje));
    Ok(())
}

#[tauri::command]
async fn enviar_tecla(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    scancode: u16,
    presionada: bool,
) -> Result<(), ErrorVisor> {
    enviar(
        &estado,
        sesion,
        Mensaje::Tecla(Tecla {
            scancode,
            presionada,
        }),
    )
    .await
}

/// Combinación de teclas del menú (Ctrl+Alt+Supr, Ctrl+Alt+F2…): se presionan en orden
/// y se sueltan al revés. Windows no deja capturar algunas desde el teclado.
#[tauri::command]
async fn enviar_combinacion(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    scancodes: Vec<u16>,
) -> Result<(), ErrorVisor> {
    if scancodes.is_empty() || scancodes.len() > 6 {
        return Err(ErrorVisor::mensaje("Combinación inválida."));
    }
    for (sc, p) in scancodes
        .iter()
        .map(|&s| (s, true))
        .chain(scancodes.iter().rev().map(|&s| (s, false)))
    {
        enviar(
            &estado,
            sesion,
            Mensaje::Tecla(Tecla {
                scancode: sc,
                presionada: p,
            }),
        )
        .await?;
    }
    Ok(())
}

#[tauri::command]
async fn enviar_mouse(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    x: u16,
    y: u16,
    botones: u8,
    rueda_vertical: i8,
    rueda_horizontal: i8,
) -> Result<(), ErrorVisor> {
    enviar(
        &estado,
        sesion,
        Mensaje::Mouse(Mouse {
            x,
            y,
            botones,
            rueda_vertical,
            rueda_horizontal,
        }),
    )
    .await
}

#[tauri::command]
async fn pedir_keyframe(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
) -> Result<(), ErrorVisor> {
    enviar(&estado, sesion, Mensaje::PedirKeyframe).await
}

/// Pausa o reanuda el vídeo de una sesión (pestaña oculta o a la vista). Un servidor sin la
/// capacidad no lo entiende: no se le envía nada.
#[tauri::command]
async fn pausar_video(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: u32,
    pausado: bool,
    capacidades: u32,
) -> Result<(), ErrorVisor> {
    if capacidades & fastvnc_protocolo::capacidades::PAUSA_VIDEO == 0 {
        return Ok(());
    }
    enviar(
        &estado,
        sesion,
        Mensaje::PausarVideo(PausarVideo { pausado }),
    )
    .await
}

/// Preferencia "Compartir portapapeles" (Ajustes).
#[tauri::command]
fn compartir_portapapeles(activo: bool) {
    sesion::compartir_portapapeles(activo);
}

/// Activa la captura de la tecla Windows, Alt+Tab, etc. (en pantalla completa).
#[tauri::command]
fn capturar_teclas_sistema(activa: bool) {
    teclas_sistema::activar(activa);
}

/// Pone una sesión a la vista (o ninguna con `None`): solo ella recibe las teclas del sistema.
#[tauri::command]
async fn activar_sesion(
    estado: tauri::State<'_, EstadoVisor>,
    sesion: Option<u32>,
) -> Result<(), ErrorVisor> {
    let guardia = estado.sesiones.lock().await;
    match sesion.and_then(|id| guardia.get(&id).map(|e| (id, e.sesion.comandos.clone()))) {
        Some((id, comandos)) => {
            sesion::fijar_a_la_vista(id);
            teclas_sistema::fijar_destino(Some(comandos));
        }
        None => {
            sesion::fijar_a_la_vista(0);
            teclas_sistema::fijar_destino(None);
        }
    }
    Ok(())
}

#[tauri::command]
async fn desconectar(estado: tauri::State<'_, EstadoVisor>, sesion: u32) -> Result<(), ErrorVisor> {
    if sesion::a_la_vista() == sesion {
        sesion::fijar_a_la_vista(0);
        teclas_sistema::activar(false);
        teclas_sistema::fijar_destino(None);
    }
    let entrada = estado.sesiones.lock().await.remove(&sesion);
    if let Some(e) = entrada {
        e.sesion.cerrar().await;
        // Da tiempo a enviar Adios antes de abortar las tareas al soltar la sesión.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Ok(())
}

pub fn ejecutar() {
    let resultado = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(EstadoVisor::default())
        .on_window_event(|ventana, evento| {
            // Al cerrar la ventana, cada sesión se despide del servidor antes de salir.
            if let tauri::WindowEvent::CloseRequested { api, .. } = evento {
                api.prevent_close();
                let app = ventana.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let estado = app.state::<EstadoVisor>();
                    // Tope de 1 s: una sesión atascada no debe impedir cerrar el visor.
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), async {
                        let entradas: Vec<Entrada> = estado
                            .sesiones
                            .lock()
                            .await
                            .drain()
                            .map(|(_, e)| e)
                            .collect();
                        for e in &entradas {
                            e.sesion.cerrar().await;
                        }
                        // Da tiempo a enviar Adios antes de abortar las tareas al soltar.
                        if !entradas.is_empty() {
                            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        }
                    })
                    .await;
                    app.exit(0);
                });
            }
        })
        .setup(|app| {
            #[cfg(windows)]
            if let Some(v) = app.get_webview_window("main")
                && let Ok(hwnd) = v.hwnd()
            {
                teclas_sistema::instalar(hwnd.0 as isize);
            }
            #[cfg(not(windows))]
            let _ = app;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            conectar,
            reconectar,
            confirmar_huella,
            listar_equipos,
            olvidar_equipo,
            renombrar_equipo,
            sondear,
            equipos_en_red,
            detener_busqueda,
            buscar_vnc,
            fijar_mac,
            encender_equipo,
            ajustar_calidad,
            elegir_monitor,
            enviar_archivos,
            elegir_archivos,
            cancelar_archivo,
            listar_carpeta,
            traer_archivos,
            abrir_descargas,
            enviar_tecla,
            enviar_combinacion,
            enviar_mouse,
            pedir_keyframe,
            pausar_video,
            capturar_teclas_sistema,
            compartir_portapapeles,
            activar_sesion,
            desconectar
        ])
        .run(tauri::generate_context!());
    if let Err(e) = resultado {
        eprintln!("Error al ejecutar FastVNC Visor: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_sesion_desconocida_da_error() {
        let vacio = std::collections::HashMap::new();
        assert!(buscar(&vacio, 1).is_err());
    }
}
