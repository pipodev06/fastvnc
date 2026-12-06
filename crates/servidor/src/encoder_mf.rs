//! Encoder H.264 por hardware en Windows con Media Foundation (ADR-031).
//!
//! Busca un MFT codificador de hardware (Intel QuickSync, NVIDIA NVENC o AMD AMF), lo
//! configura para baja latencia y le entrega cada frame en NV12 desde memoria del sistema.
//! Los MFT de hardware son asíncronos: piden entrada y avisan la salida con eventos.
//!
//! Todo el COM inseguro queda en este módulo; los errores se devuelven como `ErrorEncoder`.
#![allow(unsafe_code)]

use crate::config::ConfigVideo;
use crate::conversion::{HILOS_MAXIMOS, Plano, bgrx_a_nv12};
use crate::encoder::{Desglose, ErrorEncoder, PaqueteH264, dimensiones_codificables};
use crate::framebuffer::Framebuffer;
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Variant::{
    VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_BOOL, VT_UI4,
};
use windows::core::{Interface, PWSTR};

/// Espera máxima de la salida de un frame antes de darlo por fallido.
const ESPERA_SALIDA: Duration = Duration::from_millis(500);
/// Duración de 1 s en las unidades de Media Foundation (100 ns).
const SEGUNDO_MF: i64 = 10_000_000;

fn error(que: &str, e: windows::core::Error) -> ErrorEncoder {
    ErrorEncoder(format!("Media Foundation, {que}: {e}"))
}

fn variante_u32(valor: u32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UI4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { ulVal: valor },
            }),
        },
    }
}

fn variante_bool(valor: bool) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_BOOL,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 {
                    boolVal: windows::Win32::Foundation::VARIANT_BOOL::from(valor),
                },
            }),
        },
    }
}

/// Dos u32 empaquetados en un u64, como piden `MF_MT_FRAME_SIZE` y compañía.
fn par(alto: u32, bajo: u32) -> u64 {
    (u64::from(alto) << 32) | u64::from(bajo)
}

/// «Intel QuickSync», «NVIDIA NVENC», «AMD AMF» o el nombre que dé el controlador.
fn marca(nombre_mft: &str) -> String {
    let n = nombre_mft.to_lowercase();
    if n.contains("intel") || n.contains("quick sync") {
        "Intel QuickSync".into()
    } else if n.contains("nvidia") {
        "NVIDIA NVENC".into()
    } else if n.contains("amd") {
        "AMD AMF".into()
    } else {
        nombre_mft.chars().take(30).collect()
    }
}

pub struct EncoderMf {
    ancho: usize,
    alto: usize,
    activacion: IMFActivate,
    transformada: IMFTransform,
    eventos: Option<IMFMediaEventGenerator>,
    codec: Option<ICodecAPI>,
    /// Peticiones de entrada pendientes (MFT asíncrono).
    entradas_pedidas: u32,
    /// El MFT entrega sus propias muestras de salida.
    da_muestras: bool,
    tamano_salida: u32,
    nv12: Vec<u8>,
    numero: i64,
    duracion: i64,
    hilos: usize,
    nombre: String,
    /// Tipo de salida H.264 negociado, para volver a fijarlo si el MFT lo renegocia.
    tipo_salida: IMFMediaType,
}

// SAFETY: los objetos se crean en el apartamento multihilo (MTA) y los MFT de hardware se
// pueden usar desde cualquier hilo del MTA; la sesión usa el encoder de un hilo a la vez.
unsafe impl Send for EncoderMf {}

