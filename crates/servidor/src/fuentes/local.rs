//! Piezas comunes de las fuentes que capturan la pantalla de este equipo (Windows y X11):
//! el arranque (hilo de captura, espera de la primera imagen y entrada), el ajuste del
//! framebuffer a la zona capturada y los botones del mouse que cambiaron.

use super::{EntradaFuente, ErrorFuente, EventoFuente, ManejadorFuente};
use crate::framebuffer::Framebuffer;
use fastvnc_protocolo::botones;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot, watch};

/// Zona del escritorio que se captura (un monitor o la pantalla entera).
pub trait Zona: Copy + Default + Send + 'static {
    /// Ancho y alto de la zona, en píxeles.
    fn tamano(&self) -> (u16, u16);
}

/// Hacia dónde publica el hilo de captura.
pub struct Destino<G> {
    pub framebuffer: Arc<Mutex<Framebuffer>>,
    /// Zona vigente: la lee la entrada para ubicar el mouse.
    pub geometria: Arc<Mutex<G>>,
    /// Avanza con cada imagen terminada.
    pub version: watch::Sender<u64>,
    pub eventos: mpsc::Sender<EventoFuente>,
}

/// Aviso del hilo de captura: el nombre de la pantalla cuando ya hay imagen, o el error.
pub type Listo = oneshot::Sender<Result<String, ErrorFuente>>;

impl<G: Zona> Destino<G> {
    /// Ajusta el framebuffer al tamaño de la zona y la publica para la entrada.
    pub fn aplicar_geometria(&self, g: &G) -> Result<(), ErrorFuente> {
        let envenenado = || ErrorFuente::Sistema("framebuffer envenenado".into());
        let (ancho, alto) = g.tamano();
        let mut fb = self.framebuffer.lock().map_err(|_| envenenado())?;
        if (fb.ancho, fb.alto) != (ancho, alto) {
            fb.redimensionar(ancho, alto);
        }
        *self.geometria.lock().map_err(|_| envenenado())? = *g;
        Ok(())
    }
}

/// Arranca una fuente local. `captura` corre en un hilo propio (las APIs de captura son
/// bloqueantes o atadas a su hilo) y avisa por `Listo` cuando tiene la primera imagen;
/// recién entonces se llama a `entrada`, que lanza su propia tarea de teclado y mouse.
pub async fn arrancar<G: Zona>(
    captura: impl FnOnce(Destino<G>, Listo) -> Result<(), ErrorFuente> + Send + 'static,
    entrada: impl FnOnce(mpsc::Receiver<EntradaFuente>, Arc<Mutex<G>>),
) -> Result<ManejadorFuente, ErrorFuente> {
    let framebuffer = Arc::new(Mutex::new(Framebuffer::nuevo(0, 0)));
    let geometria = Arc::new(Mutex::new(G::default()));
    let (tx_version, rx_version) = watch::channel(0u64);
    let (tx_eventos, rx_eventos) = mpsc::channel(32);
    let (tx_entrada, rx_entrada) = mpsc::channel(256);
    let (tx_listo, rx_listo) = oneshot::channel();

    let destino = Destino {
        framebuffer: framebuffer.clone(),
        geometria: geometria.clone(),
        version: tx_version,
        eventos: tx_eventos,
    };
    let tarea = tokio::task::spawn_blocking(move || captura(destino, tx_listo));
    let nombre = match rx_listo.await {
        Ok(Ok(nombre)) => nombre,
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            return Err(match tarea.await {
                Ok(Err(e)) => e,
                _ => ErrorFuente::Sistema("la captura terminó al iniciar".into()),
            });
        }
    };
    entrada(rx_entrada, geometria);

    Ok(ManejadorFuente {
        nombre,
        framebuffer,
        version: rx_version,
        eventos: rx_eventos,
        entrada: tx_entrada,
        tarea,
    })
}

/// Botones del mouse que cambiaron entre dos estados: (bit del protocolo, presionado).
pub fn botones_cambiados(previos: u8, actuales: u8) -> impl Iterator<Item = (u8, bool)> {
    [botones::IZQUIERDO, botones::CENTRAL, botones::DERECHO]
        .into_iter()
        .filter(move |bit| (previos ^ actuales) & bit != 0)
        .map(move |bit| (bit, actuales & bit != 0))
}

/// Datos de un monitor para el visor, con el nombre recortado al límite del protocolo.
pub fn info_monitor(
    nombre: &str,
    ancho: u16,
    alto: u16,
    principal: bool,
) -> fastvnc_protocolo::InfoMonitor {
    fastvnc_protocolo::InfoMonitor {
        nombre: nombre
            .chars()
            .take(fastvnc_protocolo::NOMBRE_MONITOR_MAXIMO)
            .collect(),
        ancho,
        alto,
        principal,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_los_botones_que_cambian() {
        let izq = botones::IZQUIERDO;
        let der = botones::DERECHO;
        assert_eq!(botones_cambiados(0, 0).count(), 0);
        assert_eq!(
            botones_cambiados(izq, der).collect::<Vec<_>>(),
            vec![(izq, false), (der, true)]
        );
    }

    #[test]
    fn recorta_el_nombre_del_monitor() {
        let largo = "x".repeat(fastvnc_protocolo::NOMBRE_MONITOR_MAXIMO + 10);
        let m = info_monitor(&largo, 1920, 1080, true);
        assert_eq!(m.nombre.len(), fastvnc_protocolo::NOMBRE_MONITOR_MAXIMO);
    }
}
