//! Teclado y mouse del visor inyectados con `SendInput`.
//!
//! Las teclas van como scancodes: Windows aplica la distribución de teclado del equipo,
//! igual que con un teclado físico. Windows no permite inyectar Ctrl+Alt+Supr ni escribir
//! en ventanas de programas que corren como administrador si el servidor no lo es.

#![allow(unsafe_code)]

use super::Geometria;
use crate::fuentes::{EntradaFuente, local};
use fastvnc_protocolo::{Mouse, botones};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Un paso de rueda en Windows.
const PASO_RUEDA: i32 = 120;

pub async fn ejecutar(mut rx: mpsc::Receiver<EntradaFuente>, geometria: Arc<Mutex<Geometria>>) {
    let mut presionadas: HashSet<u16> = HashSet::new();
    let mut botones_previos = 0u8;
    while let Some(entrada) = rx.recv().await {
        let eventos = match entrada {
            EntradaFuente::Tecla(t) => {
                let Some(ev) = tecla(t.scancode, t.presionada) else {
                    tracing::debug!("scancode no soportado: {:#06x}", t.scancode);
                    continue;
                };
                if t.presionada {
                    presionadas.insert(t.scancode);
                } else {
                    presionadas.remove(&t.scancode);
                }
                vec![ev]
            }
            EntradaFuente::Mouse(m) => {
                let Ok(g) = geometria.lock().map(|g| *g) else {
                    continue;
                };
                let eventos = mouse(&m, botones_previos, &g, escritorio_virtual());
                botones_previos = m.botones;
                eventos
            }
            EntradaFuente::SoltarTodo => {
                let mut eventos: Vec<INPUT> = presionadas
                    .drain()
                    .filter_map(|sc| tecla(sc, false))
                    .collect();
                eventos.extend(botones_cambiados(botones_previos, 0));
                botones_previos = 0;
                eventos
            }
        };
        enviar(&eventos);
    }
}

fn enviar(eventos: &[INPUT]) {
    if eventos.is_empty() {
        return;
    }
    // SAFETY: `eventos` es un slice válido de INPUT inicializados y el tamaño es el de INPUT.
    let enviados = unsafe { SendInput(eventos, std::mem::size_of::<INPUT>() as i32) };
    if (enviados as usize) < eventos.len() {
        // Suele pasar si la ventana activa es de un programa elevado (UIPI) o en UAC.
        tracing::debug!(
            "Windows bloqueó {} eventos de entrada",
            eventos.len() - enviados as usize
        );
    }
}