impl EncoderMf {
    pub fn nuevo(ancho_fb: u16, alto_fb: u16, config: &ConfigVideo) -> Result<Self, ErrorEncoder> {
        let (ancho, alto) = dimensiones_codificables(ancho_fb, alto_fb);
        if ancho < 16 || alto < 16 {
            return Err(ErrorEncoder(format!(
                "resolución demasiado pequeña: {ancho_fb}x{alto_fb}"
            )));
        }
        let fps = u32::from(config.fps_maximo.max(1));
        // SAFETY: inicialización de COM y Media Foundation; se cuentan y se liberan en Drop.
        unsafe {
            // Si el hilo ya está en otro modo, sigue valiendo el MTA implícito del proceso.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| error("iniciar", e))?;
        }
        let resultado = Self::crear(ancho, alto, fps, config);
        if resultado.is_err() {
            // SAFETY: equilibra el MFStartup de arriba.
            unsafe {
                let _ = MFShutdown();
            }
        }
        resultado
    }

    fn crear(ancho: u16, alto: u16, fps: u32, config: &ConfigVideo) -> Result<Self, ErrorEncoder> {
        let salida = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let entrada = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let mut lista: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut cantidad = 0u32;
        // SAFETY: MFTEnumEx llena `lista` con `cantidad` activaciones que se liberan abajo.
        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&entrada),
                Some(&salida),
                &mut lista,
                &mut cantidad,
            )
            .map_err(|e| error("buscar encoders", e))?;
        }
        let activaciones: Vec<IMFActivate> = if lista.is_null() {
            Vec::new()
        } else {
            // SAFETY: `lista` apunta a `cantidad` elementos; se toman (sin copiar la cuenta
            // de referencias) y se libera el arreglo.
            unsafe {
                let v = (0..cantidad as usize)
                    .filter_map(|i| std::ptr::read(lista.add(i)))
                    .collect();
                CoTaskMemFree(Some(lista as *const _));
                v
            }
        };
        if activaciones.is_empty() {
            return Err(ErrorEncoder(
                "no hay encoder H.264 por hardware en este equipo".into(),
            ));
        }
        let mut ultimo = ErrorEncoder("ningún encoder por hardware arrancó".into());
        for activacion in activaciones {
            match Self::configurar(activacion, ancho, alto, fps, config) {
                Ok(e) => return Ok(e),
                Err(e) => {
                    tracing::warn!("{e}");
                    ultimo = e;
                }
            }
        }
        Err(ultimo)
    }

    fn configurar(
        activacion: IMFActivate,
        ancho: u16,
        alto: u16,
        fps: u32,
        config: &ConfigVideo,
    ) -> Result<Self, ErrorEncoder> {
        // SAFETY: llamadas COM sobre objetos válidos creados aquí; los punteros de salida
        // son locales.
        unsafe {
            let nombre_mft = {
                let mut texto = PWSTR::null();
                let mut largo = 0u32;
                if activacion
                    .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut texto, &mut largo)
                    .is_ok()
                    && !texto.is_null()
                {
                    let n = texto.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(texto.0 as *const _));
                    n
                } else {
                    "desconocido".into()
                }
            };
            let transformada: IMFTransform = activacion
                .ActivateObject()
                .map_err(|e| error(&format!("activar «{nombre_mft}»"), e))?;
            let encoder = Self::preparar(
                &activacion,
                transformada,
                &nombre_mft,
                ancho,
                alto,
                fps,
                config,
            );
            if encoder.is_err() {
                let _ = activacion.ShutdownObject();
            }
            encoder
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn preparar(
        activacion: &IMFActivate,
        transformada: IMFTransform,
        nombre_mft: &str,
        ancho: u16,
        alto: u16,
        fps: u32,
        config: &ConfigVideo,
    ) -> Result<Self, ErrorEncoder> {
        let (w, h) = (u32::from(ancho), u32::from(alto));
        // SAFETY: (toda la función) llamadas COM sobre `transformada`, válida.
        unsafe {
            let atributos = transformada.GetAttributes().ok();
            let asincrono = atributos
                .as_ref()
                .and_then(|a| a.GetUINT32(&MF_TRANSFORM_ASYNC).ok())
                .unwrap_or(0)
                != 0;
            if let Some(a) = &atributos {
                if asincrono {
                    a.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .map_err(|e| error("desbloquear el MFT asíncrono", e))?;
                }
                let _ = a.SetUINT32(&MF_LOW_LATENCY, 1);
            }

            // Baja latencia, bitrate variable con tope (con la pantalla quieta no gasta red;
            // CBR rellenaba hasta ~1 Mbps), sin cuadros B y GOP largo (los keyframes se
            // piden a demanda). Si el encoder no admite algún ajuste, sigue con su valor.
            let codec: Option<ICodecAPI> = transformada.cast().ok();
            if let Some(c) = &codec {
                let bitrate = config.bitrate_kbps.saturating_mul(1000);
                let _ = c.SetValue(&CODECAPI_AVLowLatencyMode, &variante_bool(true));
                let _ = c.SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &variante_u32(eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32),
                );
                let _ = c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &variante_u32(bitrate));
                let _ = c.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &variante_u32(bitrate));
                let _ = c.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &variante_u32(0));
                let _ = c.SetValue(&CODECAPI_AVEncMPVGOPSize, &variante_u32(fps * 3));
            }

            // Primero la salida (H.264), luego la entrada (NV12), como pide el MFT.
            let salida = MFCreateMediaType().map_err(|e| error("tipo de salida", e))?;
            salida
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetUINT32(&MF_MT_AVG_BITRATE, config.bitrate_kbps.saturating_mul(1000))
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetUINT64(&MF_MT_FRAME_SIZE, par(w, h))
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetUINT64(&MF_MT_FRAME_RATE, par(fps, 1))
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par(1, 1))
                .map_err(|e| error("tipo de salida", e))?;
            salida
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| error("tipo de salida", e))?;
            // Baseline como VAAPI y OpenH264; si el encoder no lo admite, Main.
            salida
                .SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)
                .map_err(|e| error("tipo de salida", e))?;
            if transformada.SetOutputType(0, &salida, 0).is_err() {
                salida
                    .SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32)
                    .map_err(|e| error("tipo de salida", e))?;
                transformada
                    .SetOutputType(0, &salida, 0)
                    .map_err(|e| error(&format!("«{nombre_mft}» no acepta H.264 {w}x{h}"), e))?;
            }

            // El tipo NV12 que propone el MFT (trae sus propios atributos) y si no, uno nuevo.
            let mut propuesto = None;
            for i in 0..32 {
                match transformada.GetInputAvailableType(0, i) {
                    Ok(t)
                        if t.GetGUID(&MF_MT_SUBTYPE)
                            .is_ok_and(|g| g == MFVideoFormat_NV12) =>
                    {
                        propuesto = Some(t);
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let entrada = match propuesto {
                Some(t) => t,
                None => MFCreateMediaType().map_err(|e| error("tipo de entrada", e))?,
            };
            entrada
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetUINT64(&MF_MT_FRAME_SIZE, par(w, h))
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetUINT64(&MF_MT_FRAME_RATE, par(fps, 1))
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par(1, 1))
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| error("tipo de entrada", e))?;
            entrada
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, w)
                .map_err(|e| error("tipo de entrada", e))?;
            transformada
                .SetInputType(0, &entrada, 0)
                .map_err(|e| error(&format!("«{nombre_mft}» no acepta NV12 {w}x{h}"), e))?;

            let info = transformada
                .GetOutputStreamInfo(0)
                .map_err(|e| error("información de salida", e))?;
            let da_muestras = info.dwFlags
                & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0)
                    as u32
                != 0;

            let eventos: Option<IMFMediaEventGenerator> = if asincrono {
                transformada.cast().ok()
            } else {
                None
            };
            if asincrono && eventos.is_none() {
                return Err(ErrorEncoder(format!(
                    "«{nombre_mft}» es asíncrono pero no da eventos"
                )));
            }
            transformada
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| error("empezar", e))?;
            transformada
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| error("empezar", e))?;

            let hilos = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(HILOS_MAXIMOS);
            let nombre = format!("Media Foundation (GPU · {})", marca(nombre_mft));
            tracing::info!(
                "encoder {nombre} listo: {w}x{h}, {} kbps (MFT «{nombre_mft}»)",
                config.bitrate_kbps
            );
            Ok(Self {
                ancho: w as usize,
                alto: h as usize,
                activacion: activacion.clone(),
                transformada,
                eventos,
                codec,
                entradas_pedidas: 0,
                da_muestras,
                tamano_salida: info.cbSize.max(1024 * 1024),
                nv12: vec![0; w as usize * h as usize * 3 / 2],
                numero: 0,
                duracion: SEGUNDO_MF / i64::from(fps),
                hilos,
                nombre,
                tipo_salida: salida,
            })
        }
    }

    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    pub fn cargar(&mut self, fb: &Framebuffer) -> Result<(), ErrorEncoder> {
        if dimensiones_codificables(fb.ancho, fb.alto) != (self.ancho as u16, self.alto as u16) {
            return Err(ErrorEncoder(
                "el framebuffer cambió de tamaño; recrear el encoder".into(),
            ));
        }
        let (w, h) = (self.ancho, self.alto);
        let (y, uv) = self.nv12.split_at_mut(w * h);
        bgrx_a_nv12(
            &fb.datos,
            fb.ancho as usize * 4,
            w,
            h,
            Plano { datos: y, paso: w },
            Plano { datos: uv, paso: w },
            self.hilos,
        )
        .map_err(|e| ErrorEncoder(format!("convertir a YUV: {e}")))
    }

    pub fn forzar_keyframe(&mut self) {
        if let Some(c) = &self.codec {
            // SAFETY: ajuste de la interfaz de códec del MFT, válida.
            let _ = unsafe { c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &variante_u32(1)) };
        }
    }

    pub fn codificar_cargado(&mut self) -> Result<(Vec<PaqueteH264>, Desglose), ErrorEncoder> {
        let t0 = Instant::now();
        let mut paquetes = Vec::new();
        // SAFETY: (todo el bloque) llamadas COM sobre los objetos del encoder.
        unsafe {
            let muestra = self.muestra_entrada()?;
            if self.eventos.is_some() {
                // Asíncrono: hay que esperar a que pida entrada.
                while self.entradas_pedidas == 0 {
                    self.atender_evento(&mut paquetes, t0)?;
                }
                self.transformada
                    .ProcessInput(0, &muestra, 0)
                    .map_err(|e| error("entregar el frame", e))?;
                self.entradas_pedidas -= 1;
                // La salida de este frame llega enseguida (baja latencia, sin cuadros B).
                let antes = paquetes.len();
                while paquetes.len() == antes {
                    self.atender_evento(&mut paquetes, t0)?;
                }
            } else {
                self.transformada
                    .ProcessInput(0, &muestra, 0)
                    .map_err(|e| error("entregar el frame", e))?;
                while let Some(p) = self.sacar_salida()? {
                    paquetes.push(p);
                }
            }
        }
        self.numero += 1;
        Ok((
            paquetes,
            Desglose {
                codificacion: t0.elapsed(),
            },
        ))
    }

    /// Copia el NV12 a un búfer de memoria y lo envuelve en una muestra.
    unsafe fn muestra_entrada(&self) -> Result<IMFSample, ErrorEncoder> {
        // SAFETY: el búfer se bloquea, se copia dentro de su capacidad y se desbloquea.
        unsafe {
            let largo = self.nv12.len() as u32;
            let bufer = MFCreateMemoryBuffer(largo).map_err(|e| error("búfer de entrada", e))?;
            let mut destino: *mut u8 = std::ptr::null_mut();
            let mut capacidad = 0u32;
            bufer
                .Lock(&mut destino, Some(&mut capacidad), None)
                .map_err(|e| error("búfer de entrada", e))?;
            if destino.is_null() || capacidad < largo {
                let _ = bufer.Unlock();
                return Err(ErrorEncoder("búfer de entrada demasiado chico".into()));
            }
            std::ptr::copy_nonoverlapping(self.nv12.as_ptr(), destino, self.nv12.len());
            bufer.Unlock().map_err(|e| error("búfer de entrada", e))?;
            bufer
                .SetCurrentLength(largo)
                .map_err(|e| error("búfer de entrada", e))?;
            let muestra = MFCreateSample().map_err(|e| error("muestra de entrada", e))?;
            muestra
                .AddBuffer(&bufer)
                .map_err(|e| error("muestra de entrada", e))?;
            muestra
                .SetSampleTime(self.numero * self.duracion)
                .map_err(|e| error("muestra de entrada", e))?;
            muestra
                .SetSampleDuration(self.duracion)
                .map_err(|e| error("muestra de entrada", e))?;
            Ok(muestra)
        }
    }

    /// Atiende un evento del MFT asíncrono: pide entrada o tiene salida.
    unsafe fn atender_evento(
        &mut self,
        paquetes: &mut Vec<PaqueteH264>,
        t0: Instant,
    ) -> Result<(), ErrorEncoder> {
        let Some(eventos) = &self.eventos else {
            return Ok(());
        };
        // SAFETY: lectura de eventos del generador del MFT.
        let evento = unsafe {
            loop {
                match eventos.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                    Ok(e) => break e,
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                        if t0.elapsed() > ESPERA_SALIDA {
                            return Err(ErrorEncoder(
                                "el encoder por hardware no respondió".into(),
                            ));
                        }
                        // La GPU tarda unos ms: se cede el hilo sin dormir de más.
                        if t0.elapsed() < Duration::from_millis(3) {
                            std::thread::yield_now();
                        } else {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                    Err(e) => return Err(error("leer eventos", e)),
                }
            }
        };
        // SAFETY: consulta del tipo del evento recibido.
        let tipo = unsafe { evento.GetType() }.map_err(|e| error("leer eventos", e))?;
        if tipo == METransformNeedInput.0 as u32 {
            self.entradas_pedidas += 1;
        } else if tipo == METransformHaveOutput.0 as u32 {
            // SAFETY: el MFT avisó que tiene salida.
            if let Some(p) = unsafe { self.sacar_salida() }? {
                paquetes.push(p);
            }
        }
        Ok(())
    }

    /// Una salida del MFT, o `None` si necesita más entrada.
    unsafe fn sacar_salida(&mut self) -> Result<Option<PaqueteH264>, ErrorEncoder> {
        // SAFETY: (todo) ProcessOutput con una muestra propia o del MFT; los campos
        // ManuallyDrop se liberan explícitamente.
        unsafe {
            for _ in 0..2 {
                let muestra_propia = if self.da_muestras {
                    None
                } else {
                    let b = MFCreateMemoryBuffer(self.tamano_salida)
                        .map_err(|e| error("búfer de salida", e))?;
                    let m = MFCreateSample().map_err(|e| error("muestra de salida", e))?;
                    m.AddBuffer(&b).map_err(|e| error("muestra de salida", e))?;
                    Some(m)
                };
                let mut salida = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(muestra_propia),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                }];
                let mut estado = 0u32;
                let r = self.transformada.ProcessOutput(0, &mut salida, &mut estado);
                let muestra = ManuallyDrop::take(&mut salida[0].pSample);
                drop(ManuallyDrop::take(&mut salida[0].pEvents));
                match r {
                    Ok(()) => {
                        let Some(muestra) = muestra else {
                            return Ok(None);
                        };
                        return Self::paquete(&muestra).map(Some);
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                    // El encoder renegocia el formato de salida (Intel lo hace en el primer
                    // frame): se vuelve a fijar el tipo completo. Si es asíncrono, la salida
                    // llegará con el siguiente aviso METransformHaveOutput.
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        if self
                            .transformada
                            .SetOutputType(0, &self.tipo_salida, 0)
                            .is_err()
                        {
                            let tipo = self
                                .transformada
                                .GetOutputAvailableType(0, 0)
                                .map_err(|e| error("nuevo tipo de salida", e))?;
                            self.transformada
                                .SetOutputType(0, &tipo, 0)
                                .map_err(|e| error("nuevo tipo de salida", e))?;
                        }
                        if self.eventos.is_some() {
                            return Ok(None);
                        }
                    }
                    Err(e) => return Err(error("sacar el frame", e)),
                }
            }
            Ok(None)
        }
    }

    unsafe fn paquete(muestra: &IMFSample) -> Result<PaqueteH264, ErrorEncoder> {
        // SAFETY: el búfer contiguo se bloquea, se copia su largo actual y se desbloquea.
        unsafe {
            let clave = muestra
                .GetUINT32(&MFSampleExtension_CleanPoint)
                .unwrap_or(0)
                != 0;
            let bufer = muestra
                .ConvertToContiguousBuffer()
                .map_err(|e| error("búfer de salida", e))?;
            let mut origen: *mut u8 = std::ptr::null_mut();
            let mut largo = 0u32;
            bufer
                .Lock(&mut origen, None, Some(&mut largo))
                .map_err(|e| error("búfer de salida", e))?;
            let datos = if origen.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(origen, largo as usize).to_vec()
            };
            let _ = bufer.Unlock();
            Ok(PaqueteH264 { datos, clave })
        }
    }
}

