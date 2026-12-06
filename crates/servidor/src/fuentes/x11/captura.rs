//! Bucle de captura X11.
//!
//! DAMAGE avisa cuando algo cambió en la pantalla; la región dañada se pide con XFIXES y
//! solo esos rectángulos se leen con GetImage. Como respaldo (algunos compositores no
//! informan bien los daños), cada segundo se compara la pantalla completa.
//! RandR avisa de los cambios de resolución y XFIXES de los cambios de cursor.

use super::Geometria;
use super::cursor;
use crate::framebuffer::Framebuffer;
use crate::fuentes::local::{Destino, Listo, info_monitor};
use crate::fuentes::{ErrorFuente, EventoFuente};
use fastvnc_protocolo::DIMENSION_MAXIMA;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::damage::{self, ConnectionExt as _};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::xfixes::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, Rectangle, Window};
use x11rb::rust_connection::RustConnection;

/// Pausa cuando no hubo cambios: marca la latencia mínima de captura.
const ESPERA_SIN_CAMBIOS: Duration = Duration::from_millis(8);
/// Cada cuánto se compara la pantalla completa por si DAMAGE no avisó.
const VERIFICACION_COMPLETA: Duration = Duration::from_secs(1);
/// Con más rectángulos dañados que esto se lee su contorno de una vez.
const RECTANGULOS_MAXIMOS: usize = 64;

struct Captura {
    conn: RustConnection,
    raiz: Window,
    region: xfixes::Region,
    damage: damage::Damage,
    /// RandR ≥ 1.5: hay GetMonitors. Con una versión menor se captura la pantalla entera.
    monitores_randr: bool,
}

fn sistema(e: impl std::fmt::Display) -> ErrorFuente {
    ErrorFuente::Sistema(e.to_string())
}

pub fn ejecutar(
    monitor: u32,
    destino: Destino<Geometria>,
    tx_listo: Listo,
) -> Result<(), ErrorFuente> {
    let cap = match abrir() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx_listo.send(Err(e));
            return Ok(());
        }
    };
    let mut g = match geometria_monitor(&cap, monitor) {
        Ok(g) => g,
        Err(e) => {
            let _ = tx_listo.send(Err(e));
            return Ok(());
        }
    };
    destino.aplicar_geometria(&g)?;
    leer(&cap, &g, &[completo(&g)], &destino.framebuffer)?;
    let mut ultimo_cursor = None;
    enviar_cursor(&cap, &destino.eventos, &mut ultimo_cursor);

    let nombre = format!(
        "{} (X11{}, {}x{})",
        nombre_equipo(),
        std::env::var("DISPLAY").unwrap_or_default(),
        g.ancho,
        g.alto
    );
    tracing::info!("captura X11 lista: {nombre}");
    if tx_listo.send(Ok(nombre)).is_err() {
        return Ok(());
    }
    let mut version = 1u64;
    if destino.version.send(version).is_err() {
        return Ok(());
    }

    let mut ultima_verificacion = Instant::now();
    while !destino.version.is_closed() {
        let (mut danado, mut cursor_cambio, mut pantalla_cambio) = (false, false, false);
        while let Some(ev) = cap.conn.poll_for_event().map_err(sistema)? {
            match ev {
                Event::DamageNotify(_) => danado = true,
                Event::XfixesCursorNotify(_) => cursor_cambio = true,
                Event::RandrScreenChangeNotify(_) => pantalla_cambio = true,
                _ => {}
            }
        }

        let mut cambio = false;
        if pantalla_cambio {
            match geometria_monitor(&cap, monitor) {
                Ok(nueva) if nueva != g => {
                    tracing::info!("resolución X11: {}x{}", nueva.ancho, nueva.alto);
                    g = nueva;
                    destino.aplicar_geometria(&g)?;
                    // Primero la imagen nueva y después el aviso: así el keyframe que la
                    // sesión codifica al recibirlo no sale negro.
                    leer(&cap, &g, &[completo(&g)], &destino.framebuffer)?;
                    let evento = EventoFuente::Resolucion {
                        ancho: g.ancho,
                        alto: g.alto,
                    };
                    if destino.eventos.blocking_send(evento).is_err() {
                        break;
                    }
                    cambio = true;
                }
                Ok(_) => {}
                // Durante una reconfiguración el monitor puede faltar un instante: se
                // conserva la zona actual y se reintenta con el siguiente aviso de RandR.
                Err(e) => tracing::warn!("monitor {monitor} no disponible por ahora: {e}"),
            }
        }
        if cursor_cambio {
            enviar_cursor(&cap, &destino.eventos, &mut ultimo_cursor);
        }
        if danado {
            let rects = region_danada(&cap, &g)?;
            cambio |= leer(&cap, &g, &rects, &destino.framebuffer)?;
        }
        if ultima_verificacion.elapsed() >= VERIFICACION_COMPLETA {
            ultima_verificacion = Instant::now();
            cambio |= leer(&cap, &g, &[completo(&g)], &destino.framebuffer)?;
        }

        if cambio {
            version += 1;
            if destino.version.send(version).is_err() {
                break;
            }
        } else {
            std::thread::sleep(ESPERA_SIN_CAMBIOS);
        }
    }
    Ok(())
}

