//! `fastvnc-sonda`: cliente de consola para probar un servidor FastVNC de punta a punta.
//!
//! Se conecta, autentica, recibe video durante N segundos midiendo fps, bitrate y
//! latencia (Ping/Pong) y opcionalmente guarda el H.264 en un archivo `.fvnc`
//! ([u32 BE largo][u8 clave][Annex B]) para decodificarlo con WebCodecs.
//!
//! Con `--portapapeles TEXTO` envía ese texto al portapapeles remoto al empezar e imprime
//! el que llegue del servidor (para probar el portapapeles compartido).
//!
//! Uso: fastvnc-sonda HOST:PUERTO ARCHIVO_CONTRASENA [--huella HUELLA] [--segundos N] [--salida RUTA]
//!      [--portapapeles TEXTO] [--limite-kbps N [--limite-durante SEGUNDOS]] [--pedir-keyframes]
//!
//! `--limite-kbps` lee el video a ese ritmo como máximo, para simular una red lenta y ver
//! cómo responde la calidad adaptativa del servidor; con `--limite-durante` el límite se
//! quita pasado ese tiempo (para ver la recuperación). `--pedir-keyframes` pide un keyframe
//! cada 100 ms: genera tráfico pesado aunque la pantalla esté quieta.
//!
//! `fastvnc-sonda --buscar [SEGUNDOS]` lista los servidores anunciados en la LAN (mDNS).
//! `fastvnc-sonda --despertar MAC [IP]` envía el paquete de Wake-on-LAN.
//! `fastvnc-sonda --buscar-vnc` barre la red local en busca de servidores VNC sin FastVNC.

