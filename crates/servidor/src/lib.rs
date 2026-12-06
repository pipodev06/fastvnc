//! `fastvnc-servidor`: envía una pantalla de origen (VNC de QEMU o el escritorio de Windows) al visor FastVNC.
//!
//! Biblioteca compartida por los dos binarios: `fastvnc-servidor` (línea de comandos) y
//! `fastvnc-servidor-fondo` (Windows: sin ventana de consola, logs a archivo).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod accesos;
mod adaptacion;
mod archivos;
mod aviso;
mod config;
mod conversion;
mod encoder;
#[cfg(windows)]
mod encoder_mf;
mod explorador;
mod framebuffer;
mod fuentes;
pub mod puente;
mod seguridad;
mod servidor;
mod sesion;

use config::Configuracion;
use seguridad::contrasena::{self, HashContrasena};
use seguridad::filtro::LimitadorIntentos;
use seguridad::tls::IdentidadTls;
use std::io::{BufRead, IsTerminal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

const AYUDA: &str = "\
fastvnc-servidor — escritorio remoto FastVNC

Uso: fastvnc-servidor <comando> [--config RUTA]

Comandos:
  iniciar             Arranca el servidor (primer plano; logs a la salida estándar)
  fondo               Arranca el servidor con los logs en servidor.log, junto a la
                      configuración (para el arranque automático al iniciar sesión)
  contrasena          Define la contraseña de FastVNC (mínimo 8 caracteres)
  contrasena-fuente   Guarda la contraseña del VNC de origen (por ejemplo, el de QEMU)
  huella              Muestra la huella TLS que debe coincidir en el visor
  estado              Muestra la configuración activa (sin secretos) y el último acceso
  accesos [N]         Muestra los últimos N accesos (por defecto 30; hora UTC)

Opciones:
  --config RUTA       Archivo de configuración (por defecto /etc/fastvnc/servidor.toml;
                      en Windows %LOCALAPPDATA%\\FastVNC\\servidor.toml)
  --stdin             Con `contrasena`/`contrasena-fuente`: lee la contraseña de la entrada estándar
";

/// Punto de entrada de la línea de comandos.
pub fn principal() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut comando = None;
    let mut ruta = config::ruta_predeterminada();
    let mut desde_stdin = false;
    let mut cantidad: Option<usize> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                let Some(r) = args.get(i) else {
                    return error("falta la ruta después de --config");
                };
                ruta = PathBuf::from(r);
            }
            "--stdin" => desde_stdin = true,
            "-h" | "--help" | "ayuda" => {
                print!("{AYUDA}");
                return ExitCode::SUCCESS;
            }
            otro if comando.is_none() => comando = Some(otro.to_string()),
            n if comando.as_deref() == Some("accesos") && cantidad.is_none() => {
                match n.parse::<usize>() {
                    Ok(v) if v > 0 => cantidad = Some(v),
                    _ => return error(&format!("cantidad no válida: {n}")),
                }
            }
            otro => return error(&format!("argumento desconocido: {otro}")),
        }
        i += 1;
    }
    let Some(comando) = comando else {
        print!("{AYUDA}");
        return ExitCode::FAILURE;
    };
    // `fondo` abre su log antes de leer la configuración: así sus errores quedan escritos.
    if comando == "fondo" {
        return fondo_con(ruta);
    }

    let config = match Configuracion::cargar(&ruta) {
        Ok(c) => c,
        Err(e) => return error(&e.to_string()),
    };

    let resultado = match comando.as_str() {
        "iniciar" => iniciar(config),
        "contrasena" => {
            leer_contrasena("Nueva contraseña de FastVNC", desde_stdin, true).and_then(|c| {
                contrasena::guardar(&config.ruta_hash_contrasena(), &c)
                    .map_err(|e| e.to_string())?;
                println!(
                    "Contraseña guardada en {}",
                    config.ruta_hash_contrasena().display()
                );
                Ok(())
            })
        }
        "contrasena-fuente" if matches!(config.fuente, config::ConfigFuente::Pantalla { .. }) => {
            Err("la fuente `pantalla` no usa contraseña".into())
        }
        "contrasena-fuente" => leer_contrasena("Contraseña del VNC de origen", desde_stdin, false)
            .and_then(|c| {
                let ruta = config.ruta_contrasena_fuente();
                archivos::escribir_privado(&ruta, c.as_bytes()).map_err(|e| e.to_string())?;
                println!(
                    "Contraseña de la fuente guardada en {} (permisos 600)",
                    ruta.display()
                );
                Ok(())
            }),
        "huella" => IdentidadTls::cargar_o_generar(&config)
            .map(|id| println!("{}", id.huella))
            .map_err(|e| e.to_string()),
        "estado" => {
            mostrar_estado(&config);
            Ok(())
        }
        "accesos" => mostrar_accesos(&config, cantidad.unwrap_or(accesos::LINEAS_PREDETERMINADAS)),
        otro => Err(format!("comando desconocido: {otro}\n\n{AYUDA}")),
    };
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => error(&e),
    }
}

