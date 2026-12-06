//! Bucle de captura con DXGI Desktop Duplication.
//!
//! Windows entrega cada cambio del escritorio como una textura en la GPU junto con la
//! lista de zonas modificadas. Se copia la textura a una de lectura (staging) y solo las
//! zonas modificadas pasan al framebuffer. Si el modo de pantalla cambia o aparece el
//! escritorio seguro (UAC, bloqueo), la duplicación se pierde y se vuelve a abrir.

#![allow(unsafe_code)]

use super::Geometria;
use super::cursor::{self, FormaDxgi};
use crate::framebuffer::Framebuffer;
use crate::fuentes::local::{Destino, Listo, info_monitor};
use crate::fuentes::{ErrorFuente, EventoFuente};
use fastvnc_protocolo::DIMENSION_MAXIMA;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
    DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTPUT_DESC, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

/// Espera máxima por un frame nuevo: también marca cada cuánto se revisa si hay que salir.
const ESPERA_FRAME_MS: u32 = 100;
/// Pausa entre intentos de reabrir la duplicación (escritorio seguro, cambio de modo).
const ESPERA_REAPERTURA: Duration = Duration::from_millis(250);

struct Duplicador {
    contexto: ID3D11DeviceContext,
    duplicacion: IDXGIOutputDuplication,
    lectura: ID3D11Texture2D,
    geometria: Geometria,
    // Se mantiene vivo mientras exista la duplicación.
    _dispositivo: ID3D11Device,
}

pub fn ejecutar(
    monitor: u32,
    destino: Destino<Geometria>,
    tx_listo: Listo,
) -> Result<(), ErrorFuente> {
    let mut dup = match abrir(monitor) {
        Ok(d) => d,
        Err(e) => {
            let _ = tx_listo.send(Err(ErrorFuente::Sistema(e)));
            return Ok(());
        }
    };
    destino.aplicar_geometria(&dup.geometria)?;
    let nombre = format!(
        "{} (monitor {monitor}, {}x{})",
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".into()),
        dup.geometria.ancho,
        dup.geometria.alto
    );
    tracing::info!("captura DXGI lista: {nombre}");
    if tx_listo.send(Ok(nombre)).is_err() {
        return Ok(());
    }

    let mut version = 0u64;
    // Tras abrir, el primer frame trae la pantalla completa.
    let mut completo = true;
    // Cambio de resolución que se avisa cuando ya está la primera imagen con el tamaño
    // nuevo: si se avisara antes, la sesión codificaría un keyframe negro.
    let mut resolucion_pendiente: Option<EventoFuente> = None;
    while !destino.version.is_closed() {
        match capturar(&dup, &destino.framebuffer, &destino.eventos, completo) {
            Ok(false) => {}
            Ok(true) => {
                completo = false;
                if let Some(evento) = resolucion_pendiente.take()
                    && destino.eventos.blocking_send(evento).is_err()
                {
                    break;
                }
                version += 1;
                if destino.version.send(version).is_err() {
                    break;
                }
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
            Err(e) => {
                // Cambio de modo, escritorio seguro o GPU reiniciada: se reabre.
                tracing::info!("captura interrumpida ({}); reintentando", e.message());
                drop(dup);
                dup = loop {
                    if destino.version.is_closed() {
                        return Ok(());
                    }
                    match abrir(monitor) {
                        Ok(d) => break d,
                        Err(_) => std::thread::sleep(ESPERA_REAPERTURA),
                    }
                };
                tracing::info!("captura reanudada");
                let anterior = destino.geometria.lock().map(|g| *g).unwrap_or_default();
                destino.aplicar_geometria(&dup.geometria)?;
                let g = dup.geometria;
                if (g.ancho, g.alto) != (anterior.ancho, anterior.alto) {
                    resolucion_pendiente = Some(EventoFuente::Resolucion {
                        ancho: g.ancho as u16,
                        alto: g.alto as u16,
                    });
                }
                completo = true;
            }
        }
    }
    Ok(())
}

/// Monitores en el mismo orden que usa `abrir` (el principal primero).
pub fn listar() -> Result<Vec<fastvnc_protocolo::InfoMonitor>, String> {
    Ok(salidas()?
        .into_iter()
        .filter_map(|(_, _, d)| {
            let r = d.DesktopCoordinates;
            let ancho = u16::try_from(r.right - r.left).ok()?;
            let alto = u16::try_from(r.bottom - r.top).ok()?;
            let largo = d
                .DeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(d.DeviceName.len());
            let nombre = String::from_utf16_lossy(&d.DeviceName[..largo]);
            Some(info_monitor(
                nombre.trim_start_matches(['\\', '.']),
                ancho,
                alto,
                r.left == 0 && r.top == 0,
            ))
        })
        .filter(|m| {
            m.ancho > 0 && m.alto > 0 && m.ancho <= DIMENSION_MAXIMA && m.alto <= DIMENSION_MAXIMA
        })
        .take(fastvnc_protocolo::MONITORES_MAXIMO)
        .collect())
}

/// Salidas conectadas al escritorio: la principal primero, luego en el orden de Windows.
fn salidas() -> Result<Vec<(IDXGIAdapter1, IDXGIOutput1, DXGI_OUTPUT_DESC)>, String> {
    // SAFETY: llamadas COM con interfaces válidas; los errores se propagan.
    unsafe {
        let fabrica: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| format!("crear fábrica DXGI: {e}"))?;
        let mut lista = Vec::new();
        let mut i = 0;
        while let Ok(adaptador) = fabrica.EnumAdapters1(i) {
            let mut j = 0;
            while let Ok(salida) = adaptador.EnumOutputs(j) {
                if let Ok(desc) = salida.GetDesc()
                    && desc.AttachedToDesktop.as_bool()
                    && let Ok(salida1) = salida.cast::<IDXGIOutput1>()
                {
                    lista.push((adaptador.clone(), salida1, desc));
                }
                j += 1;
            }
            i += 1;
        }
        // El monitor principal es el que tiene el origen (0,0) del escritorio.
        lista.sort_by_key(|(_, _, d)| {
            let r = d.DesktopCoordinates;
            !(r.left == 0 && r.top == 0)
        });
        Ok(lista)
    }
}

