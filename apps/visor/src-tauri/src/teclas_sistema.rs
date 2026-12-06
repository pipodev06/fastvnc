//! Captura de atajos que Windows procesa antes que la WebView (tecla Windows, Alt+Tab,
//! Alt+Esc, Ctrl+Esc, Alt+F4, Alt+Espacio) con un hook de teclado de bajo nivel.
//!
//! Solo actúa cuando la captura está activada (pantalla completa) y la ventana del visor
//! tiene el foco. Las teclas capturadas se envían a la sesión directamente desde aquí;
//! el resto sigue su camino normal hacia la WebView. Ctrl+Alt+Supr no se puede capturar
//! (lo reserva Windows): la UI tiene un botón para enviarlo.

use crate::sesion::Comando;
use fastvnc_protocolo::{Mensaje, Tecla};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use tokio::sync::mpsc;

static ACTIVA: AtomicBool = AtomicBool::new(false);
static VENTANA: AtomicIsize = AtomicIsize::new(0);
static DESTINO: Mutex<Option<mpsc::Sender<Comando>>> = Mutex::new(None);

/// Sesión a la que van las teclas capturadas (`None` al cerrarla).
pub fn fijar_destino(destino: Option<mpsc::Sender<Comando>>) {
    if let Ok(mut d) = DESTINO.lock() {
        *d = destino;
    }
}

pub fn activar(activa: bool) {
    ACTIVA.store(activa, Ordering::SeqCst);
}

fn enviar(scancode: u16, presionada: bool) {
    if let Ok(d) = DESTINO.lock()
        && let Some(tx) = d.as_ref()
    {
        let _ = tx.try_send(Comando::Mensaje(Mensaje::Tecla(Tecla {
            scancode,
            presionada,
        })));
    }
}

#[cfg(windows)]
mod windows {
    #![allow(unsafe_code)]

    use super::{ACTIVA, VENTANA, enviar};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_F4, VK_LWIN, VK_MENU, VK_RWIN, VK_SPACE, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HC_ACTION,
        KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, MSG, SetWindowsHookExW, TranslateMessage,
        WH_KEYBOARD_LL, WM_KEYUP, WM_SYSKEYUP,
    };

    /// Teclas cuya pulsación se capturó: su liberación también se captura.
    static CAPTURADAS: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];

    fn presionada(vk: u16) -> bool {
        // SAFETY: función de consulta sin efectos secundarios.
        (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
    }

    fn es_atajo_del_sistema(vk: u16) -> bool {
        let alt = presionada(VK_MENU);
        let ctrl = presionada(VK_CONTROL);
        match vk {
            VK_LWIN | VK_RWIN => true,
            VK_TAB | VK_F4 | VK_SPACE => alt,
            VK_ESCAPE => alt || ctrl,
            _ => false,
        }
    }

    unsafe extern "system" fn procesar(codigo: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        // SAFETY: con HC_ACTION, lparam apunta a un KBDLLHOOKSTRUCT válido durante la llamada.
        unsafe {
            if codigo == HC_ACTION as i32 && ACTIVA.load(Ordering::SeqCst) {
                let k = &*(lparam as *const KBDLLHOOKSTRUCT);
                let propia = GetForegroundWindow() as isize == VENTANA.load(Ordering::SeqCst);
                let inyectada = k.flags & LLKHF_INJECTED != 0;
                let vk = (k.vkCode & 0xFF) as u16;
                let soltada = wparam as u32 == WM_KEYUP || wparam as u32 == WM_SYSKEYUP;
                let marcada = &CAPTURADAS[vk as usize];
                let capturar = if soltada {
                    marcada.swap(false, Ordering::SeqCst)
                } else {
                    propia
                        && !inyectada
                        && (marcada.load(Ordering::SeqCst) || es_atajo_del_sistema(vk))
                };
                if capturar {
                    if !soltada {
                        marcada.store(true, Ordering::SeqCst);
                    }
                    let extendida = if k.flags & LLKHF_EXTENDED != 0 {
                        0xE000
                    } else {
                        0
                    };
                    enviar(extendida | (k.scanCode & 0xFF) as u16, !soltada);
                    return 1;
                }
            }
            CallNextHookEx(std::ptr::null_mut(), codigo, wparam, lparam)
        }
    }

    /// Instala el hook en un hilo propio con su bucle de mensajes (requisito de Windows).
    pub fn instalar(ventana: isize) {
        VENTANA.store(ventana, Ordering::SeqCst);
        let resultado = std::thread::Builder::new()
            .name("fastvnc-teclas-sistema".into())
            .spawn(|| {
                // SAFETY: llamadas Win32 documentadas; el hook vive lo que dure el hilo.
                unsafe {
                    let modulo = GetModuleHandleW(std::ptr::null());
                    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(procesar), modulo, 0);
                    if hook.is_null() {
                        eprintln!("FastVNC: no se pudo instalar el hook de teclado");
                        return;
                    }
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            });
        if let Err(e) = resultado {
            eprintln!("FastVNC: no se pudo crear el hilo del hook de teclado: {e}");
        }
    }
}

#[cfg(windows)]
pub use windows::instalar;

#[cfg(not(windows))]
pub fn instalar(_ventana: isize) {}
