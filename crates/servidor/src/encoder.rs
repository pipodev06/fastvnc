//! Encoder H.264: VAAPI (Intel QuickSync) con FFmpeg en Linux, Media Foundation (GPU) en
//! Windows y OpenH264 por CPU en todas las plataformas.
//!
//! Basado en una prueba de concepto del encoder VAAPI.

use crate::config::{ConfigVideo, TipoEncoder};
use crate::framebuffer::Framebuffer;

pub struct PaqueteH264 {
    pub datos: Vec<u8>,
    pub clave: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("encoder H.264: {0}")]
pub struct ErrorEncoder(pub String);

/// Encoder elegido para la sesión.
pub enum EncoderH264 {
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    Vaapi(linux::EncoderVaapi),
    #[cfg(windows)]
    MediaFoundation(Box<crate::encoder_mf::EncoderMf>),
    Cpu(Box<cpu::EncoderCpu>),
}

impl EncoderH264 {
    /// Crea el encoder según `config.encoder`. En `auto` se prueba primero el de hardware.
    pub fn nuevo(ancho: u16, alto: u16, config: &ConfigVideo) -> Result<Self, ErrorEncoder> {
        let cpu = || cpu::EncoderCpu::nuevo(ancho, alto, config).map(|e| Self::Cpu(Box::new(e)));
        match config.encoder {
            TipoEncoder::Openh264 => cpu(),
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            TipoEncoder::Vaapi => linux::EncoderVaapi::nuevo(ancho, alto, config).map(Self::Vaapi),
            #[cfg(not(all(target_os = "linux", feature = "vaapi")))]
            TipoEncoder::Vaapi => Err(ErrorEncoder(
                "VAAPI no está disponible en esta compilación".into(),
            )),
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            TipoEncoder::Auto => match linux::EncoderVaapi::nuevo(ancho, alto, config) {
                Ok(e) => Ok(Self::Vaapi(e)),
                Err(e) => {
                    tracing::warn!("VAAPI no disponible ({e}); se usa OpenH264 por CPU");
                    cpu()
                }
            },
            #[cfg(windows)]
            TipoEncoder::MediaFoundation => {
                crate::encoder_mf::EncoderMf::nuevo(ancho, alto, config)
                    .map(|e| Self::MediaFoundation(Box::new(e)))
            }
            #[cfg(not(windows))]
            TipoEncoder::MediaFoundation => Err(ErrorEncoder(
                "Media Foundation solo existe en Windows".into(),
            )),
            #[cfg(windows)]
            TipoEncoder::Auto => match crate::encoder_mf::EncoderMf::nuevo(ancho, alto, config) {
                Ok(e) => Ok(Self::MediaFoundation(Box::new(e))),
                Err(e) => {
                    tracing::warn!(
                        "encoder por hardware no disponible ({e}); se usa OpenH264 por CPU"
                    );
                    cpu()
                }
            },
            #[cfg(not(any(windows, all(target_os = "linux", feature = "vaapi"))))]
            TipoEncoder::Auto => cpu(),
        }
    }

    /// Nombre para las estadísticas del visor.
    pub fn nombre(&self) -> &str {
        match self {
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::Vaapi(_) => "VAAPI (GPU)",
            #[cfg(windows)]
            Self::MediaFoundation(e) => e.nombre(),
            Self::Cpu(_) => "OpenH264 (CPU)",
        }
    }

    pub fn cargar(&mut self, fb: &Framebuffer) -> Result<(), ErrorEncoder> {
        match self {
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::Vaapi(e) => e.cargar(fb),
            #[cfg(windows)]
            Self::MediaFoundation(e) => e.cargar(fb),
            Self::Cpu(e) => e.cargar(fb),
        }
    }

    pub fn codificar_cargado(&mut self) -> Result<(Vec<PaqueteH264>, Desglose), ErrorEncoder> {
        match self {
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::Vaapi(e) => e.codificar_cargado(),
            #[cfg(windows)]
            Self::MediaFoundation(e) => e.codificar_cargado(),
            Self::Cpu(e) => e.codificar_cargado(),
        }
    }

    pub fn forzar_keyframe(&mut self) {
        match self {
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::Vaapi(e) => e.forzar_keyframe(),
            #[cfg(windows)]
            Self::MediaFoundation(e) => e.forzar_keyframe(),
            Self::Cpu(e) => e.forzar_keyframe(),
        }
    }
}

