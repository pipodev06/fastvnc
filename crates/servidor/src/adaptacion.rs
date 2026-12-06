//! Calidad adaptativa (ADR-018): con la calidad en "Automática", baja fps y calidad cuando
//! la red no da abasto y las recupera cuando vuelve a haber margen.
//!
//! La señal es la contrapresión de TCP: qué fracción del tiempo pasa la sesión bloqueada
//! escribiendo video. Con un buffer de envío pequeño (ver `servidor.rs`), una red saturada
//! bloquea la escritura en décimas de segundo en vez de acumular segundos de retraso.
//!
//! Baja rápido y sube despacio. Primero se bajan los fps (no reinicia el encoder); después
//! la calidad (recrea el encoder y envía un keyframe, por eso se espera más entre cambios).

use crate::config::ConfigVideo;
use std::time::{Duration, Instant};

/// Cada cuánto se evalúa la red.
const VENTANA: Duration = Duration::from_secs(1);
/// Fracción del tiempo escribiendo a partir de la cual la red se considera saturada.
const UMBRAL_CONGESTION: f64 = 0.30;
/// Fracción por debajo de la cual hay margen para subir.
const UMBRAL_HOLGURA: f64 = 0.05;
/// Tiempo mínimo entre dos bajadas.
const ESPERA_BAJAR: Duration = Duration::from_secs(2);
/// Una bajada que cambia la calidad (y recrea el encoder) espera más.
const ESPERA_BAJAR_CALIDAD: Duration = Duration::from_secs(5);
/// Tiempo seguido con margen antes de subir un escalón.
const ESPERA_SUBIR: Duration = Duration::from_secs(10);

/// Escalón de degradación: tope de fps, cambio de QP y factor de bitrate.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Escalon {
    fps: u16,
    qp: i16,
    factor_bitrate: f64,
}

/// El escalón 0 es la configuración del servidor sin cambios.
const ESCALONES: [Escalon; 6] = [
    Escalon {
        fps: u16::MAX,
        qp: 0,
        factor_bitrate: 1.0,
    },
    Escalon {
        fps: 30,
        qp: 0,
        factor_bitrate: 1.0,
    },
    Escalon {
        fps: 20,
        qp: 0,
        factor_bitrate: 1.0,
    },
    Escalon {
        fps: 15,
        qp: 4,
        factor_bitrate: 0.6,
    },
    Escalon {
        fps: 15,
        qp: 8,
        factor_bitrate: 0.4,
    },
    Escalon {
        fps: 10,
        qp: 12,
        factor_bitrate: 0.25,
    },
];

/// Parámetros de video para un escalón, a partir de la configuración base.
pub fn video_para(base: &ConfigVideo, escalon: usize) -> ConfigVideo {
    let e = ESCALONES[escalon.min(ESCALONES.len() - 1)];
    ConfigVideo {
        fps_maximo: base.fps_maximo.min(e.fps),
        qp: (base.qp as i16 + e.qp).clamp(10, 51) as u8,
        bitrate_kbps: ((base.bitrate_kbps as f64 * e.factor_bitrate) as u32).max(300),
        ..base.clone()
    }
}

/// Cambio decidido por el controlador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub escalon: usize,
    /// Fracción de la última ventana bloqueada escribiendo, en porcentaje.
    pub ocupacion_pct: u8,
}

pub struct ControladorCalidad {
    escalon: usize,
    inicio_ventana: Instant,
    bloqueado: Duration,
    ultimo_cambio: Instant,
    holgado_desde: Option<Instant>,
}

impl ControladorCalidad {
    pub fn nuevo(ahora: Instant) -> Self {
        Self {
            escalon: 0,
            inicio_ventana: ahora,
            bloqueado: Duration::ZERO,
            ultimo_cambio: ahora,
            holgado_desde: None,
        }
    }

    #[cfg(test)]
    fn escalon(&self) -> usize {
        self.escalon
    }

