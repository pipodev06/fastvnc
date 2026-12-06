//! Teclado y mouse del visor inyectados con XTEST.
//!
//! Las teclas van como keycodes (scancode → evdev + 8): X aplica la distribución de
//! teclado del usuario, igual que con un teclado físico.

use super::Geometria;
use super::teclado::keycode_x;
use crate::fuentes::{EntradaFuente, ErrorFuente, local};
use fastvnc_protocolo::{Mouse, botones};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

// Botones de X: 1 izquierdo, 2 central, 3 derecho; la rueda son clics en 4–7.
const RUEDA_ARRIBA: u8 = 4;
const RUEDA_ABAJO: u8 = 5;
const RUEDA_IZQUIERDA: u8 = 6;
const RUEDA_DERECHA: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accion {
    Mover(i16, i16),
    Boton(u8, bool),
}

/// Conexión X para la entrada, con XTEST comprobado.
pub struct ConexionEntrada {
    conn: RustConnection,
    raiz: Window,
}

pub fn abrir() -> Result<ConexionEntrada, ErrorFuente> {
    let sistema = |m: String| ErrorFuente::Sistema(m);
    let (conn, pantalla) = x11rb::connect(None).map_err(|e| {
        sistema(format!(
            "no se pudo abrir el servidor X para la entrada ({e})"
        ))
    })?;
    let raiz = conn
        .setup()
        .roots
        .get(pantalla)
        .map(|s| s.root)
        .ok_or_else(|| sistema(format!("pantalla X {pantalla} inexistente")))?;
    conn.xtest_get_version(2, 2)
        .map_err(|e| e.to_string())
        .and_then(|c| c.reply().map_err(|e| e.to_string()))
        .map_err(|e| {
            sistema(format!(
                "el servidor X no tiene la extensión XTEST ({e}): no habría teclado ni mouse"
            ))
        })?;
    Ok(ConexionEntrada { conn, raiz })
}

/// Al terminar (conexión X perdida) suelta `rx`: la sesión lo detecta al enviar.
pub fn ejecutar(
    ConexionEntrada { conn, raiz }: ConexionEntrada,
    mut rx: mpsc::Receiver<EntradaFuente>,
    geometria: Arc<Mutex<Geometria>>,
) {
    let mut presionadas: HashSet<u8> = HashSet::new();
    let mut botones_previos = 0u8;
    while let Some(entrada) = rx.blocking_recv() {
        let resultado = match entrada {
            EntradaFuente::Tecla(t) => {
                let Some(codigo) = keycode_x(t.scancode) else {
                    tracing::debug!("scancode no soportado: {:#06x}", t.scancode);
                    continue;
                };
                if t.presionada {
                    presionadas.insert(codigo);
                } else {
                    presionadas.remove(&codigo);
                }
                tecla(&conn, raiz, codigo, t.presionada)
            }
            EntradaFuente::Mouse(m) => {
                let Ok(g) = geometria.lock().map(|g| *g) else {
                    continue;
                };
                let acciones = acciones_mouse(&m, botones_previos, &g);
                botones_previos = m.botones;
                acciones
                    .into_iter()
                    .try_for_each(|a| aplicar(&conn, raiz, a))
            }
            EntradaFuente::SoltarTodo => {
                let teclas: Vec<u8> = presionadas.drain().collect();
                let r = teclas
                    .into_iter()
                    .try_for_each(|c| tecla(&conn, raiz, c, false))
                    .and_then(|()| {
                        botones_cambiados(botones_previos, 0)
                            .into_iter()
                            .try_for_each(|a| aplicar(&conn, raiz, a))
                    });
                botones_previos = 0;
                r
            }
        };
        if let Err(e) = resultado.and_then(|()| conn.flush().map_err(|e| e.to_string())) {
            tracing::warn!("se perdió la conexión X de entrada: {e}");
            return;
        }
    }
}

