//! Portapapeles de texto compartido entre el visor y el servidor (ADR-017).
//!
//! Un hilo propio es dueño del portapapeles del sistema (en X11 debe seguir vivo para
//! entregar lo copiado). Cada [`INTERVALO`] lee el texto actual y, si cambió, lo entrega al
//! llamador; lo que llega del otro extremo se escribe con [`Portapapeles::escribir`]. Lo que
//! escribe el propio hilo no se reenvía (sin eco), y los textos de más de
//! [`PORTAPAPELES_MAXIMO`] bytes no se envían: se avisa su tamaño.
//!
//! El contenido nunca se registra en los logs.

use fastvnc_protocolo::PORTAPAPELES_MAXIMO;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Cada cuánto se mira si el portapapeles cambió.
pub const INTERVALO: Duration = Duration::from_millis(500);

/// Algo nuevo en el portapapeles local.
#[derive(Debug, PartialEq, Eq)]
pub enum Cambio {
    Texto(String),
    /// Texto copiado que supera el límite: no se envía.
    Demasiado {
        bytes: usize,
    },
}

/// Detecta cambios comparando una huella del último texto visto o escrito.
#[derive(Default)]
struct Vigilante {
    ultimo: Option<u64>,
}

fn huella(texto: &str) -> u64 {
    let mut h = DefaultHasher::new();
    texto.hash(&mut h);
    h.finish()
}

impl Vigilante {
    /// Parte de un texto ya presente, que no cuenta como cambio.
    fn con_actual(texto: Option<&str>) -> Self {
        Self {
            ultimo: texto.map(huella),
        }
    }

    /// Lo escribió este extremo: no se debe reenviar.
    fn escrito(&mut self, texto: &str) {
        self.ultimo = Some(huella(texto));
    }

    fn observado(&mut self, texto: &str) -> Option<Cambio> {
        let h = huella(texto);
        if self.ultimo == Some(h) {
            return None;
        }
        self.ultimo = Some(h);
        if texto.is_empty() {
            None
        } else if texto.len() > PORTAPAPELES_MAXIMO {
            Some(Cambio::Demasiado { bytes: texto.len() })
        } else {
            Some(Cambio::Texto(texto.to_owned()))
        }
    }
}

/// Saltos de línea del sistema local: CRLF en Windows, LF en el resto.
fn adaptar_saltos(texto: &str) -> String {
    let lf = texto.replace("\r\n", "\n");
    if cfg!(windows) {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

/// Portapapeles compartido. Al soltarlo, su hilo termina.
pub struct Portapapeles {
    tx: mpsc::Sender<String>,
}

impl Portapapeles {
    /// Abre el portapapeles del sistema y empieza a vigilarlo.
    ///
    /// - `enviar_existente`: si el texto que ya había cuenta como cambio (el visor lo envía
    ///   al conectar; el servidor no, para no pisar el portapapeles del visor).
    /// - `al_cambiar`: recibe cada cambio; si devuelve `false`, el hilo termina.
    /// - `puede_leer`: si ahora se puede mirar el portapapeles (por ejemplo, solo con la
    ///   ventana del visor enfocada).
    pub fn iniciar<F, P>(
        enviar_existente: bool,
        al_cambiar: F,
        puede_leer: P,
    ) -> Result<Self, String>
    where
        F: FnMut(Cambio) -> bool + Send + 'static,
        P: Fn() -> bool + Send + 'static,
    {
        let (tx, rx) = mpsc::channel::<String>();
        let (tx_listo, rx_listo) = mpsc::sync_channel::<Result<(), String>>(1);
        std::thread::Builder::new()
            .name("portapapeles".into())
            .spawn(move || ejecutar(rx, tx_listo, enviar_existente, al_cambiar, puede_leer))
            .map_err(|e| format!("no se pudo iniciar el hilo del portapapeles: {e}"))?;
        rx_listo
            .recv()
            .map_err(|_| "el hilo del portapapeles terminó al iniciar".to_string())??;
        Ok(Self { tx })
    }

    /// Escribe en el portapapeles local el texto que llegó del otro extremo.
    pub fn escribir(&self, texto: String) {
        let _ = self.tx.send(texto);
    }
}

fn ejecutar<F, P>(
    rx: mpsc::Receiver<String>,
    tx_listo: mpsc::SyncSender<Result<(), String>>,
    enviar_existente: bool,
    mut al_cambiar: F,
    puede_leer: P,
) where
    F: FnMut(Cambio) -> bool,
    P: Fn() -> bool,
{
    let mut sistema = match arboard::Clipboard::new() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx_listo.send(Err(format!("portapapeles del sistema no disponible: {e}")));
            return;
        }
    };
    let mut vigilante = if enviar_existente {
        Vigilante::default()
    } else {
        Vigilante::con_actual(sistema.get_text().ok().as_deref())
    };
    if tx_listo.send(Ok(())).is_err() {
        return;
    }
    loop {
        match rx.recv_timeout(INTERVALO) {
            Ok(texto) => {
                let texto = adaptar_saltos(&texto);
                match sistema.set_text(texto.as_str()) {
                    Ok(()) => vigilante.escrito(&texto),
                    Err(e) => tracing::warn!("no se pudo escribir el portapapeles: {e}"),
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if !puede_leer() {
                    continue;
                }
                // Vacío o sin texto (por ejemplo, una imagen): no hay nada que enviar.
                let Ok(texto) = sistema.get_text() else {
                    continue;
                };
                if let Some(cambio) = vigilante.observado(&texto)
                    && !al_cambiar(cambio)
                {
                    return;
                }
            }
            // Se soltó el `Portapapeles`: fin de la sesión.
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_avisa_cambios_y_no_hace_eco() {
        let mut v = Vigilante::default();
        assert_eq!(v.observado("hola"), Some(Cambio::Texto("hola".into())));
        assert_eq!(v.observado("hola"), None);
        // Lo que escribe este extremo no se reenvía.
        v.escrito("desde el otro lado");
        assert_eq!(v.observado("desde el otro lado"), None);
        assert_eq!(v.observado("nuevo"), Some(Cambio::Texto("nuevo".into())));
    }

    #[test]
    fn el_texto_existente_no_cuenta_si_se_pide() {
        let mut v = Vigilante::con_actual(Some("viejo"));
        assert_eq!(v.observado("viejo"), None);
        assert_eq!(v.observado("otro"), Some(Cambio::Texto("otro".into())));
    }

    #[test]
    fn vacio_no_se_envia_y_grande_se_avisa() {
        let mut v = Vigilante::default();
        assert_eq!(v.observado(""), None);
        let grande = "a".repeat(PORTAPAPELES_MAXIMO + 1);
        assert_eq!(
            v.observado(&grande),
            Some(Cambio::Demasiado {
                bytes: PORTAPAPELES_MAXIMO + 1
            })
        );
        // No se repite el aviso mientras siga el mismo texto.
        assert_eq!(v.observado(&grande), None);
        let justo = "a".repeat(PORTAPAPELES_MAXIMO);
        assert!(matches!(v.observado(&justo), Some(Cambio::Texto(_))));
    }

    #[test]
    fn adapta_los_saltos_de_linea() {
        let esperado = if cfg!(windows) {
            "a\r\nb\r\nc"
        } else {
            "a\nb\nc"
        };
        assert_eq!(adaptar_saltos("a\r\nb\nc"), esperado);
    }
}