impl Drop for EncoderMf {
    fn drop(&mut self) {
        // SAFETY: cierre ordenado del MFT y equilibrio del MFStartup de `nuevo`.
        unsafe {
            let _ = self
                .transformada
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self
                .transformada
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.activacion.ShutdownObject();
            let _ = MFShutdown();
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use openh264::formats::YUVSource;

    /// Codifica 60 frames con la GPU y los decodifica con OpenH264: el flujo debe ser
    /// H.264 válido, del tamaño pedido y empezar con un keyframe. Sin encoder por hardware
    /// la prueba se omite.
    #[test]
    fn codifica_video_que_openh264_decodifica() {
        let config = ConfigVideo::default();
        let (ancho, alto) = (1280u16, 720u16);
        let mut encoder = match EncoderMf::nuevo(ancho, alto, &config) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("prueba omitida: {e}");
                return;
            }
        };
        eprintln!("encoder: {}", encoder.nombre());
        let mut fb = Framebuffer::nuevo(ancho, alto);
        let mut decoder = openh264::decoder::Decoder::new().unwrap();
        let (mut paquetes, mut claves, mut decodificados) = (0, 0, 0);
        let mut primero_clave = None;
        let mut tiempos = Vec::new();
        for n in 0..60usize {
            // Una franja que se mueve: obliga a codificar algo distinto en cada frame.
            for (i, px) in fb.datos.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = i % ancho as usize;
                let v = if (x + n * 8) % 256 < 128 { 230 } else { 20 };
                px.copy_from_slice(&[v, (x % 256) as u8, 255 - v, 255]);
            }
            if n == 30 {
                encoder.forzar_keyframe();
            }
            encoder.cargar(&fb).unwrap();
            let (salida, desglose) = match encoder.codificar_cargado() {
                Ok(r) => r,
                Err(e) => panic!("frame {n}: {e}"),
            };
            tiempos.push(desglose.codificacion.as_secs_f64() * 1000.0);
            for p in salida {
                paquetes += 1;
                claves += usize::from(p.clave);
                primero_clave.get_or_insert(p.clave);
                if let Some(imagen) = decoder.decode(&p.datos).unwrap() {
                    assert_eq!(imagen.dimensions(), (ancho as usize, alto as usize));
                    decodificados += 1;
                }
            }
        }
        tiempos.sort_by(f64::total_cmp);
        eprintln!(
            "paquetes {paquetes}, claves {claves}, decodificados {decodificados}, ms p50 {:.2} p95 {:.2}",
            tiempos[tiempos.len() / 2],
            tiempos[tiempos.len() * 95 / 100]
        );
        assert_eq!(primero_clave, Some(true), "el primer frame es un keyframe");
        assert!(paquetes >= 58, "casi un paquete por frame: {paquetes}");
        assert!(claves >= 2, "el keyframe pedido llegó: {claves}");
        assert!(
            decodificados >= 58,
            "OpenH264 decodifica el flujo: {decodificados}"
        );
    }
}
