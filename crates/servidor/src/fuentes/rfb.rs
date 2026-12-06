//! Fuente `rfb`: cliente RFB 3.8 mínimo (RFC 6143) contra un VNC local.
//!
//! Pensado para el VNC integrado de QEMU, pero sirve para cualquier servidor
//! que ofrezca VNC Authentication y encoding Raw. Lectura y escritura corren en
//! tareas separadas para que ninguna lectura parcial se pierda por cancelación.

use super::{
    Capacidades, EntradaFuente, ErrorFuente, EventoFuente, FuentePantalla, ManejadorFuente,
};
use crate::framebuffer::Framebuffer;
use fastvnc_protocolo::{CURSOR_MAXIMO, DIMENSION_MAXIMA, FormaCursor, Mouse, Tecla, botones};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};

const TIEMPO_CONEXION: Duration = Duration::from_secs(5);
const TEXTO_CORTADO_MAXIMO: u32 = 1024 * 1024;
const NOMBRE_MAXIMO: u32 = 1024;

// Encodings y pseudo-encodings que se solicitan.
const ENC_RAW: i32 = 0;
const ENC_COPYRECT: i32 = 1;
const ENC_CURSOR: i32 = -239;
const ENC_DESKTOP_SIZE: i32 = -223;
const ENC_EXTENDED_DESKTOP_SIZE: i32 = -308;
const ENC_QEMU_EXT_KEY: i32 = -258;
const ENC_QEMU_POINTER_MOTION: i32 = -257;
const ENC_LED_STATE: i32 = -261;

pub struct FuenteRfb {
    pub host: String,
    pub puerto: u16,
    pub contrasena: Option<String>,
}

impl FuentePantalla for FuenteRfb {
    fn capacidades(&self) -> Capacidades {
        Capacidades {
            ve_login: true,
            cursor_separado: true,
        }
    }

    async fn iniciar(&self) -> Result<ManejadorFuente, ErrorFuente> {
        let tcp = tokio::time::timeout(
            TIEMPO_CONEXION,
            TcpStream::connect((self.host.as_str(), self.puerto)),
        )
        .await
        .map_err(|_| ErrorFuente::TiempoAgotado)?
        .map_err(ErrorFuente::Conexion)?;
        tcp.set_nodelay(true)?;
        let (lector, escritor) = tcp.into_split();
        iniciar_sobre(
            BufReader::with_capacity(256 * 1024, lector),
            escritor,
            self.contrasena.as_deref(),
        )
        .await
    }
}

/// Handshake e inicio de las tareas sobre un flujo ya conectado (separado para poder probarlo).
pub async fn iniciar_sobre<R, W>(
    mut lector: R,
    mut escritor: W,
    contrasena: Option<&str>,
) -> Result<ManejadorFuente, ErrorFuente>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (ancho, alto, nombre) = tokio::time::timeout(
        TIEMPO_CONEXION,
        saludo(&mut lector, &mut escritor, contrasena),
    )
    .await
    .map_err(|_| ErrorFuente::TiempoAgotado)??;

    // 32 bpp, profundidad 24, little-endian, color verdadero, BGRX en memoria.
    let mut formato = vec![0u8, 0, 0, 0];
    formato.extend_from_slice(&[32, 24, 0, 1]);
    formato.extend_from_slice(&255u16.to_be_bytes());
    formato.extend_from_slice(&255u16.to_be_bytes());
    formato.extend_from_slice(&255u16.to_be_bytes());
    formato.extend_from_slice(&[16, 8, 0, 0, 0, 0]);
    escritor.write_all(&formato).await?;

    let encodings = [
        ENC_COPYRECT,
        ENC_RAW,
        ENC_CURSOR,
        ENC_EXTENDED_DESKTOP_SIZE,
        ENC_DESKTOP_SIZE,
        ENC_QEMU_EXT_KEY,
        ENC_QEMU_POINTER_MOTION,
        ENC_LED_STATE,
    ];
    let mut mensaje = vec![2u8, 0];
    mensaje.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for e in encodings {
        mensaje.extend_from_slice(&e.to_be_bytes());
    }
    escritor.write_all(&mensaje).await?;
    escritor
        .write_all(&solicitud_actualizacion(false, ancho, alto))
        .await?;
    escritor.flush().await?;

    let framebuffer = Arc::new(Mutex::new(Framebuffer::nuevo(ancho, alto)));
    let (tx_version, version) = watch::channel(0u64);
    let (tx_eventos, eventos) = mpsc::channel(64);
    let (tx_entrada, rx_entrada) = mpsc::channel::<EntradaFuente>(256);
    let (tx_solicitud, rx_solicitud) = mpsc::channel::<(u16, u16)>(4);

    let escritura = tokio::spawn(tarea_escritura(escritor, rx_entrada, rx_solicitud));
    let lectura = {
        let fb = framebuffer.clone();
        tokio::spawn(async move {
            let r = tarea_lectura(lector, fb, tx_version, tx_eventos, tx_solicitud).await;
            escritura.abort();
            r
        })
    };

    Ok(ManejadorFuente {
        nombre,
        framebuffer,
        version,
        eventos,
        entrada: tx_entrada,
        tarea: lectura,
    })
}