/// Tiempos de las etapas de `codificar_cargado`, para las métricas del servidor.
#[derive(Debug, Default, Clone, Copy)]
pub struct Desglose {
    /// Codificación (con VAAPI incluye la subida a la GPU).
    pub codificacion: std::time::Duration,
}

/// Dimensiones que acepta el encoder: H.264 con NV12 exige ancho y alto pares.
pub fn dimensiones_codificables(ancho: u16, alto: u16) -> (u16, u16) {
    (ancho & !1, alto & !1)
}

#[cfg(all(target_os = "linux", feature = "vaapi"))]
fn opciones(config: &ConfigVideo) -> Vec<(&'static str, String)> {
    use crate::config::ModoVideo;
    let mut o = vec![
        ("profile", "constrained_baseline".to_string()),
        ("async_depth", "1".to_string()),
    ];
    match config.modo {
        ModoVideo::Lp => {
            o.push(("low_power", "1".into()));
            o.push(("rc_mode", "CQP".into()));
            o.push(("qp", config.qp.to_string()));
        }
        ModoVideo::Normal => o.push(("rc_mode", "CBR".into())),
    }
    o
}

#[cfg(all(target_os = "linux", feature = "vaapi"))]
mod linux {
    #![allow(unsafe_code)]

    use super::{Desglose, ErrorEncoder, PaqueteH264, dimensiones_codificables, opciones};
    use crate::config::{ConfigVideo, ModoVideo};
    use crate::conversion::{HILOS_MAXIMOS, Plano, bgrx_a_nv12};
    use crate::framebuffer::Framebuffer;
    use ff::ffi;
    use ffmpeg_next as ff;
    use std::ffi::CString;
    use std::ptr::null_mut;
    use std::time::Instant;

    fn verificar(codigo: i32, que: &str) -> Result<(), ErrorEncoder> {
        if codigo < 0 {
            return Err(ErrorEncoder(format!("{que}: {}", ff::Error::from(codigo))));
        }
        Ok(())
    }

    pub struct EncoderVaapi {
        ancho: u16,
        alto: u16,
        dispositivo: *mut ffi::AVBufferRef,
        marcos: *mut ffi::AVBufferRef,
        contexto: *mut ffi::AVCodecContext,
        superficie: *mut ffi::AVFrame,
        paquete: *mut ffi::AVPacket,
        nv12: ff::frame::Video,
        hilos: usize,
        pts: i64,
        forzar_clave: bool,
    }

    // SAFETY: todos los punteros FFmpeg son propiedad exclusiva de esta estructura y
    // solo se usan desde el hilo que la posee en cada momento; FFmpeg no los comparte.
    unsafe impl Send for EncoderVaapi {}

    impl EncoderVaapi {
        pub fn nuevo(
            ancho_fb: u16,
            alto_fb: u16,
            config: &ConfigVideo,
        ) -> Result<Self, ErrorEncoder> {
            ff::init().map_err(|e| ErrorEncoder(format!("iniciar FFmpeg: {e}")))?;
            let (ancho, alto) = dimensiones_codificables(ancho_fb, alto_fb);
            if ancho < 16 || alto < 16 {
                return Err(ErrorEncoder(format!(
                    "resolución demasiado pequeña: {ancho_fb}x{alto_fb}"
                )));
            }
            let hilos = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(HILOS_MAXIMOS);
            let mut encoder = Self {
                ancho,
                alto,
                dispositivo: null_mut(),
                marcos: null_mut(),
                contexto: null_mut(),
                superficie: null_mut(),
                paquete: null_mut(),
                hilos,
                nv12: ff::frame::Video::new(ff::format::Pixel::NV12, ancho as u32, alto as u32),
                pts: 0,
                forzar_clave: false,
            };
            // Si algo falla a mitad, Drop libera lo que se haya creado.
            unsafe { encoder.abrir(config)? };
            tracing::info!(
                "encoder h264_vaapi listo: {ancho}x{alto}, modo {:?}",
                config.modo
            );
            Ok(encoder)
        }