fn abrir() -> Result<Captura, ErrorFuente> {
    let (conn, pantalla) = x11rb::connect(None)
        .map_err(|e| sistema(format!("no se pudo abrir el servidor X ({e})")))?;
    let setup = conn.setup();
    let screen = setup
        .roots
        .get(pantalla)
        .ok_or_else(|| sistema("pantalla X inexistente"))?;
    let raiz = screen.root;

    // GetImage en ZPixmap debe dar BGRX de 8 bits por canal y 32 por píxel, como el
    // framebuffer. Se rechaza, por ejemplo, la profundidad 30 (10 bits por canal).
    let bpp = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == screen.root_depth)
        .map(|f| f.bits_per_pixel);
    let mascaras = screen
        .allowed_depths
        .iter()
        .flat_map(|d| d.visuals.iter())
        .find(|v| v.visual_id == screen.root_visual)
        .map(|v| (v.red_mask, v.green_mask, v.blue_mask));
    if !formato_compatible(
        setup.image_byte_order == ImageOrder::LSB_FIRST,
        screen.root_depth,
        bpp,
        mascaras,
    ) {
        return Err(sistema(format!(
            "formato de pantalla no compatible (profundidad {}); usa 24 bits de color",
            screen.root_depth
        )));
    }

    let falta = |ext: &str| sistema(format!("el servidor X no tiene la extensión {ext}"));
    conn.xfixes_query_version(5, 0)
        .map_err(sistema)?
        .reply()
        .map_err(|_| falta("XFIXES"))?;
    conn.damage_query_version(1, 1)
        .map_err(sistema)?
        .reply()
        .map_err(|_| falta("DAMAGE"))?;
    // El servidor responde con su propia versión, que puede ser menor que la pedida.
    let version_randr = conn
        .randr_query_version(1, 5)
        .map_err(sistema)?
        .reply()
        .ok()
        .map(|v| (v.major_version, v.minor_version));

    let damage = conn.generate_id().map_err(sistema)?;
    conn.damage_create(damage, raiz, damage::ReportLevel::NON_EMPTY)
        .map_err(sistema)?;
    let region = conn.generate_id().map_err(sistema)?;
    conn.xfixes_create_region(region, &[]).map_err(sistema)?;
    conn.xfixes_select_cursor_input(raiz, xfixes::CursorNotifyMask::DISPLAY_CURSOR)
        .map_err(sistema)?;
    if version_randr.is_some() {
        conn.randr_select_input(raiz, randr::NotifyMask::SCREEN_CHANGE)
            .map_err(sistema)?;
    }
    conn.flush().map_err(sistema)?;
    Ok(Captura {
        conn,
        raiz,
        region,
        damage,
        monitores_randr: version_randr.is_some_and(soporta_monitores),
    })
}