    /// Registra cuánto tardó en salir un frame. Cada [`VENTANA`] evalúa la red y, si
    /// corresponde, devuelve el escalón nuevo.
    pub fn registrar_envio(&mut self, duracion: Duration, ahora: Instant) -> Option<Decision> {
        self.bloqueado += duracion;
        let transcurrido = ahora.saturating_duration_since(self.inicio_ventana);
        if transcurrido < VENTANA {
            return None;
        }
        let ocupacion = (self.bloqueado.as_secs_f64() / transcurrido.as_secs_f64()).min(1.0);
        self.inicio_ventana = ahora;
        self.bloqueado = Duration::ZERO;
        let desde_cambio = ahora.saturating_duration_since(self.ultimo_cambio);

        let nuevo = if ocupacion >= UMBRAL_CONGESTION {
            self.holgado_desde = None;
            let siguiente = (self.escalon + 1).min(ESCALONES.len() - 1);
            let cambia_calidad = ESCALONES[siguiente].qp != ESCALONES[self.escalon].qp;
            let espera = if cambia_calidad {
                ESPERA_BAJAR_CALIDAD
            } else {
                ESPERA_BAJAR
            };
            (siguiente != self.escalon && desde_cambio >= espera).then_some(siguiente)
        } else if ocupacion <= UMBRAL_HOLGURA {
            let desde = *self.holgado_desde.get_or_insert(ahora);
            let holgado = ahora.saturating_duration_since(desde) >= ESPERA_SUBIR;
            (self.escalon > 0 && holgado && desde_cambio >= ESPERA_SUBIR).then(|| self.escalon - 1)
        } else {
            self.holgado_desde = None;
            None
        };

        let escalon = nuevo?;
        self.escalon = escalon;
        self.ultimo_cambio = ahora;
        self.holgado_desde = None;
        Some(Decision {
            escalon,
            ocupacion_pct: (ocupacion * 100.0).round() as u8,
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Simula `segundos` de red con una ocupación fija; devuelve las decisiones.
    fn simular(
        c: &mut ControladorCalidad,
        reloj: &mut Instant,
        segundos: u32,
        ocupacion: f64,
    ) -> Vec<usize> {
        let mut decisiones = Vec::new();
        // 10 frames por segundo, cada uno bloqueado su parte de la ocupación.
        for _ in 0..segundos * 10 {
            *reloj += Duration::from_millis(100);
            let envio = Duration::from_secs_f64(0.1 * ocupacion);
            if let Some(d) = c.registrar_envio(envio, *reloj) {
                decisiones.push(d.escalon);
            }
        }
        decisiones
    }

    #[test]
    fn con_red_holgada_no_cambia() {
        let mut reloj = Instant::now();
        let mut c = ControladorCalidad::nuevo(reloj);
        assert!(simular(&mut c, &mut reloj, 30, 0.01).is_empty());
        assert_eq!(c.escalon(), 0);
    }

    #[test]
    fn baja_fps_rapido_y_calidad_mas_despacio() {
        let mut reloj = Instant::now();
        let mut c = ControladorCalidad::nuevo(reloj);
        // Congestión sostenida: 1 y 2 (solo fps) cada 2 s; el 3 (calidad) espera 5 s.
        let d = simular(&mut c, &mut reloj, 9, 0.6);
        assert_eq!(d, vec![1, 2, 3]);
        let d = simular(&mut c, &mut reloj, 30, 0.6);
        assert_eq!(d, vec![4, 5]);
        assert_eq!(c.escalon(), 5);
    }

    #[test]
    fn sube_despacio_cuando_vuelve_el_margen() {
        let mut reloj = Instant::now();
        let mut c = ControladorCalidad::nuevo(reloj);
        simular(&mut c, &mut reloj, 5, 0.6);
        assert_eq!(c.escalon(), 2);
        // Ocupación intermedia: ni baja ni sube.
        assert!(simular(&mut c, &mut reloj, 20, 0.15).is_empty());
        // Con margen, sube un escalón cada 10 s.
        assert_eq!(simular(&mut c, &mut reloj, 9, 0.0), Vec::<usize>::new());
        assert_eq!(simular(&mut c, &mut reloj, 2, 0.0), vec![1]);
        assert_eq!(simular(&mut c, &mut reloj, 11, 0.0), vec![0]);
        assert!(simular(&mut c, &mut reloj, 20, 0.0).is_empty());
    }

    #[test]
    fn un_pico_breve_no_basta_para_subir() {
        let mut reloj = Instant::now();
        let mut c = ControladorCalidad::nuevo(reloj);
        simular(&mut c, &mut reloj, 3, 0.6);
        assert_eq!(c.escalon(), 1);
        simular(&mut c, &mut reloj, 8, 0.0);
        // Un segundo saturado reinicia la cuenta de holgura.
        simular(&mut c, &mut reloj, 1, 0.2);
        assert!(simular(&mut c, &mut reloj, 8, 0.0).is_empty());
        assert_eq!(c.escalon(), 1);
    }

    #[test]
    fn parametros_por_escalon() {
        let base = ConfigVideo::default(); // qp 24, 8000 kbps, 60 fps
        let v = |e| {
            let c = video_para(&base, e);
            (c.fps_maximo, c.qp, c.bitrate_kbps)
        };
        assert_eq!(v(0), (60, 24, 8000));
        assert_eq!(v(1), (30, 24, 8000));
        assert_eq!(v(3), (15, 28, 4800));
        assert_eq!(v(5), (10, 36, 2000));
        // Fuera de rango: el último escalón.
        assert_eq!(v(99), v(5));
    }
}
