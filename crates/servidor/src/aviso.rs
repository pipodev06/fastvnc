//! Aviso en el equipo controlado (ADR-025): quien esté frente a la pantalla debe saber que
//! alguien la controla.
//!
//! - Windows: ícono en la bandeja mientras dura la sesión, con notificación al entrar y al
//!   salir.
//! - Linux X11: notificación del escritorio (`notify-send`) al entrar y al salir.
//! - VM leída por VNC: el servidor corre en el host y no puede avisar dentro de la VM; solo
//!   queda el registro de accesos.

use crate::config::{ConfigFuente, Configuracion};
use std::net::IpAddr;

/// Dura lo que dura la sesión: al soltarse avisa que terminó.
pub struct Aviso {
    #[cfg(windows)]
    bandeja: windows_bandeja::Bandeja,
    #[cfg(target_os = "linux")]
    origen: String,
}

/// ¿Puede avisar en el equipo controlado con esta configuración?
pub fn disponible(config: &Configuracion) -> bool {
    matches!(config.fuente, ConfigFuente::Pantalla { .. })
        && cfg!(any(windows, target_os = "linux"))
}

pub fn iniciar(config: &Configuracion, ip: IpAddr, visor: &str) -> Option<Aviso> {
    if !disponible(config) {
        return None;
    }
    let origen = origen(ip, visor);
    #[cfg(windows)]
    {
        windows_bandeja::Bandeja::mostrar(&origen).map(|bandeja| Aviso { bandeja })
    }
    #[cfg(target_os = "linux")]
    {
        notificar(
            "Alguien controla este equipo",
            &format!("Sesión FastVNC desde {origen}."),
        );
        Some(Aviso { origen })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = origen;
        None
    }
}

impl Aviso {
    /// Avisa en el equipo controlado que llegó un archivo (nombre con que quedó guardado).
    pub fn archivo_recibido(&self, nombre: &str) {
        let nombre: String = nombre
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        #[cfg(windows)]
        self.bandeja.avisar_archivo(&nombre);
        #[cfg(target_os = "linux")]
        notificar(
            "Archivo recibido",
            &format!("{} envió «{nombre}» a Descargas/FastVNC.", self.origen),
        );
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = nombre;
    }
}

impl Drop for Aviso {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.bandeja.cerrar();
        #[cfg(target_os = "linux")]
        notificar(
            "Sesión remota terminada",
            &format!("{} ya no controla este equipo.", self.origen),
        );
    }
}

/// «192.168.1.5 (FastVNC Visor · PC-SALA)», sin caracteres de control.
fn origen(ip: IpAddr, visor: &str) -> String {
    let visor: String = visor.chars().filter(|c| !c.is_control()).take(64).collect();
    let visor = visor.trim();
    if visor.is_empty() {
        ip.to_string()
    } else {
        format!("{ip} ({visor})")
    }
}

#[cfg(target_os = "linux")]
fn notificar(titulo: &str, cuerpo: &str) {
    // Si notify-send no está instalado o no hay sesión gráfica, solo queda el registro.
    let resultado = std::process::Command::new("notify-send")
        .args(["--app-name=FastVNC", "--urgency=normal", titulo, cuerpo])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match resultado {
        // Se espera en otro hilo para no dejar procesos zombis.
        Ok(mut hijo) => {
            std::thread::spawn(move || {
                let _ = hijo.wait();
            });
        }
        Err(e) => tracing::info!("aviso en el escritorio no disponible (notify-send): {e}"),
    }
}