        unsafe fn abrir(&mut self, config: &ConfigVideo) -> Result<(), ErrorEncoder> {
            let ruta = CString::new(config.dispositivo.to_string_lossy().as_bytes())
                .map_err(|_| ErrorEncoder("ruta de dispositivo inválida".into()))?;
            // SAFETY: llamadas FFmpeg con punteros propios inicializados en este bloque.
            unsafe {
                verificar(
                    ffi::av_hwdevice_ctx_create(
                        &mut self.dispositivo,
                        ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                        ruta.as_ptr(),
                        null_mut(),
                        0,
                    ),
                    "abrir dispositivo VAAPI",
                )?;
                self.marcos = ffi::av_hwframe_ctx_alloc(self.dispositivo);
                if self.marcos.is_null() {
                    return Err(ErrorEncoder("sin memoria para superficies VAAPI".into()));
                }
                let marcos = (*self.marcos).data as *mut ffi::AVHWFramesContext;
                (*marcos).format = ffi::AVPixelFormat::AV_PIX_FMT_VAAPI;
                (*marcos).sw_format = ffi::AVPixelFormat::AV_PIX_FMT_NV12;
                (*marcos).width = self.ancho as i32;
                (*marcos).height = self.alto as i32;
                (*marcos).initial_pool_size = 8;
                verificar(
                    ffi::av_hwframe_ctx_init(self.marcos),
                    "iniciar superficies VAAPI",
                )?;

                let nombre =
                    CString::new("h264_vaapi").map_err(|_| ErrorEncoder("nombre".into()))?;
                let codec = ffi::avcodec_find_encoder_by_name(nombre.as_ptr());
                if codec.is_null() {
                    return Err(ErrorEncoder("FFmpeg no incluye h264_vaapi".into()));
                }
                self.contexto = ffi::avcodec_alloc_context3(codec);
                if self.contexto.is_null() {
                    return Err(ErrorEncoder("sin memoria para el encoder".into()));
                }
                let c = self.contexto;
                let fps = config.fps_maximo as i32;
                (*c).width = self.ancho as i32;
                (*c).height = self.alto as i32;
                (*c).time_base = ffi::AVRational { num: 1, den: fps };
                (*c).framerate = ffi::AVRational { num: fps, den: 1 };
                (*c).pix_fmt = ffi::AVPixelFormat::AV_PIX_FMT_VAAPI;
                // Espacio de color declarado en el VUI: coincide con `conversion.rs`.
                (*c).colorspace = ffi::AVColorSpace::AVCOL_SPC_BT709;
                (*c).color_primaries = ffi::AVColorPrimaries::AVCOL_PRI_BT709;
                (*c).color_trc = ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
                (*c).color_range = ffi::AVColorRange::AVCOL_RANGE_MPEG;
                (*c).max_b_frames = 0;
                // Keyframe periódico cada ~3 s para recuperarse de errores sin pedirlo.
                (*c).gop_size = fps * 3;
                if config.modo == ModoVideo::Normal {
                    (*c).bit_rate = config.bitrate_kbps as i64 * 1000;
                }
                (*c).hw_frames_ctx = ffi::av_buffer_ref(self.marcos);

                let mut diccionario: *mut ffi::AVDictionary = null_mut();
                for (clave, valor) in opciones(config) {
                    let (k, v) = (
                        CString::new(clave).map_err(|_| ErrorEncoder("opción".into()))?,
                        CString::new(valor).map_err(|_| ErrorEncoder("opción".into()))?,
                    );
                    ffi::av_dict_set(&mut diccionario, k.as_ptr(), v.as_ptr(), 0);
                }
                let r = ffi::avcodec_open2(c, codec, &mut diccionario);
                ffi::av_dict_free(&mut diccionario);
                verificar(r, "abrir h264_vaapi")?;

                self.superficie = ffi::av_frame_alloc();
                self.paquete = ffi::av_packet_alloc();
                if self.superficie.is_null() || self.paquete.is_null() {
                    return Err(ErrorEncoder("sin memoria para frames".into()));
                }
            }
            Ok(())
        }

        pub fn forzar_keyframe(&mut self) {
            self.forzar_clave = true;
        }

        /// Codifica el estado actual del framebuffer. Devuelve 0 o más paquetes.
        /// Convierte el framebuffer a NV12 en el búfer del encoder. Es lo único que necesita
        /// el lock del framebuffer; `codificar_cargado` corre sin bloquear la fuente.
        pub fn cargar(&mut self, fb: &Framebuffer) -> Result<(), ErrorEncoder> {
            if dimensiones_codificables(fb.ancho, fb.alto) != (self.ancho, self.alto) {
                return Err(ErrorEncoder(
                    "el framebuffer cambió de tamaño; recrear el encoder".into(),
                ));
            }
            let (w, h) = (self.ancho as usize, self.alto as usize);
            let (paso_y, paso_uv) = (self.nv12.stride(0), self.nv12.stride(1));
            // SAFETY: los planos 0 (Y) y 1 (UV) de un frame NV12 son búferes distintos
            // reservados por FFmpeg con al menos paso × filas bytes cada uno.
            let (y, uv) = unsafe {
                let f = self.nv12.as_mut_ptr();
                (
                    std::slice::from_raw_parts_mut((*f).data[0], paso_y * h),
                    std::slice::from_raw_parts_mut((*f).data[1], paso_uv * (h / 2)),
                )
            };
            bgrx_a_nv12(
                &fb.datos,
                fb.ancho as usize * 4,
                w,
                h,
                Plano {
                    datos: y,
                    paso: paso_y,
                },
                Plano {
                    datos: uv,
                    paso: paso_uv,
                },
                self.hilos,
            )
            .map_err(|e| ErrorEncoder(format!("convertir a NV12: {e}")))
        }