fn abrir(monitor: u32) -> Result<Duplicador, String> {
    let lista = salidas()?;
    let total = lista.len();
    let Some((adaptador, salida, desc)) = lista.into_iter().nth(monitor as usize) else {
        return Err(format!("no existe el monitor {monitor} (hay {total})"));
    };
    // SAFETY: llamadas COM con interfaces válidas y estructuras inicializadas aquí.
    unsafe {
        let mut dispositivo = None;
        let mut contexto = None;
        D3D11CreateDevice(
            &adaptador,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut dispositivo),
            None,
            Some(&mut contexto),
        )
        .map_err(|e| format!("crear dispositivo D3D11: {e}"))?;
        let (Some(dispositivo), Some(contexto)) = (dispositivo, contexto) else {
            return Err("D3D11 no devolvió dispositivo".into());
        };
        let duplicacion = salida
            .DuplicateOutput(&dispositivo)
            .map_err(|e| format!("duplicar la pantalla: {e}"))?;
        let modo = duplicacion.GetDesc();
        let (ancho, alto) = (modo.ModeDesc.Width, modo.ModeDesc.Height);
        if ancho == 0
            || alto == 0
            || ancho > DIMENSION_MAXIMA as u32
            || alto > DIMENSION_MAXIMA as u32
        {
            return Err(format!("resolución no soportada: {ancho}x{alto}"));
        }
        if modo.Rotation != DXGI_MODE_ROTATION_IDENTITY
            && modo.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
        {
            tracing::warn!("el monitor está girado: la imagen se verá sin girar");
        }
        let descripcion = D3D11_TEXTURE2D_DESC {
            Width: ancho,
            Height: alto,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut lectura = None;
        dispositivo
            .CreateTexture2D(&descripcion, None, Some(&mut lectura))
            .map_err(|e| format!("crear textura de lectura: {e}"))?;
        let lectura = lectura.ok_or("D3D11 no devolvió la textura")?;
        let r = desc.DesktopCoordinates;
        Ok(Duplicador {
            contexto,
            duplicacion,
            lectura,
            geometria: Geometria {
                x: r.left,
                y: r.top,
                ancho,
                alto,
            },
            _dispositivo: dispositivo,
        })
    }
}

/// Espera un frame y lo aplica. `Ok(true)` si cambió la imagen.
fn capturar(
    d: &Duplicador,
    framebuffer: &Mutex<Framebuffer>,
    tx_eventos: &mpsc::Sender<EventoFuente>,
    completo: bool,
) -> windows::core::Result<bool> {
    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
    let mut recurso: Option<IDXGIResource> = None;
    // SAFETY: punteros a variables locales válidas durante la llamada.
    unsafe {
        d.duplicacion
            .AcquireNextFrame(ESPERA_FRAME_MS, &mut info, &mut recurso)?
    };
    let resultado = procesar(d, framebuffer, tx_eventos, completo, &info, recurso);
    // SAFETY: hay un frame adquirido; se libera siempre, falle o no el procesamiento.
    let liberado = unsafe { d.duplicacion.ReleaseFrame() };
    let cambio = resultado?;
    liberado?;
    Ok(cambio)
}