/// Versión, seguridad e inicialización. Devuelve ancho, alto y nombre de la pantalla.
async fn saludo<R, W>(
    lector: &mut R,
    escritor: &mut W,
    contrasena: Option<&str>,
) -> Result<(u16, u16, String), ErrorFuente>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut version = [0u8; 12];
    lector.read_exact(&mut version).await?;
    if &version[..4] != b"RFB " {
        return Err(ErrorFuente::Protocolo("no es un servidor RFB".into()));
    }
    let menor = std::str::from_utf8(&version[8..11])
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if &version[4..7] != b"003" || menor < 8 {
        return Err(ErrorFuente::Protocolo(format!(
            "versión no soportada: {}",
            String::from_utf8_lossy(&version).trim()
        )));
    }
    escritor.write_all(b"RFB 003.008\n").await?;
    escritor.flush().await?;

    let cantidad = lector.read_u8().await?;
    if cantidad == 0 {
        let motivo = leer_texto(lector, NOMBRE_MAXIMO).await?;
        return Err(ErrorFuente::Protocolo(format!(
            "el servidor rechazó la conexión: {motivo}"
        )));
    }
    let mut tipos = vec![0u8; cantidad as usize];
    lector.read_exact(&mut tipos).await?;

    // Sin contraseña y con "None" disponible se usa "None": un VNC puede ofrecer ambos.
    if tipos.contains(&2) && (contrasena.is_some() || !tipos.contains(&1)) {
        let contrasena = contrasena
            .ok_or_else(|| ErrorFuente::SinContrasena("el VNC de origen pide contraseña".into()))?;
        escritor.write_all(&[2]).await?;
        escritor.flush().await?;
        let mut reto = [0u8; 16];
        lector.read_exact(&mut reto).await?;
        escritor
            .write_all(&respuesta_vnc(contrasena, &reto))
            .await?;
        escritor.flush().await?;
    } else if tipos.contains(&1) {
        // Seguridad "None": solo aceptable porque la conexión es local.
        escritor.write_all(&[1]).await?;
        escritor.flush().await?;
    } else {
        return Err(ErrorFuente::SeguridadNoSoportada(nombres_seguridad(&tipos)));
    }

    if lector.read_u32().await? != 0 {
        let motivo = leer_texto(lector, NOMBRE_MAXIMO).await.unwrap_or_default();
        tracing::warn!("el VNC de origen rechazó la autenticación: {motivo}");
        return Err(ErrorFuente::AutenticacionRechazada);
    }

    // ClientInit: compartido (no expulsa a otros visores).
    escritor.write_all(&[1]).await?;
    escritor.flush().await?;
    let ancho = lector.read_u16().await?;
    let alto = lector.read_u16().await?;
    let mut formato = [0u8; 16];
    lector.read_exact(&mut formato).await?;
    let nombre = leer_texto(lector, NOMBRE_MAXIMO).await?;
    validar_dimensiones(ancho, alto)?;
    Ok((ancho, alto, nombre))
}