        /// Sube a la GPU y codifica el último frame cargado.
        pub fn codificar_cargado(&mut self) -> Result<(Vec<PaqueteH264>, Desglose), ErrorEncoder> {
            let t1 = Instant::now();
            let mut paquetes = Vec::new();
            // SAFETY: punteros válidos creados en `abrir` y no compartidos.
            unsafe {
                verificar(
                    ffi::av_hwframe_get_buffer(self.marcos, self.superficie, 0),
                    "obtener superficie",
                )?;
                let r = ffi::av_hwframe_transfer_data(self.superficie, self.nv12.as_ptr(), 0);
                if r < 0 {
                    ffi::av_frame_unref(self.superficie);
                    verificar(r, "subir frame a la GPU")?;
                }
                (*self.superficie).pts = self.pts;
                self.pts += 1;
                if self.forzar_clave {
                    (*self.superficie).pict_type = ffi::AVPictureType::AV_PICTURE_TYPE_I;
                    self.forzar_clave = false;
                }
                let r = ffi::avcodec_send_frame(self.contexto, self.superficie);
                ffi::av_frame_unref(self.superficie);
                verificar(r, "enviar frame al encoder")?;
                loop {
                    let r = ffi::avcodec_receive_packet(self.contexto, self.paquete);
                    if r == ffi::AVERROR(ffi::EAGAIN) || r == ffi::AVERROR_EOF {
                        break;
                    }
                    verificar(r, "recibir paquete")?;
                    let p = self.paquete;
                    let datos = std::slice::from_raw_parts((*p).data, (*p).size as usize).to_vec();
                    let clave = ((*p).flags & ffi::AV_PKT_FLAG_KEY) != 0;
                    ffi::av_packet_unref(p);
                    paquetes.push(PaqueteH264 { datos, clave });
                }
            }
            let desglose = Desglose {
                codificacion: t1.elapsed(),
            };
            Ok((paquetes, desglose))
        }
    }

    impl Drop for EncoderVaapi {
        fn drop(&mut self) {
            // SAFETY: cada free acepta punteros nulos y los deja en nulo.
            unsafe {
                ffi::av_packet_free(&mut self.paquete);
                ffi::av_frame_free(&mut self.superficie);
                ffi::avcodec_free_context(&mut self.contexto);
                ffi::av_buffer_unref(&mut self.marcos);
                ffi::av_buffer_unref(&mut self.dispositivo);
            }
        }
    }
}

/// Respaldo por CPU con OpenH264 (BSD): para equipos sin encoder por hardware.
mod cpu {
    use super::{Desglose, ErrorEncoder, PaqueteH264, dimensiones_codificables};
    use crate::config::ConfigVideo;
    use crate::conversion::{HILOS_MAXIMOS, Plano, bgrx_a_nv12};
    use crate::framebuffer::Framebuffer;
    use openh264::OpenH264API;
    use openh264::encoder::{
        BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod,
        Profile, RateControlMode, UsageType, VuiConfig,
    };
    use openh264::formats::YUVSource;
    use std::time::Instant;

    pub struct EncoderCpu {
        ancho: usize,
        alto: usize,
        encoder: Encoder,
        y: Vec<u8>,
        uv: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
        hilos: usize,
    }