#[cfg(windows)]
mod windows_bandeja {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        HWND_MESSAGE, IDI_WARNING, LoadIconW, MSG, PostThreadMessageW, RegisterClassW,
        TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WNDCLASSW,
    };
    use windows::core::{PCWSTR, w};

    /// Mensaje al hilo de la bandeja para que avise el final y quite el ícono.
    const WM_TERMINAR: u32 = WM_APP + 1;
    /// Mensaje al hilo de la bandeja: llegó un archivo. `LPARAM` es un `Box<String>`.
    const WM_ARCHIVO: u32 = WM_APP + 2;
    /// Tiempo que queda visible el aviso de fin antes de quitar el ícono.
    const ESPERA_FIN: std::time::Duration = std::time::Duration::from_secs(5);

    pub struct Bandeja {
        hilo: u32,
        tarea: Option<std::thread::JoinHandle<()>>,
    }

    impl Bandeja {
        /// Muestra el ícono y la notificación de inicio en un hilo con su propio bucle de
        /// mensajes. `None` si no hay escritorio (por ejemplo, un servicio en la sesión 0).
        pub fn mostrar(origen: &str) -> Option<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<Option<u32>>();
            let origen = origen.to_string();
            let tarea = std::thread::Builder::new()
                .name("fastvnc-aviso".into())
                .spawn(move || hilo_bandeja(&origen, &tx))
                .ok()?;
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(Some(hilo)) => Some(Self {
                    hilo,
                    tarea: Some(tarea),
                }),
                _ => {
                    tracing::info!("aviso en la bandeja no disponible");
                    None
                }
            }
        }

        pub fn avisar_archivo(&self, nombre: &str) {
            let caja = Box::into_raw(Box::new(nombre.to_string()));
            // SAFETY: el hilo de la bandeja recupera la caja; si el mensaje no se encoló,
            // se recupera aquí para no perder memoria.
            unsafe {
                if PostThreadMessageW(self.hilo, WM_ARCHIVO, WPARAM(0), LPARAM(caja as isize))
                    .is_err()
                {
                    drop(Box::from_raw(caja));
                }
            }
        }

        pub fn cerrar(&mut self) {
            // SAFETY: solo envía un mensaje a la cola del hilo de la bandeja.
            let _ = unsafe { PostThreadMessageW(self.hilo, WM_TERMINAR, WPARAM(0), LPARAM(0)) };
            // No se espera al hilo: muestra el aviso de fin unos segundos y termina solo.
            drop(self.tarea.take());
        }
    }

    unsafe extern "system" fn procedimiento(
        ventana: HWND,
        mensaje: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> LRESULT {
        // SAFETY: procedimiento por defecto de Windows con los mismos argumentos.
        unsafe { DefWindowProcW(ventana, mensaje, w, l) }
    }

    fn copiar(destino: &mut [u16], texto: &str) {
        let utf16: Vec<u16> = texto.encode_utf16().take(destino.len() - 1).collect();
        destino[..utf16.len()].copy_from_slice(&utf16);
        destino[utf16.len()] = 0;
    }

    fn hilo_bandeja(origen: &str, listo: &std::sync::mpsc::Sender<Option<u32>>) {
        // SAFETY: llamadas Win32 en este hilo; la ventana y el ícono se crean y destruyen aquí.
        unsafe {
            let Ok(modulo) = GetModuleHandleW(None) else {
                let _ = listo.send(None);
                return;
            };
            let clase = w!("FastVNCAviso");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedimiento),
                hInstance: modulo.into(),
                lpszClassName: clase,
                ..Default::default()
            };
            // Si la clase ya existe (segunda sesión), RegisterClassW falla y se reutiliza.
            RegisterClassW(&wc);
            let Ok(ventana) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                clase,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(modulo.into()),
                None,
            ) else {
                let _ = listo.send(None);
                return;
            };

            let mut datos = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: ventana,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
                hIcon: LoadIconW(None, IDI_WARNING).unwrap_or_default(),
                dwInfoFlags: NIIF_WARNING,
                ..Default::default()
            };
            copiar(
                &mut datos.szTip,
                &format!("FastVNC: controlado desde {origen}"),
            );
            copiar(&mut datos.szInfoTitle, "Alguien controla este equipo");
            copiar(
                &mut datos.szInfo,
                &format!("Sesión FastVNC desde {origen}."),
            );
            if !Shell_NotifyIconW(NIM_ADD, &datos).as_bool() {
                let _ = DestroyWindow(ventana);
                let _ = listo.send(None);
                return;
            }
            let _ = listo.send(Some(GetCurrentThreadId()));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TERMINAR {
                    break;
                }
                if msg.message == WM_ARCHIVO {
                    // SAFETY: `avisar_archivo` envió un `Box<String>` propio en LPARAM.
                    let nombre = *Box::from_raw(msg.lParam.0 as *mut String);
                    let mut aviso = datos;
                    aviso.uFlags = NIF_INFO;
                    aviso.dwInfoFlags = NIIF_INFO;
                    copiar(&mut aviso.szInfoTitle, "Archivo recibido");
                    copiar(
                        &mut aviso.szInfo,
                        &format!("{origen} envió «{nombre}» a Descargas\\FastVNC."),
                    );
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &aviso);
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            datos.uFlags = NIF_INFO | NIF_TIP;
            datos.dwInfoFlags = NIIF_INFO;
            copiar(&mut datos.szTip, "FastVNC: sesión terminada");
            copiar(&mut datos.szInfoTitle, "Sesión remota terminada");
            copiar(
                &mut datos.szInfo,
                &format!("{origen} ya no controla este equipo."),
            );
            let _ = Shell_NotifyIconW(NIM_MODIFY, &datos);
            std::thread::sleep(ESPERA_FIN);
            let _ = Shell_NotifyIconW(NIM_DELETE, &datos);
            let _ = DestroyWindow(ventana);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn origen_legible_y_limpio() {
        let ip: IpAddr = "192.168.1.5".parse().unwrap();
        assert_eq!(origen(ip, "FastVNC Visor"), "192.168.1.5 (FastVNC Visor)");
        assert_eq!(origen(ip, "\n\t"), "192.168.1.5");
        assert_eq!(origen(ip, "a\nb"), "192.168.1.5 (ab)");
    }
}