use fastvnc_cliente::{ErrorConexion, OpcionesConexion, conectar};
use fastvnc_protocolo::{Mensaje, Ping};
use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() -> ExitCode {
    match ejecutar().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn ejecutar() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--buscar") {
        let segundos = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
        return buscar(segundos);
    }
    if args.first().is_some_and(|a| a == "--despertar") {
        let uso = "uso: fastvnc-sonda --despertar MAC [IP]";
        let mac = args
            .get(1)
            .and_then(|m| fastvnc_cliente::wol::Mac::leer(m))
            .ok_or(uso)?;
        let ip = match args.get(2) {
            Some(t) => Some(t.parse().map_err(|_| uso)?),
            None => None,
        };
        let enviados = fastvnc_cliente::wol::despertar(mac, ip).map_err(|e| e.to_string())?;
        println!("Paquete mágico para {mac} enviado a {enviados} destinos.");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--buscar-vnc") {
        use fastvnc_cliente::escaneo;
        let direcciones = escaneo::direcciones_locales();
        println!(
            "Barriendo {} direcciones, puertos 5900–5920…",
            direcciones.len()
        );
        let inicio = std::time::Instant::now();
        for v in escaneo::buscar_vnc(&direcciones, escaneo::PUERTOS_VNC).await {
            println!("{}:{}  {:?}", v.ip, v.puerto, v.seguridad);
        }
        println!("Terminado en {:.1} s", inicio.elapsed().as_secs_f32());
        return Ok(());
    }
    let uso = "uso: fastvnc-sonda HOST:PUERTO ARCHIVO_CONTRASENA [--huella H] [--segundos N] [--salida RUTA] [--monitor N] [--enviar RUTA] [--listar RUTA] [--traer RUTA [--destino CARPETA]]";
    let destino = args.first().ok_or(uso)?;
    let archivo_contrasena = args.get(1).ok_or(uso)?;
    let opcion = |nombre: &str| {
        args.iter()
            .position(|a| a == nombre)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let segundos: u64 = opcion("--segundos")
        .map(|s| s.parse().map_err(|_| "segundos inválidos"))
        .transpose()?
        .unwrap_or(10);
    let salida = opcion("--salida");
    let portapapeles = opcion("--portapapeles");
    let limite_kbps: Option<f64> = opcion("--limite-kbps")
        .map(|s| s.parse().map_err(|_| "límite inválido"))
        .transpose()?
        .filter(|k: &f64| *k > 0.0);
    let limite_durante: Option<Duration> = opcion("--limite-durante")
        .map(|s| {
            s.parse()
                .map(Duration::from_secs)
                .map_err(|_| "duración inválida")
        })
        .transpose()?;
    let pedir_keyframes = args.iter().any(|a| a == "--pedir-keyframes");
    // `--monitor N`: a los 2 s pide ver el monitor N (0 = principal).
    let monitor_pedido: Option<u8> = opcion("--monitor").and_then(|v| v.parse().ok());
    // `--enviar RUTA`: envía el archivo al equipo remoto antes de medir.
    let archivo_enviar = opcion("--enviar").map(std::path::PathBuf::from);
    // `--listar RUTA` (vacía: carpetas de inicio) y `--traer RUTA [--destino CARPETA]`.
    let listar = opcion("--listar");
    let traer = opcion("--traer");
    let destino_traer = opcion("--destino")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let (host, puerto) = destino.rsplit_once(':').ok_or("formato HOST:PUERTO")?;
    let contrasena = std::fs::read_to_string(archivo_contrasena)
        .map_err(|e| format!("no se pudo leer la contraseña: {e}"))?
        .trim_end_matches(['\r', '\n'])
        .to_string();

    let t_conexion = Instant::now();
    let conexion = conectar(OpcionesConexion {
        host: host.into(),
        puerto: puerto.parse().map_err(|_| "puerto inválido")?,
        contrasena,
        huella_esperada: opcion("--huella"),
        nombre_visor: "fastvnc-sonda".into(),
    })
    .await;
    let conexion = match conexion {
        Ok(c) => c,
        Err(ErrorConexion::HuellaDesconocida(h)) => {
            println!("Huella del servidor: {h}");
            println!("Compárala con `fastvnc-servidor huella` y repite con --huella \"{h}\"");
            return Ok(());
        }
        Err(e) => return Err(e.to_string()),
    };
    println!(
        "Conectado a '{}' en {:.0} ms: pantalla '{}' {}x{} a {} fps",
        conexion.nombre_servidor,
        t_conexion.elapsed().as_secs_f64() * 1000.0,
        conexion.inicio.nombre_pantalla,
        conexion.inicio.resolucion.ancho,
        conexion.inicio.resolucion.alto,
        conexion.inicio.fps_objetivo
    );

    let mut archivo = salida
        .as_ref()
        .map(|r| std::fs::File::create(r).map(std::io::BufWriter::new))
        .transpose()
        .map_err(|e| e.to_string())?;
    let inicio = Instant::now();
    let fin = inicio + Duration::from_secs(segundos);
    let conexion_capacidades = conexion.capacidades;
    let mut escritor = conexion.escritor;
    let mut lector = conexion.lector;

    // El lector corre en su propia tarea (no es seguro cancelarlo a mitad).
    let (tx, mut rx) = tokio::sync::mpsc::channel(512);
    let lectura = tokio::spawn(async move {
        // Con límite, cada frame "ocupa" la red el tiempo que tardaría a ese ritmo.
        let mut libre = tokio::time::Instant::now();
        let inicio_lectura = Instant::now();
        loop {
            let r = lector.siguiente().await;
            let limite =
                limite_kbps.filter(|_| limite_durante.is_none_or(|d| inicio_lectura.elapsed() < d));
            if let (Some(kbps), Ok(Mensaje::FrameVideo(f))) = (limite, &r) {
                let ocupa = Duration::from_secs_f64(f.datos.len() as f64 * 8.0 / (kbps * 1000.0));
                libre = libre.max(tokio::time::Instant::now()) + ocupa;
                tokio::time::sleep_until(libre).await;
            }
            let fin = r.is_err();
            if tx.send((Instant::now(), r)).await.is_err() || fin {
                break;
            }
        }
    });

    let (mut frames, mut claves, mut bytes, mut cursores) = (0u32, 0u32, 0usize, 0u32);
    let mut rtts = Vec::new();
    let mut intervalos = Vec::new();
    let mut ultimo_frame: Option<Instant> = None;
    let mut ping = tokio::time::interval(Duration::from_millis(500));
    let mut estres = tokio::time::interval(Duration::from_millis(100));
    let cambio_monitor = tokio::time::sleep(Duration::from_secs(2));
    tokio::pin!(cambio_monitor);
    let mut monitor_enviado = false;
    println!("capacidades del servidor: {:#b}", conexion_capacidades);
    if let Some(texto) = portapapeles {
        escritor
            .enviar(&Mensaje::Portapapeles(fastvnc_protocolo::Portapapeles {
                texto,
            }))
            .await
            .map_err(|e| e.to_string())?;
        println!("portapapeles enviado");
    }
    if let Some(ruta) = listar {
        escritor
            .enviar(&Mensaje::ListarCarpeta(fastvnc_protocolo::ListarCarpeta {
                id: 500,
                ruta,
            }))
            .await
            .map_err(|e| e.to_string())?;
        let espera = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let Ok(Some((_, r))) = tokio::time::timeout_at(espera, rx.recv()).await else {
                println!("listado: sin respuesta");
                break;
            };
            if let Mensaje::ContenidoCarpeta(c) = r.map_err(|e| e.to_string())? {
                println!(
                    "carpeta «{}» (padre {:?}){}{}",
                    c.ruta,
                    c.padre,
                    if c.recortada { ", recortada" } else { "" },
                    if c.error.is_empty() {
                        String::new()
                    } else {
                        format!(", error: {}", c.error)
                    }
                );
                for e in &c.entradas {
                    let tipo = if e.carpeta {
                        "[carpeta]".to_string()
                    } else {
                        format!("{} B", e.tamano)
                    };
                    let destino = if e.destino.is_empty() {
                        String::new()
                    } else {
                        format!(" -> {}", e.destino)
                    };
                    println!("  {} {tipo}{destino}", e.nombre);
                }
                break;
            }
        }
    }
    if let Some(ruta) = traer {
        let t = Instant::now();
        let id = 1000;
        let mut receptor =
            fastvnc_cliente::archivos::Receptor::nuevo(Some(destino_traer), u64::MAX)
                .solo_pedidos();
        receptor.esperar(id);
        escritor
            .enviar(&Mensaje::PedirArchivo(fastvnc_protocolo::PedirArchivo {
                id,
                ruta,
            }))
            .await
            .map_err(|e| e.to_string())?;
        loop {
            let Ok(Some((_, r))) = tokio::time::timeout(Duration::from_secs(30), rx.recv()).await
            else {
                println!("traer: sin respuesta");
                break;
            };
            let m = r.map_err(|e| e.to_string())?;
            if let Mensaje::ArchivoResultado(res) = &m
                && res.id == id
                && !receptor.es_suyo(&m)
                && !res.correcto
            {
                println!("archivo no traído: {}", res.detalle);
                break;
            }
            let (respuesta, evento) = receptor.atender(&m);
            if let Some(resp) = respuesta {
                escritor.enviar(&resp).await.map_err(|e| e.to_string())?;
            }
            use fastvnc_cliente::archivos::EventoRecepcion as E;
            match evento {
                Some(E::Guardado { nombre, bytes, .. }) => {
                    println!(
                        "archivo traído como «{nombre}» ({bytes} bytes) en {:.2} s",
                        t.elapsed().as_secs_f64()
                    );
                    break;
                }
                Some(E::Fallido { motivo, .. }) => {
                    println!("archivo no traído: {motivo}");
                    break;
                }
                Some(E::Cancelado { .. }) => {
                    println!("archivo cancelado por el servidor");
                    break;
                }
                _ => {}
            }
        }
    }
    if let Some(ruta) = archivo_enviar {
        let t = Instant::now();
        let mut ultimo = 0u64;
        let resultado = fastvnc_cliente::archivos::enviar_archivo(
            &ruta,
            1,
            &mut CanalSonda {
                escritor: &mut escritor,
                rx: &mut rx,
            },
            |confirmado, total| {
                if confirmado - ultimo >= 16 * 1024 * 1024 || confirmado == total {
                    ultimo = confirmado;
                    println!("archivo: {confirmado}/{total} bytes");
                }
            },
        )
        .await;
        let s = t.elapsed().as_secs_f64();
        match resultado {
            Ok(nombre) => println!("archivo guardado como «{nombre}» en {s:.2} s"),
            Err(e) => println!("archivo no enviado: {e}"),
        }
    }
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(fin.into()) => break,
            _ = &mut cambio_monitor, if monitor_pedido.is_some() && !monitor_enviado => {
                monitor_enviado = true;
                if let Some(indice) = monitor_pedido {
                    println!("pidiendo el monitor {indice}");
                    escritor
                        .enviar(&Mensaje::ElegirMonitor(fastvnc_protocolo::ElegirMonitor { indice }))
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            _ = estres.tick(), if pedir_keyframes => {
                escritor.enviar(&Mensaje::PedirKeyframe).await.map_err(|e| e.to_string())?;
            }
            _ = ping.tick() => {
                let marca_us = inicio.elapsed().as_micros() as u64;
                escritor.enviar(&Mensaje::Ping(Ping { marca_us })).await.map_err(|e| e.to_string())?;
            }
            recibido = rx.recv() => {
                let Some((llegada, r)) = recibido else { break };
                match r.map_err(|e| e.to_string())? {
                    Mensaje::FrameVideo(f) => {
                        frames += 1;
                        claves += f.clave as u32;
                        bytes += f.datos.len();
                        if let Some(u) = ultimo_frame { intervalos.push(llegada.duration_since(u).as_secs_f64() * 1000.0); }
                        ultimo_frame = Some(llegada);
                        if let Some(a) = archivo.as_mut() {
                            a.write_all(&(f.datos.len() as u32).to_be_bytes()).map_err(|e| e.to_string())?;
                            a.write_all(&[f.clave as u8]).map_err(|e| e.to_string())?;
                            a.write_all(&f.datos).map_err(|e| e.to_string())?;
                        }
                    }
                    Mensaje::Pong(p) => rtts.push((inicio.elapsed().as_micros() as u64 - p.marca_us) as f64 / 1000.0),
                    Mensaje::FormaCursor(_) => cursores += 1,
                    Mensaje::Portapapeles(p) => println!("portapapeles recibido ({} bytes): {:?}", p.texto.len(), p.texto),
                    Mensaje::CambioResolucion(r) => println!("cambio de resolución: {}x{}", r.ancho, r.alto),
                    Mensaje::ListaMonitores(l) => {
                        let nombres: Vec<String> = l.monitores.iter().map(|m| format!("{} {}x{}{}", m.nombre, m.ancho, m.alto, if m.principal { " (principal)" } else { "" })).collect();
                        println!("monitores: [{}], actual {}{}", nombres.join(", "), l.actual, if l.aviso.is_empty() { String::new() } else { format!(", aviso: {}", l.aviso) });
                    }
                    Mensaje::EstadisticasServidor(e) => {
                        if e.fps_x10 > 0 {
                            println!("servidor: {}, {:.1} fps, {} kbps, YUV {:.2} ms, codificación {:.2} ms", e.codificador, f64::from(e.fps_x10) / 10.0, e.kbps, f64::from(e.conversion_us) / 1000.0, f64::from(e.codificacion_us) / 1000.0);
                        }
                    }
                    Mensaje::Adios(a) => { println!("el servidor cerró: {}", a.motivo); break; }
                    otro => println!("mensaje: {:?}", otro.tipo()),
                }
            }
        }
    }
    let _ = escritor
        .enviar(&Mensaje::Adios(fastvnc_protocolo::Adios {
            motivo: "fin de la sonda".into(),
        }))
        .await;
    escritor.cerrar().await;
    lectura.abort();
    if let Some(mut a) = archivo {
        a.flush().map_err(|e| e.to_string())?;
    }

    let s = segundos as f64;
    let percentil = |v: &mut Vec<f64>, q: f64| {
        v.sort_by(|a, b| a.total_cmp(b));
        if v.is_empty() {
            f64::NAN
        } else {
            v[((v.len() - 1) as f64 * q) as usize]
        }
    };
    println!(
        "frames: {frames} ({:.1} fps de media), keyframes: {claves}, formas de cursor: {cursores}",
        frames as f64 / s
    );
    println!(
        "bitrate medio: {:.2} Mbps ({:.2} MB en total)",
        bytes as f64 * 8.0 / s / 1e6,
        bytes as f64 / 1e6
    );
    println!(
        "RTT ping: p50 {:.2} ms, p95 {:.2} ms ({} muestras)",
        percentil(&mut rtts, 0.5),
        percentil(&mut rtts, 0.95),
        rtts.len()
    );
    if !intervalos.is_empty() {
        println!(
            "intervalo entre frames: p50 {:.1} ms, p95 {:.1} ms, máx {:.1} ms",
            percentil(&mut intervalos, 0.5),
            percentil(&mut intervalos, 0.95),
            percentil(&mut intervalos, 1.0)
        );
    }
    if let Some(r) = salida {
        println!("video guardado en {r}");
    }
    Ok(())
}