    /// Vista I420 sobre los búferes del encoder.
    struct I420<'a> {
        ancho: usize,
        alto: usize,
        y: &'a [u8],
        u: &'a [u8],
        v: &'a [u8],
    }

    impl YUVSource for I420<'_> {
        fn dimensions(&self) -> (usize, usize) {
            (self.ancho, self.alto)
        }
        fn strides(&self) -> (usize, usize, usize) {
            (self.ancho, self.ancho / 2, self.ancho / 2)
        }
        fn y(&self) -> &[u8] {
            self.y
        }
        fn u(&self) -> &[u8] {
            self.u
        }
        fn v(&self) -> &[u8] {
            self.v
        }
    }

    impl EncoderCpu {
        pub fn nuevo(
            ancho_fb: u16,
            alto_fb: u16,
            config: &ConfigVideo,
        ) -> Result<Self, ErrorEncoder> {
            let (ancho, alto) = dimensiones_codificables(ancho_fb, alto_fb);
            if ancho < 16 || alto < 16 {
                return Err(ErrorEncoder(format!(
                    "resolución demasiado pequeña: {ancho_fb}x{alto_fb}"
                )));
            }
            let hilos = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(HILOS_MAXIMOS);
            let fps = config.fps_maximo.max(1) as u32;
            let opciones = EncoderConfig::new()
                .usage_type(UsageType::ScreenContentRealTime)
                .profile(Profile::Baseline)
                .rate_control_mode(RateControlMode::Bitrate)
                .bitrate(BitRate::from_bps(config.bitrate_kbps.saturating_mul(1000)))
                .max_frame_rate(FrameRate::from_hz(fps as f32))
                // Complejidad baja: con 2-3 vCPU la CPU compite con el propio escritorio y el
                // nivel medio tardaba ~150 ms por frame. La cuantización adaptativa y la
                // detección de cambio de escena cuestan CPU y casi no aportan en pantallas.
                .complexity(Complexity::Low)
                .adaptive_quantization(false)
                .scene_change_detect(false)
                .skip_frames(false)
                .intra_frame_period(IntraFramePeriod::from_num_frames(fps * 3))
                .num_threads(hilos as u16)
                .vui(VuiConfig::bt709());
            let encoder = Encoder::with_api_config(OpenH264API::from_source(), opciones)
                .map_err(|e| ErrorEncoder(format!("iniciar OpenH264: {e}")))?;
            let (w, h) = (ancho as usize, alto as usize);
            tracing::info!(
                "encoder OpenH264 (CPU) listo: {w}x{h}, {} kbps",
                config.bitrate_kbps
            );
            Ok(Self {
                ancho: w,
                alto: h,
                encoder,
                y: vec![0; w * h],
                uv: vec![0; w * h / 2],
                u: vec![0; w * h / 4],
                v: vec![0; w * h / 4],
                hilos,
            })
        }

        pub fn cargar(&mut self, fb: &Framebuffer) -> Result<(), ErrorEncoder> {
            if dimensiones_codificables(fb.ancho, fb.alto) != (self.ancho as u16, self.alto as u16)
            {
                return Err(ErrorEncoder(
                    "el framebuffer cambió de tamaño; recrear el encoder".into(),
                ));
            }
            let w = self.ancho;
            bgrx_a_nv12(
                &fb.datos,
                fb.ancho as usize * 4,
                w,
                self.alto,
                Plano {
                    datos: &mut self.y,
                    paso: w,
                },
                Plano {
                    datos: &mut self.uv,
                    paso: w,
                },
                self.hilos,
            )
            .map_err(|e| ErrorEncoder(format!("convertir a YUV: {e}")))?;
            // OpenH264 pide I420: se separa el UV intercalado en dos planos.
            for ((par, u), v) in self
                .uv
                .as_chunks::<2>()
                .0
                .iter()
                .zip(&mut self.u)
                .zip(&mut self.v)
            {
                *u = par[0];
                *v = par[1];
            }
            Ok(())
        }

        pub fn codificar_cargado(&mut self) -> Result<(Vec<PaqueteH264>, Desglose), ErrorEncoder> {
            let t0 = Instant::now();
            let fuente = I420 {
                ancho: self.ancho,
                alto: self.alto,
                y: &self.y,
                u: &self.u,
                v: &self.v,
            };
            let flujo = self
                .encoder
                .encode(&fuente)
                .map_err(|e| ErrorEncoder(format!("OpenH264: {e}")))?;
            let tipo = flujo.frame_type();
            let paquetes = match tipo {
                FrameType::Skip | FrameType::Invalid => Vec::new(),
                _ => vec![PaqueteH264 {
                    datos: flujo.to_vec(),
                    clave: matches!(tipo, FrameType::IDR | FrameType::I),
                }],
            };
            Ok((
                paquetes,
                Desglose {
                    codificacion: t0.elapsed(),
                },
            ))
        }

        pub fn forzar_keyframe(&mut self) {
            self.encoder.force_intra_frame();
        }
    }
}