fn tecla(conn: &RustConnection, raiz: Window, codigo: u8, presionada: bool) -> Result<(), String> {
    let tipo = if presionada {
        KEY_PRESS_EVENT
    } else {
        KEY_RELEASE_EVENT
    };
    conn.xtest_fake_input(tipo, codigo, 0, raiz, 0, 0, 0)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn aplicar(conn: &RustConnection, raiz: Window, accion: Accion) -> Result<(), String> {
    let r = match accion {
        Accion::Mover(x, y) => conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, raiz, x, y, 0),
        Accion::Boton(b, presionado) => {
            let tipo = if presionado {
                BUTTON_PRESS_EVENT
            } else {
                BUTTON_RELEASE_EVENT
            };
            conn.xtest_fake_input(tipo, b, 0, raiz, 0, 0, 0)
        }
    };
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Mover a la posición (dentro del monitor capturado), botones que cambiaron y rueda.
fn acciones_mouse(m: &Mouse, previos: u8, g: &Geometria) -> Vec<Accion> {
    let x =
        g.x.saturating_add(m.x.min(g.ancho.saturating_sub(1)) as i16);
    let y = g.y.saturating_add(m.y.min(g.alto.saturating_sub(1)) as i16);
    let mut acciones = vec![Accion::Mover(x, y)];
    acciones.extend(botones_cambiados(previos, m.botones));
    let pasos = |n: i8, positivo: u8, negativo: u8| {
        let b = if n > 0 { positivo } else { negativo };
        (0..n.unsigned_abs()).flat_map(move |_| [Accion::Boton(b, true), Accion::Boton(b, false)])
    };
    acciones.extend(pasos(m.rueda_vertical, RUEDA_ARRIBA, RUEDA_ABAJO));
    acciones.extend(pasos(m.rueda_horizontal, RUEDA_DERECHA, RUEDA_IZQUIERDA));
    acciones
}

fn botones_cambiados(previos: u8, actuales: u8) -> Vec<Accion> {
    local::botones_cambiados(previos, actuales)
        .map(|(bit, presionado)| {
            let boton = match bit {
                botones::IZQUIERDO => 1,
                botones::CENTRAL => 2,
                _ => 3,
            };
            Accion::Boton(boton, presionado)
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn mouse(x: u16, y: u16, botones: u8, v: i8, h: i8) -> Mouse {
        Mouse {
            x,
            y,
            botones,
            rueda_vertical: v,
            rueda_horizontal: h,
        }
    }

    const G: Geometria = Geometria {
        x: 1920,
        y: 0,
        ancho: 1280,
        alto: 720,
    };

    #[test]
    fn mueve_dentro_del_monitor_y_recorta() {
        assert_eq!(
            acciones_mouse(&mouse(10, 20, 0, 0, 0), 0, &G),
            vec![Accion::Mover(1930, 20)]
        );
        assert_eq!(
            acciones_mouse(&mouse(5000, 5000, 0, 0, 0), 0, &G),
            vec![Accion::Mover(1920 + 1279, 719)]
        );
    }

    #[test]
    fn solo_envia_los_botones_que_cambian() {
        let a = acciones_mouse(&mouse(0, 0, botones::IZQUIERDO, 0, 0), 0, &G);
        assert_eq!(a[1..], [Accion::Boton(1, true)]);
        let a = acciones_mouse(&mouse(0, 0, botones::DERECHO, 0, 0), botones::IZQUIERDO, &G);
        assert_eq!(a[1..], [Accion::Boton(1, false), Accion::Boton(3, true)]);
    }

    #[test]
    fn rueda_en_clics_de_los_botones_cuatro_a_siete() {
        let a = acciones_mouse(&mouse(0, 0, 0, -2, 1), 0, &G);
        assert_eq!(
            a[1..],
            [
                Accion::Boton(5, true),
                Accion::Boton(5, false),
                Accion::Boton(5, true),
                Accion::Boton(5, false),
                Accion::Boton(7, true),
                Accion::Boton(7, false),
            ]
        );
    }
}