fn procesar(
    d: &Duplicador,
    framebuffer: &Mutex<Framebuffer>,
    tx_eventos: &mpsc::Sender<EventoFuente>,
    completo: bool,
    info: &DXGI_OUTDUPL_FRAME_INFO,
    recurso: Option<IDXGIResource>,
) -> windows::core::Result<bool> {
    if info.PointerShapeBufferSize > 0
        && let Some(forma) = forma_cursor(&d.duplicacion, info.PointerShapeBufferSize)
    {
        let _ = tx_eventos.try_send(EventoFuente::Cursor(forma));
    }
    // LastPresentTime = 0: solo se movió el mouse, la imagen es la misma.
    if info.LastPresentTime == 0 && !completo {
        return Ok(false);
    }
    let Some(recurso) = recurso else {
        return Ok(false);
    };
    let textura: ID3D11Texture2D = recurso.cast()?;
    let g = d.geometria;
    let regiones = if completo {
        None
    } else {
        regiones_cambiadas(&d.duplicacion, info.TotalMetadataBufferSize)
    };
    let regiones = regiones.unwrap_or_else(|| {
        vec![RECT {
            left: 0,
            top: 0,
            right: g.ancho as i32,
            bottom: g.alto as i32,
        }]
    });

    let mut mapa = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: ambas texturas son del mismo dispositivo, tamaño y formato; el mapa se
    // libera con Unmap antes de salir y solo se lee dentro de sus límites (RowPitch × alto).
    unsafe {
        d.contexto.CopyResource(&d.lectura, &textura);
        d.contexto
            .Map(&d.lectura, 0, D3D11_MAP_READ, 0, Some(&mut mapa))?;
        let origen = std::slice::from_raw_parts(
            mapa.pData as *const u8,
            mapa.RowPitch as usize * g.alto as usize,
        );
        let copia = copiar_regiones(framebuffer, origen, mapa.RowPitch as usize, &regiones);
        d.contexto.Unmap(&d.lectura, 0);
        if let Err(e) = copia {
            tracing::warn!("frame descartado: {e}");
            return Ok(false);
        }
    }
    Ok(true)
}

/// Copia las regiones de la imagen mapeada (filas de `paso` bytes) al framebuffer.
fn copiar_regiones(
    framebuffer: &Mutex<Framebuffer>,
    origen: &[u8],
    paso: usize,
    regiones: &[RECT],
) -> Result<(), String> {
    let mut fb = framebuffer
        .lock()
        .map_err(|_| "framebuffer envenenado".to_string())?;
    let (ancho, alto) = (fb.ancho as i32, fb.alto as i32);
    let paso_fb = ancho as usize * 4;
    if paso < paso_fb || origen.len() < paso * (alto as usize).saturating_sub(1) + paso_fb {
        return Err("tamaño de la captura distinto al del framebuffer".into());
    }
    for r in regiones {
        let (x0, x1) = (
            r.left.clamp(0, ancho) as usize,
            r.right.clamp(0, ancho) as usize,
        );
        let (y0, y1) = (
            r.top.clamp(0, alto) as usize,
            r.bottom.clamp(0, alto) as usize,
        );
        if x0 >= x1 {
            continue;
        }
        for y in y0..y1 {
            let (a, b) = (y * paso + x0 * 4, y * paso + x1 * 4);
            let destino = y * paso_fb + x0 * 4;
            fb.datos[destino..destino + (b - a)].copy_from_slice(&origen[a..b]);
        }
    }
    Ok(())
}

/// Zonas a copiar: destinos de los movimientos y rectángulos modificados.
/// `None` si no se pudieron leer (se copia todo).
fn regiones_cambiadas(dup: &IDXGIOutputDuplication, total: u32) -> Option<Vec<RECT>> {
    if total == 0 {
        return None;
    }
    let tam_mov = std::mem::size_of::<DXGI_OUTDUPL_MOVE_RECT>();
    let tam_rect = std::mem::size_of::<RECT>();
    let mut movimientos = vec![DXGI_OUTDUPL_MOVE_RECT::default(); total as usize / tam_mov + 1];
    let mut sucios = vec![RECT::default(); total as usize / tam_rect + 1];
    let (mut req_mov, mut req_rect) = (0u32, 0u32);
    // SAFETY: búferes propios con el tamaño en bytes que se indica.
    unsafe {
        dup.GetFrameMoveRects(
            (movimientos.len() * tam_mov) as u32,
            movimientos.as_mut_ptr(),
            &mut req_mov,
        )
        .ok()?;
        dup.GetFrameDirtyRects(
            (sucios.len() * tam_rect) as u32,
            sucios.as_mut_ptr(),
            &mut req_rect,
        )
        .ok()?;
    }
    movimientos.truncate(req_mov as usize / tam_mov);
    sucios.truncate(req_rect as usize / tam_rect);
    let mut regiones: Vec<RECT> = movimientos.iter().map(|m| m.DestinationRect).collect();
    regiones.extend(sucios);
    Some(regiones)
}

fn forma_cursor(
    dup: &IDXGIOutputDuplication,
    tamano: u32,
) -> Option<fastvnc_protocolo::FormaCursor> {
    // Límite: 256x256 RGBA (más que suficiente; DXGI no entrega cursores mayores).
    if tamano as usize > 256 * 256 * 4 {
        return None;
    }
    let mut datos = vec![0u8; tamano as usize];
    let mut requerido = 0u32;
    let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
    // SAFETY: búfer propio del tamaño indicado.
    unsafe {
        dup.GetFramePointerShape(tamano, datos.as_mut_ptr().cast(), &mut requerido, &mut info)
            .ok()?;
    }
    datos.truncate(requerido as usize);
    cursor::convertir(&FormaDxgi {
        tipo: info.Type,
        ancho: info.Width,
        alto: info.Height,
        paso: info.Pitch,
        punto_x: info.HotSpot.x,
        punto_y: info.HotSpot.y,
        datos: &datos,
    })
}