/// Monitores en el mismo orden que usa `geometria_monitor` (el principal primero). Sin
/// RandR 1.5, una sola entrada con la pantalla completa.
pub fn listar() -> Result<Vec<fastvnc_protocolo::InfoMonitor>, String> {
    let (conn, pantalla) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let raiz = conn
        .setup()
        .roots
        .get(pantalla)
        .ok_or("pantalla X no encontrada")?
        .root;
    let version = conn
        .randr_query_version(1, 5)
        .map_err(|e| e.to_string())?
        .reply()
        .ok()
        .map(|v| (v.major_version, v.minor_version));
    let a_u16 = |v: u16| v.min(DIMENSION_MAXIMA);
    if !version.is_some_and(soporta_monitores) {
        let g = conn
            .get_geometry(raiz)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        return Ok(vec![info_monitor(
            "Pantalla",
            a_u16(g.width),
            a_u16(g.height),
            true,
        )]);
    }
    let mut monitores = conn
        .randr_get_monitors(raiz, true)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?
        .monitors;
    monitores.sort_by_key(|m| !m.primary);
    Ok(monitores
        .into_iter()
        .take(fastvnc_protocolo::MONITORES_MAXIMO)
        .enumerate()
        .filter(|(_, m)| m.width > 0 && m.height > 0)
        .map(|(i, m)| {
            let nombre = conn
                .get_atom_name(m.name)
                .ok()
                .and_then(|c| c.reply().ok())
                .map(|r| String::from_utf8_lossy(&r.name).into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Monitor {}", i + 1));
            info_monitor(&nombre, a_u16(m.width), a_u16(m.height), m.primary)
        })
        .collect())
}

/// GetMonitors existe desde RandR 1.5.
fn soporta_monitores((mayor, menor): (u32, u32)) -> bool {
    mayor > 1 || (mayor == 1 && menor >= 5)
}

/// Solo BGRX: profundidad 24, 32 bits por píxel, orden LSB y canales de 8 bits.
fn formato_compatible(
    lsb: bool,
    profundidad: u8,
    bpp: Option<u8>,
    mascaras: Option<(u32, u32, u32)>,
) -> bool {
    lsb && profundidad == 24
        && bpp == Some(32)
        && mascaras == Some((0x00FF_0000, 0x0000_FF00, 0x0000_00FF))
}

/// Monitor de RandR (el principal primero) o, sin RandR, la pantalla completa.
fn geometria_monitor(cap: &Captura, monitor: u32) -> Result<Geometria, ErrorFuente> {
    // Tamaño actual de la raíz: el del setup de la conexión no cambia con RandR.
    let pantalla_completa = || -> Result<Geometria, ErrorFuente> {
        let raiz = cap
            .conn
            .get_geometry(cap.raiz)
            .map_err(sistema)?
            .reply()
            .map_err(sistema)?;
        Ok(Geometria {
            x: 0,
            y: 0,
            ancho: raiz.width,
            alto: raiz.height,
        })
    };
    let g = if cap.monitores_randr {
        let mut monitores = cap
            .conn
            .randr_get_monitors(cap.raiz, true)
            .map_err(sistema)?
            .reply()
            .map_err(sistema)?
            .monitors;
        monitores.sort_by_key(|m| !m.primary);
        match monitores.get(monitor as usize) {
            Some(m) => Geometria {
                x: m.x,
                y: m.y,
                ancho: m.width,
                alto: m.height,
            },
            None if monitor == 0 => pantalla_completa()?,
            None => {
                return Err(sistema(format!(
                    "no existe el monitor {monitor} (hay {})",
                    monitores.len()
                )));
            }
        }
    } else if monitor == 0 {
        pantalla_completa()?
    } else {
        return Err(sistema(format!(
            "el monitor {monitor} necesita RandR 1.5; este servidor X solo permite el 0"
        )));
    };
    if g.ancho == 0 || g.alto == 0 || g.ancho > DIMENSION_MAXIMA || g.alto > DIMENSION_MAXIMA {
        return Err(sistema(format!(
            "tamaño de pantalla no válido: {}x{}",
            g.ancho, g.alto
        )));
    }
    Ok(g)
}

fn completo(g: &Geometria) -> Rectangle {
    Rectangle {
        x: g.x,
        y: g.y,
        width: g.ancho,
        height: g.alto,
    }
}

/// Rectángulos dañados desde la última lectura, recortados al monitor capturado.
fn region_danada(cap: &Captura, g: &Geometria) -> Result<Vec<Rectangle>, ErrorFuente> {
    cap.conn
        .damage_subtract(cap.damage, x11rb::NONE, cap.region)
        .map_err(sistema)?;
    let rects = cap
        .conn
        .xfixes_fetch_region(cap.region)
        .map_err(sistema)?
        .reply()
        .map_err(sistema)?
        .rectangles;
    Ok(recortar(&rects, g))
}

/// Intersección con el monitor; muchos rectángulos se unen en su contorno.
fn recortar(rects: &[Rectangle], g: &Geometria) -> Vec<Rectangle> {
    let (gx0, gy0) = (g.x as i32, g.y as i32);
    let (gx1, gy1) = (gx0 + g.ancho as i32, gy0 + g.alto as i32);
    let mut dentro: Vec<(i32, i32, i32, i32)> = rects
        .iter()
        .filter_map(|r| {
            let x0 = (r.x as i32).max(gx0);
            let y0 = (r.y as i32).max(gy0);
            let x1 = (r.x as i32 + r.width as i32).min(gx1);
            let y1 = (r.y as i32 + r.height as i32).min(gy1);
            (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
        })
        .collect();
    if dentro.len() > RECTANGULOS_MAXIMOS {
        let contorno = dentro.iter().fold(
            (i32::MAX, i32::MAX, i32::MIN, i32::MIN),
            |(a, b, c, d), &(x0, y0, x1, y1)| (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        );
        dentro = vec![contorno];
    }
    dentro
        .into_iter()
        .map(|(x0, y0, x1, y1)| Rectangle {
            x: x0 as i16,
            y: y0 as i16,
            width: (x1 - x0) as u16,
            height: (y1 - y0) as u16,
        })
        .collect()
}

/// Lee los rectángulos (coordenadas de la raíz) y los copia al framebuffer.
/// Devuelve si alguno cambió respecto de lo que ya había.
fn leer(
    cap: &Captura,
    g: &Geometria,
    rects: &[Rectangle],
    framebuffer: &Mutex<Framebuffer>,
) -> Result<bool, ErrorFuente> {
    let mut cambio = false;
    for r in rects {
        let imagen = cap
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                cap.raiz,
                r.x,
                r.y,
                r.width,
                r.height,
                !0,
            )
            .map_err(sistema)?
            .reply()
            .map_err(sistema)?;
        let esperado = r.width as usize * r.height as usize * 4;
        if imagen.data.len() != esperado {
            return Err(sistema(format!(
                "GetImage devolvió {} bytes, se esperaban {esperado}",
                imagen.data.len()
            )));
        }
        let (x, y) = ((r.x - g.x) as u16, (r.y - g.y) as u16);
        let mut fb = framebuffer
            .lock()
            .map_err(|_| sistema("framebuffer envenenado"))?;
        if !region_igual(&fb, x, y, r.width, r.height, &imagen.data) {
            fb.aplicar_region(x, y, r.width, r.height, &imagen.data)
                .map_err(sistema)?;
            cambio = true;
        }
    }
    Ok(cambio)
}

fn region_igual(fb: &Framebuffer, x: u16, y: u16, ancho: u16, alto: u16, datos: &[u8]) -> bool {
    let (fw, w) = (fb.ancho as usize, ancho as usize);
    if x as usize + w > fw || y as usize + alto as usize > fb.alto as usize {
        return false;
    }
    (0..alto as usize).all(|fila| {
        let inicio = ((y as usize + fila) * fw + x as usize) * 4;
        fb.datos[inicio..inicio + w * 4] == datos[fila * w * 4..(fila + 1) * w * 4]
    })
}

/// Envía la forma del cursor si cambió (XFIXES numera cada forma con un serial).
fn enviar_cursor(cap: &Captura, tx: &mpsc::Sender<EventoFuente>, ultimo: &mut Option<u32>) {
    let imagen = match cap.conn.xfixes_get_cursor_image().map(|c| c.reply()) {
        Ok(Ok(i)) => i,
        _ => return,
    };
    if *ultimo == Some(imagen.cursor_serial) {
        return;
    }
    *ultimo = Some(imagen.cursor_serial);
    if let Some(forma) = cursor::convertir(
        imagen.width,
        imagen.height,
        imagen.xhot,
        imagen.yhot,
        &imagen.cursor_image,
    ) {
        let _ = tx.blocking_send(EventoFuente::Cursor(forma));
    }
}

fn nombre_equipo() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Linux".into())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// `Rectangle` no implementa `PartialEq`: se compara como tupla.
    fn tuplas(rects: Vec<Rectangle>) -> Vec<(i16, i16, u16, u16)> {
        rects
            .iter()
            .map(|r| (r.x, r.y, r.width, r.height))
            .collect()
    }

    fn r(x: i16, y: i16, w: u16, h: u16) -> Rectangle {
        Rectangle {
            x,
            y,
            width: w,
            height: h,
        }
    }

    const G: Geometria = Geometria {
        x: 100,
        y: 0,
        ancho: 200,
        alto: 100,
    };

    #[test]
    fn recorta_al_monitor_y_descarta_lo_de_afuera() {
        let rects = [r(50, 10, 100, 20), r(0, 0, 50, 50), r(250, 90, 100, 100)];
        assert_eq!(
            tuplas(recortar(&rects, &G)),
            vec![(100, 10, 50, 20), (250, 90, 50, 10)]
        );
    }

    #[test]
    fn muchos_rectangulos_se_unen_en_el_contorno() {
        let rects: Vec<_> = (0..70).map(|i| r(100 + i, i, 1, 1)).collect();
        assert_eq!(tuplas(recortar(&rects, &G)), vec![(100, 0, 70, 70)]);
    }

    #[test]
    fn compara_regiones_del_framebuffer() {
        let mut fb = Framebuffer::nuevo(4, 2);
        let datos = [7u8; 2 * 2 * 4];
        assert!(!region_igual(&fb, 1, 0, 2, 2, &datos));
        fb.aplicar_region(1, 0, 2, 2, &datos)
            .expect("dentro de la imagen");
        assert!(region_igual(&fb, 1, 0, 2, 2, &datos));
        assert!(!region_igual(&fb, 3, 0, 2, 2, &datos));
    }

    #[test]
    fn randr_monitores_desde_1_5() {
        assert!(!soporta_monitores((1, 4)));
        assert!(!soporta_monitores((1, 2)));
        assert!(soporta_monitores((1, 5)));
        assert!(soporta_monitores((1, 6)));
        assert!(soporta_monitores((2, 0)));
    }

    #[test]
    fn solo_acepta_bgrx_de_24_bits() {
        let rgb = Some((0x00FF_0000, 0x0000_FF00, 0x0000_00FF));
        assert!(formato_compatible(true, 24, Some(32), rgb));
        // 30 bits (10 por canal) en 32 bpp.
        let rgb30 = Some((0x3FF0_0000, 0x000F_FC00, 0x0000_03FF));
        assert!(!formato_compatible(true, 30, Some(32), rgb30));
        // Canales invertidos (RGBX), orden de bytes MSB y 24 bpp empaquetado.
        assert!(!formato_compatible(
            true,
            24,
            Some(32),
            Some((0xFF, 0xFF00, 0xFF_0000))
        ));
        assert!(!formato_compatible(false, 24, Some(32), rgb));
        assert!(!formato_compatible(true, 24, Some(24), rgb));
        assert!(!formato_compatible(true, 24, None, rgb));
    }
}