fn error(mensaje: &str) -> ExitCode {
    eprintln!("Error: {mensaje}");
    ExitCode::FAILURE
}

fn leer_contrasena(etiqueta: &str, desde_stdin: bool, confirmar: bool) -> Result<String, String> {
    if desde_stdin || !std::io::stdin().is_terminal() {
        let mut linea = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut linea)
            .map_err(|e| e.to_string())?;
        return Ok(linea.trim_end_matches(['\r', '\n']).to_string());
    }
    let primera = rpassword::prompt_password(format!("{etiqueta}: ")).map_err(|e| e.to_string())?;
    if confirmar {
        let segunda = rpassword::prompt_password("Repítela: ").map_err(|e| e.to_string())?;
        if primera != segunda {
            return Err("las contraseñas no coinciden".into());
        }
    }
    Ok(primera)
}

fn mostrar_estado(config: &Configuracion) {
    println!(
        "Nombre visible:     {}",
        nombre_visible(config.nombre.as_deref(), &nombre_equipo())
    );
    println!("Escucha:            {}", config.escucha);
    println!(
        "IPs permitidas:     {}",
        if config.ips_permitidas.is_empty() {
            "cualquier IP privada".to_string()
        } else {
            config
                .ips_permitidas
                .iter()
                .map(|ip| ip.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    match &config.fuente {
        config::ConfigFuente::Rfb { host, puerto, .. } => {
            println!("Fuente:             VNC en {host}:{puerto}")
        }
        config::ConfigFuente::Pantalla { monitor } => {
            println!("Fuente:             pantalla de este equipo, monitor {monitor}")
        }
    }
    println!(
        "Contraseña FastVNC: {}",
        if config.ruta_hash_contrasena().exists() {
            "configurada"
        } else {
            "NO configurada"
        }
    );
    println!(
        "Contraseña fuente:  {}",
        if config.ruta_contrasena_fuente().exists() {
            "configurada"
        } else {
            "no configurada"
        }
    );
    println!(
        "Anuncio en la LAN:  {}",
        if config.anunciar { "sí (mDNS)" } else { "no" }
    );
    println!(
        "Aviso en el equipo: {}",
        if aviso::disponible(config) {
            if cfg!(windows) {
                "ícono en la bandeja y notificación"
            } else {
                "notificación del escritorio (notify-send)"
            }
        } else {
            "No disponible (la pantalla es una VM leída por VNC)"
        }
    );
    match accesos::ultimas(&config.directorio_datos, 1) {
        Ok(l) if l.is_empty() => println!("Último acceso:      ninguno registrado"),
        Ok(l) => println!("Último acceso:      {}", l[0]),
        Err(e) => println!("Último acceso:      no se pudo leer ({e})"),
    }
    println!(
        "Video:              {:?}, {} fps máx., dispositivo {}",
        config.video.modo,
        config.video.fps_maximo,
        config.video.dispositivo.display()
    );
}

fn mostrar_accesos(config: &Configuracion, n: usize) -> Result<(), String> {
    let lineas = accesos::ultimas(&config.directorio_datos, n).map_err(|e| {
        format!(
            "no se pudo leer {}: {e}",
            accesos::ruta(&config.directorio_datos).display()
        )
    })?;
    if lineas.is_empty() {
        println!("Aún no hay accesos registrados.");
    }
    for l in lineas {
        println!("{l}");
    }
    Ok(())
}

/// «win11 (ubuntu)» si la configuración le da nombre a la instancia; si no, el del equipo.
fn nombre_visible(nombre: Option<&str>, equipo: &str) -> String {
    match nombre.map(str::trim) {
        Some(n) if !n.is_empty() && n != equipo => format!("{n} ({equipo})"),
        _ => equipo.to_string(),
    }
}

fn nombre_equipo() -> String {
    #[cfg(windows)]
    let nombre = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(windows))]
    let nombre = std::fs::read_to_string("/etc/hostname").ok();
    nombre
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "fastvnc".into())
}

/// Tamaño a partir del cual `servidor.log` se renombra a `servidor.log.1` al arrancar.
const LOG_MAXIMO: u64 = 5 * 1024 * 1024;