/// Lista los servidores anunciados en la LAN durante `segundos`.
fn buscar(segundos: u64) -> Result<(), String> {
    let busqueda = fastvnc_descubrimiento::Busqueda::iniciar()?;
    std::thread::sleep(Duration::from_secs(segundos));
    let equipos = busqueda.equipos();
    if equipos.is_empty() {
        println!("No se encontraron servidores en {segundos} s.");
    }
    for e in equipos {
        println!(
            "{}  {}:{}  fuente={}  huella={}…",
            e.nombre, e.ip, e.puerto, e.fuente, e.huella_corta
        );
    }
    Ok(())
}

/// Canal de la sonda para enviar archivos: descarta lo que no sea del envío (video incluido).
struct CanalSonda<'a> {
    escritor: &'a mut fastvnc_cliente::EscritorSesion,
    rx: &'a mut tokio::sync::mpsc::Receiver<(
        Instant,
        Result<Mensaje, fastvnc_protocolo::ErrorProtocolo>,
    )>,
}

impl fastvnc_cliente::archivos::CanalArchivo for CanalSonda<'_> {
    async fn enviar(&mut self, m: Mensaje) -> Result<(), String> {
        self.escritor.enviar(&m).await.map_err(|e| e.to_string())
    }

    async fn recibir(&mut self, espera: Duration) -> Result<Option<Mensaje>, String> {
        let siguiente = async {
            loop {
                match self.rx.recv().await {
                    None => return Err("conexión cerrada".to_string()),
                    Some((_, Err(e))) => return Err(e.to_string()),
                    Some((_, Ok(m))) => match m {
                        Mensaje::ArchivoRespuesta(_)
                        | Mensaje::ArchivoAvance(_)
                        | Mensaje::ArchivoResultado(_)
                        | Mensaje::ArchivoCancelar(_) => return Ok(m),
                        _ => {}
                    },
                }
            }
        };
        match tokio::time::timeout(espera, siguiente).await {
            Ok(r) => r.map(Some),
            Err(_) => Ok(None),
        }
    }
}