/// Scancode del protocolo (set 1; 0xE0xx para extendidas) a un evento de teclado.
fn tecla(scancode: u16, presionada: bool) -> Option<INPUT> {
    let bajo = scancode & 0xFF;
    if bajo == 0 || bajo >= 0x80 {
        return None;
    }
    let extendida = match scancode >> 8 {
        0 => false,
        0xE0 => true,
        _ => return None,
    };
    // Windows interpreta 0x45 sin E0 como Pausa: Bloq Num va como extendida.
    let extendida = extendida || scancode == 0x45;
    let mut flags = KEYEVENTF_SCANCODE;
    if extendida {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !presionada {
        flags |= KEYEVENTF_KEYUP;
    }
    Some(evento_teclado(bajo, flags))
}

fn evento_teclado(scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn evento_mouse(dx: i32, dy: i32, dato: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: dato as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Rectángulo del escritorio virtual (todos los monitores): x, y, ancho, alto.
fn escritorio_virtual() -> (i32, i32, i32, i32) {
    // SAFETY: GetSystemMetrics no recibe punteros.
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Coordenada del monitor → escala absoluta 0..65535 sobre el escritorio virtual.
fn normalizar(p: u16, origen: i32, tamano: u32, v_origen: i32, v_tamano: i32) -> i32 {
    let local = (p as i32).min(tamano.saturating_sub(1) as i32);
    let global = (origen + local - v_origen) as i64;
    (global * 65535 / (v_tamano as i64 - 1).max(1)) as i32
}

fn mouse(m: &Mouse, previos: u8, g: &Geometria, virtual_: (i32, i32, i32, i32)) -> Vec<INPUT> {
    let (vx, vy, vw, vh) = virtual_;
    let mut eventos = vec![evento_mouse(
        normalizar(m.x, g.x, g.ancho, vx, vw),
        normalizar(m.y, g.y, g.alto, vy, vh),
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )];
    eventos.extend(botones_cambiados(previos, m.botones));
    // Rueda: positivo es hacia arriba y hacia la derecha, igual que en Windows.
    if m.rueda_vertical != 0 {
        eventos.push(evento_mouse(
            0,
            0,
            m.rueda_vertical as i32 * PASO_RUEDA,
            MOUSEEVENTF_WHEEL,
        ));
    }
    if m.rueda_horizontal != 0 {
        eventos.push(evento_mouse(
            0,
            0,
            m.rueda_horizontal as i32 * PASO_RUEDA,
            MOUSEEVENTF_HWHEEL,
        ));
    }
    eventos
}

fn botones_cambiados(previos: u8, actuales: u8) -> Vec<INPUT> {
    local::botones_cambiados(previos, actuales)
        .map(|(bit, presionado)| {
            let flags = match (bit, presionado) {
                (botones::IZQUIERDO, true) => MOUSEEVENTF_LEFTDOWN,
                (botones::IZQUIERDO, false) => MOUSEEVENTF_LEFTUP,
                (botones::CENTRAL, true) => MOUSEEVENTF_MIDDLEDOWN,
                (botones::CENTRAL, false) => MOUSEEVENTF_MIDDLEUP,
                (_, true) => MOUSEEVENTF_RIGHTDOWN,
                (_, false) => MOUSEEVENTF_RIGHTUP,
            };
            evento_mouse(0, 0, 0, flags)
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn flags_teclado(e: &INPUT) -> (u16, u32) {
        // SAFETY: solo se leen eventos de teclado creados por `tecla`.
        unsafe { (e.Anonymous.ki.wScan, e.Anonymous.ki.dwFlags.0) }
    }

    #[test]
    fn teclas_normales_extendidas_y_bloq_num() {
        let s = KEYEVENTF_SCANCODE.0;
        let ext = KEYEVENTF_EXTENDEDKEY.0;
        assert_eq!(flags_teclado(&tecla(0x1e, true).unwrap()), (0x1e, s));
        assert_eq!(
            flags_teclado(&tecla(0x1e, false).unwrap()),
            (0x1e, s | KEYEVENTF_KEYUP.0)
        );
        assert_eq!(
            flags_teclado(&tecla(0xe05b, true).unwrap()),
            (0x5b, s | ext)
        );
        assert_eq!(flags_teclado(&tecla(0x45, true).unwrap()), (0x45, s | ext));
        assert!(tecla(0, true).is_none());
        assert!(tecla(0xe1_1d, true).is_none());
        assert!(tecla(0x80, true).is_none());
    }

    #[test]
    fn mouse_absoluto_en_segundo_monitor() {
        // Escritorio virtual: dos monitores 1920x1080, el capturado a la derecha.
        let g = Geometria {
            x: 1920,
            y: 0,
            ancho: 1920,
            alto: 1080,
        };
        let v = (0, 0, 3840, 1080);
        assert_eq!(normalizar(0, g.x, g.ancho, v.0, v.2), 1920 * 65535 / 3839);
        assert_eq!(
            normalizar(5000, g.x, g.ancho, v.0, v.2),
            65535,
            "se limita al borde"
        );
        assert_eq!(normalizar(1079, g.y, g.alto, v.1, v.3), 65535);
    }

    #[test]
    fn botones_y_rueda() {
        let g = Geometria {
            x: 0,
            y: 0,
            ancho: 100,
            alto: 100,
        };
        let m = Mouse {
            x: 1,
            y: 1,
            botones: botones::DERECHO,
            rueda_vertical: -2,
            rueda_horizontal: 0,
        };
        let ev = mouse(&m, botones::IZQUIERDO, &g, (0, 0, 100, 100));
        // SAFETY: todos son eventos de mouse creados por `mouse`.
        let datos: Vec<(u32, u32)> = ev
            .iter()
            .map(|e| unsafe { (e.Anonymous.mi.dwFlags.0, e.Anonymous.mi.mouseData) })
            .collect();
        assert_eq!(datos.len(), 4);
        assert_eq!(datos[1].0, MOUSEEVENTF_LEFTUP.0);
        assert_eq!(datos[2].0, MOUSEEVENTF_RIGHTDOWN.0);
        assert_eq!(datos[3], (MOUSEEVENTF_WHEEL.0, (-240i32) as u32));
        assert!(botones_cambiados(5, 5).is_empty());
    }
}