/// Punto de entrada de `fastvnc-servidor-fondo` (Windows, sin consola). Acepta
/// `--config RUTA`. En Linux se usa el subcomando `fastvnc-servidor fondo`.
pub fn fondo() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ruta = match args.as_slice() {
        [] => config::ruta_predeterminada(),
        [opcion, ruta] if opcion == "--config" => PathBuf::from(ruta),
        _ => return ExitCode::FAILURE,
    };
    fondo_con(ruta)
}

/// Log del modo fondo: `servidor.log` junto a la configuración. Si supera
/// [`LOG_MAXIMO`], se renombra a `servidor.log.1` y se empieza uno nuevo.
fn abrir_log(ruta_config: &std::path::Path) -> std::io::Result<std::fs::File> {
    let carpeta = ruta_config.parent().map(PathBuf::from).unwrap_or_default();
    let log = carpeta.join("servidor.log");
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > LOG_MAXIMO) {
        let _ = std::fs::rename(&log, carpeta.join("servidor.log.1"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
}

/// Arranca el servidor sin terminal, con los logs en `servidor.log`.
fn fondo_con(ruta: PathBuf) -> ExitCode {
    let Ok(archivo) = abrir_log(&ruta) else {
        return ExitCode::FAILURE;
    };
    iniciar_registro(std::sync::Mutex::new(archivo), false);
    let resultado = Configuracion::cargar(&ruta)
        .map_err(|e| e.to_string())
        .and_then(arrancar);
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("el servidor se detuvo: {e}");
            ExitCode::FAILURE
        }
    }
}

fn iniciar_registro<W>(destino: W, ansi: bool)
where
    W: for<'a> tracing_subscriber::fmt::MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_ansi(ansi)
        .with_writer(destino)
        .init();
}

fn iniciar(config: Configuracion) -> Result<(), String> {
    // Sin códigos de color cuando la salida va a journald o a un archivo.
    iniciar_registro(std::io::stderr, std::io::stderr().is_terminal());
    arrancar(config)
}

fn arrancar(config: Configuracion) -> Result<(), String> {
    // Coordenadas reales en píxeles (captura y mouse) aunque Windows escale al 125 % o 150 %.
    #[cfg(windows)]
    fuentes::windows::activar_dpi_por_monitor();

    let hash = HashContrasena::cargar(&config.ruta_hash_contrasena())
        .map_err(|e| format!("{} ({e})", config.ruta_hash_contrasena().display()))?;
    let identidad = IdentidadTls::cargar_o_generar(&config).map_err(|e| e.to_string())?;
    let nombre_equipo = nombre_visible(config.nombre.as_deref(), &nombre_equipo());
    let config_datos = config.directorio_datos.clone();

    let estado = Arc::new(sesion::EstadoServidor {
        config,
        hash,
        limitador: LimitadorIntentos::default(),
        sesion_unica: tokio::sync::Semaphore::new(1),
        sesion_activa: std::sync::Mutex::new(None),
        nombre_equipo,
        contrasena_fuente: None,
        accesos: Some(accesos::RegistroAccesos::nuevo(&config_datos)),
    });
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no se pudo crear el runtime: {e}"))?;
    runtime.block_on(servidor::ejecutar(estado, &identidad))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nombre_visible_de_la_instancia() {
        assert_eq!(nombre_visible(None, "ubuntu"), "ubuntu");
        assert_eq!(nombre_visible(Some("win11"), "ubuntu"), "win11 (ubuntu)");
        assert_eq!(nombre_visible(Some(" "), "ubuntu"), "ubuntu");
        assert_eq!(nombre_visible(Some("ubuntu"), "ubuntu"), "ubuntu");
    }

    #[test]
    fn el_log_grande_se_rota_al_abrir() {
        let carpeta = std::env::temp_dir().join(format!("fastvnc-log-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let config = carpeta.join("servidor.toml");
        let log = carpeta.join("servidor.log");

        std::fs::write(&log, b"pequeno").unwrap();
        drop(abrir_log(&config).unwrap());
        assert!(
            !carpeta.join("servidor.log.1").exists(),
            "un log pequeño no se rota"
        );

        std::fs::write(&log, vec![b'x'; LOG_MAXIMO as usize + 1]).unwrap();
        drop(abrir_log(&config).unwrap());
        assert!(carpeta.join("servidor.log.1").exists());
        assert_eq!(
            std::fs::metadata(&log).unwrap().len(),
            0,
            "se empieza uno nuevo"
        );

        std::fs::remove_dir_all(&carpeta).unwrap();
    }
}