fn validar_dimensiones(ancho: u16, alto: u16) -> Result<(), ErrorFuente> {
    if ancho == 0 || alto == 0 || ancho > DIMENSION_MAXIMA || alto > DIMENSION_MAXIMA {
        return Err(ErrorFuente::Protocolo(format!(
            "dimensiones inválidas {ancho}x{alto}"
        )));
    }
    Ok(())
}

async fn leer_texto<R: AsyncRead + Unpin>(
    lector: &mut R,
    maximo: u32,
) -> Result<String, ErrorFuente> {
    let largo = lector.read_u32().await?;
    if largo > maximo {
        return Err(ErrorFuente::Protocolo(format!(
            "texto demasiado largo ({largo} bytes)"
        )));
    }
    let mut bytes = vec![0u8; largo as usize];
    lector.read_exact(&mut bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Respuesta de VNC Authentication: DES-ECB del reto con la contraseña (8 bytes, bits invertidos).
pub fn respuesta_vnc(contrasena: &str, reto: &[u8; 16]) -> [u8; 16] {
    use des::cipher::{BlockCipherEncrypt, KeyInit};
    let mut clave = [0u8; 8];
    for (destino, origen) in clave.iter_mut().zip(contrasena.as_bytes()) {
        *destino = origen.reverse_bits();
    }
    let cifrador = des::Des::new(&clave.into());
    let mut salida = *reto;
    let (bloques, _) = salida.as_chunks_mut::<8>();
    for bloque in bloques {
        let mut bloque_des = (*bloque).into();
        cifrador.encrypt_block(&mut bloque_des);
        bloque.copy_from_slice(&bloque_des);
    }
    salida
}

fn solicitud_actualizacion(incremental: bool, ancho: u16, alto: u16) -> [u8; 10] {
    let mut m = [0u8; 10];
    m[0] = 3;
    m[1] = incremental as u8;
    m[6..8].copy_from_slice(&ancho.to_be_bytes());
    m[8..10].copy_from_slice(&alto.to_be_bytes());
    m
}

/// Ritmo real de la fuente: cuántas actualizaciones entrega QEMU y dónde se va el tiempo.
#[derive(Default)]
struct MedicionFuente {
    actualizaciones: u32,
    espera: Duration,
    transferencia: Duration,
    pixeles: u64,
    pantalla: u64,
    desde: Option<Instant>,
}

impl MedicionFuente {
    fn registrar(
        &mut self,
        espera: Duration,
        transferencia: Duration,
        pixeles: u64,
        pantalla: u64,
    ) {
        let desde = *self.desde.get_or_insert_with(Instant::now);
        self.actualizaciones += 1;
        self.espera += espera;
        self.transferencia += transferencia;
        self.pixeles += pixeles;
        self.pantalla += pantalla.max(1);
        let transcurrido = desde.elapsed();
        if transcurrido < Duration::from_secs(10) {
            return;
        }
        let n = self.actualizaciones as f64;
        tracing::info!(
            "fuente rfb: {:.1} actualizaciones/s, {:.1} MB/s, {:.0}% de pantalla por actualización, espera a QEMU {:.1} ms, transferencia {:.1} ms",
            n / transcurrido.as_secs_f64(),
            self.pixeles as f64 * 4.0 / transcurrido.as_secs_f64() / 1e6,
            self.pixeles as f64 * 100.0 / self.pantalla as f64,
            self.espera.as_secs_f64() * 1000.0 / n,
            self.transferencia.as_secs_f64() * 1000.0 / n
        );
        *self = MedicionFuente::default();
    }
}

async fn tarea_lectura<R: AsyncRead + Unpin>(
    mut lector: R,
    framebuffer: Arc<Mutex<Framebuffer>>,
    tx_version: watch::Sender<u64>,
    tx_eventos: mpsc::Sender<EventoFuente>,
    tx_solicitud: mpsc::Sender<(u16, u16)>,
) -> Result<(), ErrorFuente> {
    let mut buffer = Vec::new();
    let mut version = 0u64;
    let mut medicion = MedicionFuente::default();
    let mut pedido = Instant::now();
    loop {
        let tipo = lector.read_u8().await?;
        let llegada = Instant::now();
        match tipo {
            0 => {
                let mut pixeles = 0u64;
                lector.read_u8().await?; // relleno
                let rectangulos = lector.read_u16().await?;
                for _ in 0..rectangulos {
                    let x = lector.read_u16().await?;
                    let y = lector.read_u16().await?;
                    let w = lector.read_u16().await?;
                    let h = lector.read_u16().await?;
                    let encoding = lector.read_i32().await?;
                    match encoding {
                        ENC_RAW => {
                            let (fw, fh) = {
                                let fb = fb_bloqueado(&framebuffer)?;
                                (fb.ancho, fb.alto)
                            };
                            if x as u32 + w as u32 > fw as u32 || y as u32 + h as u32 > fh as u32 {
                                return Err(ErrorFuente::Protocolo(format!(
                                    "rectángulo fuera de la pantalla: {w}x{h}+{x}+{y}"
                                )));
                            }
                            buffer.resize(w as usize * h as usize * 4, 0);
                            lector.read_exact(&mut buffer).await?;
                            pixeles += w as u64 * h as u64;
                            fb_bloqueado(&framebuffer)?
                                .aplicar_region(x, y, w, h, &buffer)
                                .map_err(ErrorFuente::Protocolo)?;
                        }
                        ENC_COPYRECT => {
                            let sx = lector.read_u16().await?;
                            let sy = lector.read_u16().await?;
                            fb_bloqueado(&framebuffer)?
                                .copiar_region(sx, sy, x, y, w, h)
                                .map_err(ErrorFuente::Protocolo)?;
                        }
                        ENC_CURSOR => {
                            let cursor = leer_cursor(&mut lector, x, y, w, h).await?;
                            let _ = tx_eventos.try_send(EventoFuente::Cursor(cursor));
                        }
                        ENC_DESKTOP_SIZE => redimensionar(&framebuffer, &tx_eventos, w, h).await?,
                        ENC_EXTENDED_DESKTOP_SIZE => {
                            let pantallas = lector.read_u8().await?;
                            let mut resto = vec![0u8; 3 + 16 * pantallas as usize];
                            lector.read_exact(&mut resto).await?;
                            // y = código de estado; solo los cambios exitosos (0) redimensionan.
                            if y == 0 {
                                redimensionar(&framebuffer, &tx_eventos, w, h).await?;
                            }
                        }
                        ENC_LED_STATE => {
                            lector.read_u8().await?;
                        }
                        ENC_QEMU_EXT_KEY | ENC_QEMU_POINTER_MOTION => {}
                        otro => {
                            return Err(ErrorFuente::Protocolo(format!(
                                "encoding no solicitado: {otro}"
                            )));
                        }
                    }
                }
                version += 1;
                let _ = tx_version.send(version);
                let (ancho, alto) = {
                    let fb = fb_bloqueado(&framebuffer)?;
                    (fb.ancho, fb.alto)
                };
                medicion.registrar(
                    llegada - pedido,
                    llegada.elapsed(),
                    pixeles,
                    ancho as u64 * alto as u64,
                );
                if tx_solicitud.send((ancho, alto)).await.is_err() {
                    return Ok(());
                }
                pedido = Instant::now();
            }
            1 => {
                return Err(ErrorFuente::Protocolo(
                    "SetColourMapEntries no esperado con color verdadero".into(),
                ));
            }
            2 => {
                let _ = tx_eventos.try_send(EventoFuente::Campana);
            }
            3 => {
                let mut relleno = [0u8; 3];
                lector.read_exact(&mut relleno).await?;
                let largo = lector.read_u32().await?;
                if largo > TEXTO_CORTADO_MAXIMO {
                    return Err(ErrorFuente::Protocolo(
                        "texto del portapapeles demasiado largo".into(),
                    ));
                }
                // Portapapeles fuera de alcance por ahora: se descarta.
                let mut descarte = vec![0u8; largo as usize];
                lector.read_exact(&mut descarte).await?;
            }
            tipo => {
                return Err(ErrorFuente::Protocolo(format!(
                    "mensaje del servidor no soportado: {tipo}"
                )));
            }
        }
    }
}

fn fb_bloqueado(
    fb: &Mutex<Framebuffer>,
) -> Result<std::sync::MutexGuard<'_, Framebuffer>, ErrorFuente> {
    fb.lock()
        .map_err(|_| ErrorFuente::Protocolo("framebuffer envenenado".into()))
}

async fn redimensionar(
    framebuffer: &Arc<Mutex<Framebuffer>>,
    tx_eventos: &mpsc::Sender<EventoFuente>,
    ancho: u16,
    alto: u16,
) -> Result<(), ErrorFuente> {
    validar_dimensiones(ancho, alto)?;
    {
        let mut fb = fb_bloqueado(framebuffer)?;
        // QEMU anuncia el tamaño inicial con ExtendedDesktopSize: si no cambia, no es un evento.
        if (fb.ancho, fb.alto) == (ancho, alto) {
            return Ok(());
        }
        fb.redimensionar(ancho, alto);
    }
    tx_eventos
        .send(EventoFuente::Resolucion { ancho, alto })
        .await
        .map_err(|_| ErrorFuente::Cerrada)
}

/// Nombres legibles de los tipos de seguridad RFB que ofrece un servidor.
fn nombres_seguridad(tipos: &[u8]) -> String {
    let nombres: Vec<String> = tipos
        .iter()
        .map(|t| match t {
            5 | 6 => "RA2 (RealVNC)".to_string(),
            16 => "Tight".to_string(),
            18 => "TLS".to_string(),
            19 => "VeNCrypt".to_string(),
            30 => "ARD (macOS)".to_string(),
            otro => format!("tipo {otro}"),
        })
        .collect();
    nombres.join(", ")
}

/// Pseudo-encoding Cursor: píxeles BGRX + máscara de 1 bit por píxel (MSB primero).
async fn leer_cursor<R: AsyncRead + Unpin>(
    lector: &mut R,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
) -> Result<FormaCursor, ErrorFuente> {
    if w > CURSOR_MAXIMO || h > CURSOR_MAXIMO {
        return Err(ErrorFuente::Protocolo(format!(
            "cursor demasiado grande: {w}x{h}"
        )));
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut pixeles = vec![0u8; wu * hu * 4];
    lector.read_exact(&mut pixeles).await?;
    let bytes_fila = wu.div_ceil(8);
    let mut mascara = vec![0u8; bytes_fila * hu];
    lector.read_exact(&mut mascara).await?;

    let mut rgba = vec![0u8; wu * hu * 4];
    for fila in 0..hu {
        for col in 0..wu {
            let i = (fila * wu + col) * 4;
            let visible = mascara[fila * bytes_fila + col / 8] & (0x80 >> (col % 8)) != 0;
            rgba[i] = pixeles[i + 2];
            rgba[i + 1] = pixeles[i + 1];
            rgba[i + 2] = pixeles[i];
            rgba[i + 3] = if visible { 255 } else { 0 };
        }
    }
    // Punto activo fuera de la imagen (posible con servidores raros): se ajusta.
    let punto_x = if w == 0 { 0 } else { x.min(w - 1) };
    let punto_y = if h == 0 { 0 } else { y.min(h - 1) };
    Ok(FormaCursor {
        ancho: w,
        alto: h,
        punto_x,
        punto_y,
        rgba,
    })
}

/// Convierte el scancode del protocolo (0xE0xx para teclas extendidas) al número de tecla de QEMU.
pub fn scancode_a_qnum(scancode: u16) -> Option<u32> {
    let bajo = (scancode & 0xFF) as u32;
    match scancode >> 8 {
        0 if bajo > 0 && bajo < 0x80 => Some(bajo),
        0xE0 if bajo > 0 && bajo < 0x80 => Some(0x80 | bajo),
        _ => None,
    }
}

async fn tarea_escritura<W: AsyncWrite + Unpin>(
    mut escritor: W,
    mut rx_entrada: mpsc::Receiver<EntradaFuente>,
    mut rx_solicitud: mpsc::Receiver<(u16, u16)>,
) -> Result<(), ErrorFuente> {
    let mut presionadas: HashSet<u32> = HashSet::new();
    let mut ultimo_mouse = (0u16, 0u16, 0u8);
    loop {
        tokio::select! {
            solicitud = rx_solicitud.recv() => {
                let Some((ancho, alto)) = solicitud else { return Ok(()) };
                escritor.write_all(&solicitud_actualizacion(true, ancho, alto)).await?;
            }
            entrada = rx_entrada.recv() => {
                let Some(entrada) = entrada else { return Ok(()) };
                match entrada {
                    EntradaFuente::Tecla(Tecla { scancode, presionada }) => {
                        let Some(qnum) = scancode_a_qnum(scancode) else {
                            tracing::debug!("scancode no soportado: {scancode:#06x}");
                            continue;
                        };
                        if presionada { presionadas.insert(qnum); } else { presionadas.remove(&qnum); }
                        escritor.write_all(&evento_tecla_qemu(qnum, presionada)).await?;
                    }
                    EntradaFuente::Mouse(m) => {
                        ultimo_mouse = (m.x, m.y, m.botones);
                        escritor.write_all(&eventos_mouse(&m)).await?;
                    }
                    EntradaFuente::SoltarTodo => {
                        for qnum in presionadas.drain() {
                            escritor.write_all(&evento_tecla_qemu(qnum, false)).await?;
                        }
                        let (x, y, _) = ultimo_mouse;
                        escritor.write_all(&evento_puntero(0, x, y)).await?;
                    }
                }
            }
        }
        escritor.flush().await?;
    }
}

/// QEMU Extended Key Event: tipo 255, submensaje 0, presionada, keysym (0: usar keycode), keycode.
fn evento_tecla_qemu(qnum: u32, presionada: bool) -> [u8; 12] {
    let mut m = [0u8; 12];
    m[0] = 255;
    m[1] = 0;
    m[2..4].copy_from_slice(&(presionada as u16).to_be_bytes());
    m[8..12].copy_from_slice(&qnum.to_be_bytes());
    m
}

fn evento_puntero(mascara: u8, x: u16, y: u16) -> [u8; 6] {
    let mut m = [0u8; 6];
    m[0] = 5;
    m[1] = mascara;
    m[2..4].copy_from_slice(&x.to_be_bytes());
    m[4..6].copy_from_slice(&y.to_be_bytes());
    m
}

/// PointerEvent RFB: la rueda son los botones 4/5 (vertical) y 6/7 (horizontal), pulsados y soltados.
fn eventos_mouse(m: &Mouse) -> Vec<u8> {
    let mut base = 0u8;
    if m.botones & botones::IZQUIERDO != 0 {
        base |= 1;
    }
    if m.botones & botones::CENTRAL != 0 {
        base |= 2;
    }
    if m.botones & botones::DERECHO != 0 {
        base |= 4;
    }
    let mut salida = evento_puntero(base, m.x, m.y).to_vec();
    let mut rueda = |pasos: i8, positivo: u8, negativo: u8| {
        let bit = if pasos > 0 { positivo } else { negativo };
        for _ in 0..pasos.unsigned_abs().min(10) {
            salida.extend_from_slice(&evento_puntero(base | bit, m.x, m.y));
            salida.extend_from_slice(&evento_puntero(base, m.x, m.y));
        }
    };
    rueda(m.rueda_vertical, 8, 16);
    rueda(m.rueda_horizontal, 64, 32);
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use tokio::io::duplex;

    /// Vector generado con OpenSSL (DES-ECB) para la contraseña "password"
    /// y el reto 00..0F, con la clave de bits invertidos según VNC.
    #[test]
    fn respuesta_vnc_coincide_con_vector_conocido() {
        let reto: [u8; 16] = core::array::from_fn(|i| i as u8);
        let esperado = hex("b866924125c8eebb9debc1db61c538e2");
        assert_eq!(respuesta_vnc("password", &reto).to_vec(), esperado);
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn convierte_scancodes() {
        assert_eq!(scancode_a_qnum(0x1E), Some(0x1E)); // A
        assert_eq!(scancode_a_qnum(0xE01D), Some(0x9D)); // Ctrl derecho
        assert_eq!(scancode_a_qnum(0xE048), Some(0xC8)); // flecha arriba
        assert_eq!(scancode_a_qnum(0), None);
        assert_eq!(scancode_a_qnum(0x80), None);
        assert_eq!(scancode_a_qnum(0xE100), None);
    }

    #[test]
    fn rueda_genera_pulsar_y_soltar() {
        let m = Mouse {
            x: 1,
            y: 2,
            botones: botones::IZQUIERDO,
            rueda_vertical: 2,
            rueda_horizontal: 0,
        };
        let bytes = eventos_mouse(&m);
        let mascaras: Vec<u8> = bytes.chunks(6).map(|c| c[1]).collect();
        assert_eq!(mascaras, vec![1, 1 | 8, 1, 1 | 8, 1]);
    }

    /// Servidor RFB de prueba: saludo, VNC Auth y un FramebufferUpdate con varios encodings.
    async fn servidor_falso(
        mut s: tokio::io::DuplexStream,
        contrasena: &str,
        aceptar: bool,
    ) -> Vec<u8> {
        s.write_all(b"RFB 003.008\n").await.unwrap();
        let mut v = [0u8; 12];
        s.read_exact(&mut v).await.unwrap();
        assert_eq!(&v, b"RFB 003.008\n");
        s.write_all(&[1, 2]).await.unwrap();
        assert_eq!(s.read_u8().await.unwrap(), 2);
        let reto = [7u8; 16];
        s.write_all(&reto).await.unwrap();
        let mut resp = [0u8; 16];
        s.read_exact(&mut resp).await.unwrap();
        let ok = aceptar && resp == respuesta_vnc(contrasena, &reto);
        s.write_u32(if ok { 0 } else { 1 }).await.unwrap();
        if !ok {
            s.write_u32(5).await.unwrap();
            s.write_all(b"falla").await.unwrap();
            return vec![];
        }
        assert_eq!(
            s.read_u8().await.unwrap(),
            1,
            "ClientInit debe ser compartido"
        );
        s.write_u16(4).await.unwrap();
        s.write_u16(2).await.unwrap();
        s.write_all(&[0u8; 16]).await.unwrap();
        s.write_u32(6).await.unwrap();
        s.write_all(b"prueba").await.unwrap();
        // Lee SetPixelFormat (20) + SetEncodings (4 + 4*8) + solicitud (10)
        let mut recibido = vec![0u8; 20 + 4 + 4 * 8 + 10];
        s.read_exact(&mut recibido).await.unwrap();

        // FramebufferUpdate: Raw 2x1 en (1,0), LED, cursor 1x1, ExtendedDesktopSize a 6x2
        let mut fbu = vec![0u8, 0, 0, 4];
        fbu.extend_from_slice(&[0, 1, 0, 0, 0, 2, 0, 1]);
        fbu.extend_from_slice(&ENC_RAW.to_be_bytes());
        fbu.extend_from_slice(&[1, 2, 3, 0, 4, 5, 6, 0]);
        fbu.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        fbu.extend_from_slice(&ENC_LED_STATE.to_be_bytes());
        fbu.push(0b010);
        fbu.extend_from_slice(&[0, 0, 0, 0, 0, 1, 0, 1]);
        fbu.extend_from_slice(&ENC_CURSOR.to_be_bytes());
        fbu.extend_from_slice(&[10, 20, 30, 0, 0x80]);
        fbu.extend_from_slice(&[0, 1, 0, 0, 0, 6, 0, 2]);
        fbu.extend_from_slice(&ENC_EXTENDED_DESKTOP_SIZE.to_be_bytes());
        fbu.extend_from_slice(&[1, 0, 0, 0]);
        fbu.extend_from_slice(&[0u8; 16]);
        s.write_all(&fbu).await.unwrap();
        // Espera la solicitud incremental con el nuevo tamaño
        let mut sol = [0u8; 10];
        s.read_exact(&mut sol).await.unwrap();
        sol.to_vec()
    }

    #[tokio::test]
    async fn handshake_actualizacion_y_redimension() {
        let (cliente, servidor) = duplex(64 * 1024);
        let tarea_servidor = tokio::spawn(servidor_falso(servidor, "clave123", true));
        let (lector, escritor) = tokio::io::split(cliente);
        let mut m = iniciar_sobre(lector, escritor, Some("clave123"))
            .await
            .unwrap();
        assert_eq!(m.nombre, "prueba");

        let evento = m.eventos.recv().await.unwrap();
        match evento {
            EventoFuente::Cursor(c) => {
                assert_eq!((c.ancho, c.alto), (1, 1));
                assert_eq!(c.rgba, vec![30, 20, 10, 255]);
            }
            otro => panic!("se esperaba cursor: {otro:?}"),
        }
        assert!(matches!(
            m.eventos.recv().await.unwrap(),
            EventoFuente::Resolucion { ancho: 6, alto: 2 }
        ));
        m.version.changed().await.unwrap();
        assert_eq!(*m.version.borrow(), 1);
        let dimensiones = {
            let fb = m.framebuffer.lock().unwrap();
            (fb.ancho, fb.alto)
        };
        assert_eq!(dimensiones, (6, 2));

        let sol = tarea_servidor.await.unwrap();
        assert_eq!(sol, solicitud_actualizacion(true, 6, 2).to_vec());
    }

    #[tokio::test]
    async fn contrasena_incorrecta_se_rechaza() {
        let (cliente, servidor) = duplex(64 * 1024);
        tokio::spawn(servidor_falso(servidor, "otra-clave", true));
        let (lector, escritor) = tokio::io::split(cliente);
        let r = iniciar_sobre(lector, escritor, Some("clave123")).await;
        assert!(matches!(r, Err(ErrorFuente::AutenticacionRechazada)));
    }

    #[tokio::test]
    async fn rechaza_rectangulo_fuera_de_pantalla_y_cursor_gigante() {
        for caso in 0..2 {
            let (cliente, mut servidor) = duplex(64 * 1024);
            let (lector, escritor) = tokio::io::split(cliente);
            let tarea = tokio::spawn(async move { iniciar_sobre(lector, escritor, None).await });
            servidor.write_all(b"RFB 003.008\n").await.unwrap();
            let mut v = [0u8; 12];
            servidor.read_exact(&mut v).await.unwrap();
            servidor.write_all(&[1, 1]).await.unwrap();
            servidor.read_u8().await.unwrap();
            servidor.write_u32(0).await.unwrap();
            servidor.read_u8().await.unwrap();
            servidor.write_all(&[0, 4, 0, 2]).await.unwrap();
            servidor.write_all(&[0u8; 16]).await.unwrap();
            servidor.write_u32(0).await.unwrap();
            let mut descarte = vec![0u8; 20 + 4 + 4 * 8 + 10];
            servidor.read_exact(&mut descarte).await.unwrap();
            let mut fbu = vec![0u8, 0, 0, 1];
            if caso == 0 {
                fbu.extend_from_slice(&[0, 3, 0, 0, 0, 2, 0, 1]); // 2x1 en x=3 con ancho 4
                fbu.extend_from_slice(&ENC_RAW.to_be_bytes());
            } else {
                fbu.extend_from_slice(&[0, 0, 0, 0, 4, 0, 4, 0]); // cursor 1024x1024
                fbu.extend_from_slice(&ENC_CURSOR.to_be_bytes());
            }
            servidor.write_all(&fbu).await.unwrap();
            let m = tarea.await.unwrap().unwrap();
            let resultado = m.tarea_resultado().await;
            assert!(
                matches!(resultado, Err(ErrorFuente::Protocolo(_))),
                "caso {caso}: {resultado:?}"
            );
        }
    }

    impl ManejadorFuente {
        async fn tarea_resultado(mut self) -> Result<(), ErrorFuente> {
            let tarea = std::mem::replace(&mut self.tarea, tokio::spawn(async { Ok(()) }));
            tarea.await.unwrap()
        }
    }
}
