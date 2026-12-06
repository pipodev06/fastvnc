//! Tipos de mensaje y sus validaciones semánticas.

use serde::{Deserialize, Serialize};

/// Dimensión máxima aceptada (ancho o alto) en píxeles.
pub const DIMENSION_MAXIMA: u16 = 8192;
/// Lado máximo de la imagen del cursor.
pub const CURSOR_MAXIMO: u16 = 256;
/// Largo máximo de textos (nombre de equipo, motivos, errores).
pub const TEXTO_MAXIMO: usize = 256;
/// Largo máximo de la contraseña.
pub const CONTRASENA_MAXIMA: usize = 256;
/// Tamaño máximo del texto del portapapeles, en bytes UTF-8 (1 MiB).
pub const PORTAPAPELES_MAXIMO: usize = 1024 * 1024;

/// Botones del mouse como máscara de bits.
pub mod botones {
    pub const IZQUIERDO: u8 = 1;
    pub const CENTRAL: u8 = 1 << 1;
    pub const DERECHO: u8 = 1 << 2;
}

/// Bits de `Hola.capacidades` que anuncia el servidor. Un visor que no conoce un bit lo
/// ignora; un servidor anterior los envía en 0 y el visor muestra "No disponible".
pub mod capacidades {
    /// Aplica `AjusteCalidad` durante la sesión.
    pub const CALIDAD_EN_VIVO: u32 = 1;
    /// La pantalla es una VM leída por VNC (en la práctica, Linux en QEMU).
    pub const FUENTE_VNC: u32 = 1 << 1;
    /// La pantalla es el escritorio de un equipo Windows.
    pub const FUENTE_WINDOWS: u32 = 1 << 2;
    /// La pantalla es el escritorio X11 de un equipo Linux.
    pub const FUENTE_X11: u32 = 1 << 3;
    /// Comparte el portapapeles de texto en los dos sentidos.
    pub const PORTAPAPELES: u32 = 1 << 4;
    /// En "Automática", el servidor adapta fps y calidad a la red (ADR-018).
    pub const CALIDAD_ADAPTATIVA: u32 = 1 << 5;
    /// Estadísticas del servidor una vez por segundo (ADR-026). El visor lo anuncia en su
    /// `Hola` para recibirlas; el servidor, en el suyo, para indicar que las envía.
    pub const ESTADISTICAS: u32 = 1 << 6;
    /// Lista de monitores y cambio de monitor en la sesión (ADR-028). Igual que
    /// `ESTADISTICAS`: el visor lo pide en su `Hola` y el servidor lo confirma en el suyo.
    pub const MONITORES: u32 = 1 << 7;
    /// Recibe archivos del visor (ADR-029). En los dos `Hola`, como `ESTADISTICAS`.
    pub const ARCHIVOS: u32 = 1 << 8;
    /// Explora carpetas y entrega archivos al visor (ADR-030). En los dos `Hola`.
    pub const EXPLORAR: u32 = 1 << 9;
    /// Pausa y reanuda el vídeo con `PausarVideo` (ADR-036). En los dos `Hola`.
    pub const PAUSA_VIDEO: u32 = 1 << 10;
}

/// Largo máximo de una ruta del equipo remoto, en bytes UTF-8.
pub const RUTA_MAXIMA: usize = 1024;
/// Entradas máximas de un listado de carpeta (el resto se recorta).
pub const ENTRADAS_MAXIMAS: usize = 2000;

/// Largo máximo del nombre de un archivo enviado, en bytes UTF-8.
pub const NOMBRE_ARCHIVO_MAXIMO: usize = 255;
/// Tamaño máximo de un bloque de archivo.
pub const BLOQUE_ARCHIVO_MAXIMO: usize = 256 * 1024;

/// Máximo de monitores en `ListaMonitores`.
pub const MONITORES_MAXIMO: usize = 16;
/// Largo máximo del nombre de un monitor.
pub const NOMBRE_MONITOR_MAXIMO: usize = 64;

/// Largo máximo del nombre del codificador en las estadísticas.
pub const CODIFICADOR_MAXIMO: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hola {
    pub version: u16,
    pub nombre: String,
    /// Bits de [`capacidades`] (el visor envía 0).
    pub capacidades: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Autenticar {
    pub contrasena: String,
}

// La contraseña nunca debe aparecer en logs.
impl std::fmt::Debug for Autenticar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Autenticar { contrasena: \"***\" }")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultadoAuth {
    pub aceptado: bool,
    /// Mensaje genérico para el usuario; nunca detalles internos.
    pub mensaje: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolucion {
    pub ancho: u16,
    pub alto: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InicioSesion {
    pub resolucion: Resolucion,
    pub fps_objetivo: u16,
    /// Nombre descriptivo de la pantalla remota (por ejemplo, el de la VM).
    pub nombre_pantalla: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameVideo {
    pub numero: u64,
    /// Momento de captura en microsegundos (reloj monotónico del servidor).
    pub marca_us: u64,
    pub clave: bool,
    /// Unidades NAL H.264 en formato Annex B.
    #[serde(with = "serde_bytes")]
    pub datos: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormaCursor {
    pub ancho: u16,
    pub alto: u16,
    pub punto_x: u16,
    pub punto_y: u16,
    /// Píxeles RGBA (ancho * alto * 4 bytes).
    #[serde(with = "serde_bytes")]
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PosicionCursor {
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tecla {
    /// Scancode XT (Set 1); las teclas extendidas llevan el prefijo 0xE0 en el byte alto (0xE0xx).
    pub scancode: u16,
    pub presionada: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mouse {
    pub x: u16,
    pub y: u16,
    /// Máscara de [`botones`].
    pub botones: u8,
    /// Pasos de rueda vertical: positivo hacia arriba.
    pub rueda_vertical: i8,
    /// Pasos de rueda horizontal: positivo hacia la derecha.
    pub rueda_horizontal: i8,
}

/// Nivel de calidad pedido por el visor. El servidor lo traduce a parámetros de su
/// encoder (QP o bitrate) y a un límite de fps, partiendo de su configuración.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NivelCalidad {
    /// La configuración del servidor, sin cambios.
    Automatica,
    /// Más nitidez y más ancho de banda.
    Alta,
    /// Menos ancho de banda, hasta 30 fps.
    Equilibrada,
    /// Mínimo ancho de banda, hasta 15 fps (redes lentas).
    Baja,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AjusteCalidad {
    pub nivel: NivelCalidad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    /// Marca del emisor; el receptor la devuelve tal cual en `Pong`.
    pub marca_us: u64,
}

/// Texto del portapapeles; viaja en los dos sentidos durante la sesión.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portapapeles {
    pub texto: String,
}

// El contenido del portapapeles puede ser privado: en los logs solo su tamaño.
impl std::fmt::Debug for Portapapeles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Portapapeles {{ {} bytes }}", self.texto.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoMonitor {
    /// Por ejemplo "DISPLAY1" o "HDMI-1".
    pub nombre: String,
    pub ancho: u16,
    pub alto: u16,
    pub principal: bool,
}

/// Monitores del equipo remoto y cuál se ve. Se envía al iniciar la sesión, tras un
/// cambio de monitor y cuando cambia la configuración de pantallas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListaMonitores {
    pub monitores: Vec<InfoMonitor>,
    /// Índice del monitor que se está enviando.
    pub actual: u8,
    /// Vacío, o por qué no se pudo cambiar al monitor pedido.
    pub aviso: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElegirMonitor {
    pub indice: u8,
}

/// El visor deja de ver la sesión (pestaña oculta) o vuelve a verla. Mientras está pausada,
/// el servidor no codifica ni envía vídeo; al reanudar manda un keyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausarVideo {
    pub pausado: bool,
}

/// El visor quiere enviar un archivo. El servidor contesta con `ArchivoRespuesta`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoInicio {
    pub id: u32,
    /// Solo el nombre, sin carpetas (el servidor lo limpia igualmente).
    pub nombre: String,
    pub tamano: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoRespuesta {
    pub id: u32,
    pub aceptado: bool,
    /// Por qué se rechazó (vacío si se aceptó).
    pub motivo: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoBloque {
    pub id: u32,
    /// Posición del bloque en el archivo: deben llegar en orden.
    pub desplazamiento: u64,
    #[serde(with = "serde_bytes")]
    pub datos: Vec<u8>,
}

// El contenido puede ser privado: en los logs solo su tamaño.
impl std::fmt::Debug for ArchivoBloque {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ArchivoBloque {{ id: {}, desplazamiento: {}, {} bytes }}",
            self.id,
            self.desplazamiento,
            self.datos.len()
        )
    }
}

/// Bytes recibidos y escritos hasta ahora: progreso y control de flujo del visor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoAvance {
    pub id: u32,
    pub recibido: u64,
}

/// Último mensaje del visor para un archivo: el servidor comprueba el SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoFin {
    pub id: u32,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoResultado {
    pub id: u32,
    pub correcto: bool,
    /// Si es correcto, el nombre con que quedó guardado; si no, el motivo.
    pub detalle: String,
}

/// Cualquiera de los dos lados abandona el envío; el servidor borra lo parcial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivoCancelar {
    pub id: u32,
}

/// El visor pide el contenido de una carpeta. Ruta vacía: las carpetas de inicio
/// (Escritorio, Documentos, Descargas, carpeta del usuario y unidades).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListarCarpeta {
    pub id: u32,
    pub ruta: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntradaCarpeta {
    pub nombre: String,
    pub carpeta: bool,
    pub tamano: u64,
    /// Segundos desde 1970 (0 si no se sabe).
    pub modificado: u64,
    /// Ruta completa; solo en las carpetas de inicio (vacía en un listado normal).
    pub destino: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContenidoCarpeta {
    pub id: u32,
    /// Ruta listada, tal como la ve el servidor (vacía para las carpetas de inicio).
    pub ruta: String,
    /// Carpeta superior, si la hay.
    pub padre: Option<String>,
    pub entradas: Vec<EntradaCarpeta>,
    /// Había más de `ENTRADAS_MAXIMAS` entradas.
    pub recortada: bool,
    /// Motivo si no se pudo listar (vacío si fue bien).
    pub error: String,
}

/// El visor pide un archivo: el servidor responde con `ArchivoInicio` y el mismo `id`, o
/// con `ArchivoResultado` fallido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PedirArchivo {
    pub id: u32,
    pub ruta: String,
}

/// Lo que mide el servidor, una vez por segundo (solo si el visor anunció
/// [`capacidades::ESTADISTICAS`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadisticasServidor {
    /// Frames enviados por segundo, ×10.
    pub fps_x10: u16,
    /// Video enviado, en kbps.
    pub kbps: u32,
    /// Media por frame: conversión de la imagen a YUV, en µs.
    pub conversion_us: u32,
    /// Media por frame: codificación H.264, en µs.
    pub codificacion_us: u32,
    /// Por ejemplo "VAAPI (GPU)" u "OpenH264 (CPU)".
    pub codificador: String,
    /// Configuración de video vigente.
    pub fps_maximo: u16,
    pub qp: u8,
    pub bitrate_kbps: u32,
    /// Escalón de la calidad adaptativa (0 = la máxima); `None` con un nivel elegido a mano.
    pub escalon: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adios {
    pub motivo: String,
}

/// Todos los mensajes del protocolo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mensaje {
    Hola(Hola),
    Autenticar(Autenticar),
    ResultadoAuth(ResultadoAuth),
    InicioSesion(InicioSesion),
    FrameVideo(FrameVideo),
    CambioResolucion(Resolucion),
    FormaCursor(FormaCursor),
    PosicionCursor(PosicionCursor),
    Tecla(Tecla),
    Mouse(Mouse),
    PedirKeyframe,
    AjusteCalidad(AjusteCalidad),
    Ping(Ping),
    Pong(Ping),
    Adios(Adios),
    Portapapeles(Portapapeles),
    EstadisticasServidor(EstadisticasServidor),
    ListaMonitores(ListaMonitores),
    ElegirMonitor(ElegirMonitor),
    PausarVideo(PausarVideo),
    ArchivoInicio(ArchivoInicio),
    ArchivoRespuesta(ArchivoRespuesta),
    ArchivoBloque(ArchivoBloque),
    ArchivoAvance(ArchivoAvance),
    ArchivoFin(ArchivoFin),
    ArchivoResultado(ArchivoResultado),
    ArchivoCancelar(ArchivoCancelar),
    ListarCarpeta(ListarCarpeta),
    ContenidoCarpeta(ContenidoCarpeta),
    PedirArchivo(PedirArchivo),
}

/// Identificador de tipo en la cabecera de cada mensaje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TipoMensaje {
    Hola = 1,
    Autenticar = 2,
    ResultadoAuth = 3,
    InicioSesion = 4,
    FrameVideo = 5,
    CambioResolucion = 6,
    FormaCursor = 7,
    PosicionCursor = 8,
    Tecla = 9,
    Mouse = 10,
    PedirKeyframe = 11,
    AjusteCalidad = 12,
    Ping = 13,
    Pong = 14,
    Adios = 15,
    Portapapeles = 16,
    EstadisticasServidor = 17,
    ListaMonitores = 18,
    ElegirMonitor = 19,
    ArchivoInicio = 20,
    ArchivoRespuesta = 21,
    ArchivoBloque = 22,
    ArchivoAvance = 23,
    ArchivoFin = 24,
    ArchivoResultado = 25,
    ArchivoCancelar = 26,
    ListarCarpeta = 27,
    ContenidoCarpeta = 28,
    PedirArchivo = 29,
    PausarVideo = 30,
}

impl TipoMensaje {
    pub fn desde_byte(b: u8) -> Option<Self> {
        use TipoMensaje::*;
        Some(match b {
            1 => Hola,
            2 => Autenticar,
            3 => ResultadoAuth,
            4 => InicioSesion,
            5 => FrameVideo,
            6 => CambioResolucion,
            7 => FormaCursor,
            8 => PosicionCursor,
            9 => Tecla,
            10 => Mouse,
            11 => PedirKeyframe,
            12 => AjusteCalidad,
            13 => Ping,
            14 => Pong,
            15 => Adios,
            16 => Portapapeles,
            17 => EstadisticasServidor,
            18 => ListaMonitores,
            19 => ElegirMonitor,
            20 => ArchivoInicio,
            21 => ArchivoRespuesta,
            22 => ArchivoBloque,
            23 => ArchivoAvance,
            24 => ArchivoFin,
            25 => ArchivoResultado,
            26 => ArchivoCancelar,
            27 => ListarCarpeta,
            28 => ContenidoCarpeta,
            29 => PedirArchivo,
            30 => PausarVideo,
            _ => return None,
        })
    }

    /// Longitud máxima del cuerpo para este tipo.
    pub fn longitud_maxima(self) -> u32 {
        match self {
            TipoMensaje::FrameVideo => 8 * 1024 * 1024,
            // 256x256 RGBA + cabecera
            TipoMensaje::FormaCursor => 256 * 256 * 4 + 64,
            // Texto + prefijo de longitud (varint de hasta 5 bytes).
            TipoMensaje::Portapapeles => PORTAPAPELES_MAXIMO as u32 + 8,
            // Bloque + id, desplazamiento y prefijo de longitud (varints).
            TipoMensaje::ArchivoBloque => BLOQUE_ARCHIVO_MAXIMO as u32 + 32,
            // Cada entrada: nombre, destino y números con sus prefijos.
            TipoMensaje::ContenidoCarpeta => {
                (ENTRADAS_MAXIMAS * (NOMBRE_ARCHIVO_MAXIMO + RUTA_MAXIMA + 40)
                    + 3 * RUTA_MAXIMA
                    + TEXTO_MAXIMO
                    + 64) as u32
            }
            _ => 4096,
        }
    }
}

impl Mensaje {
    pub fn tipo(&self) -> TipoMensaje {
        match self {
            Mensaje::Hola(_) => TipoMensaje::Hola,
            Mensaje::Autenticar(_) => TipoMensaje::Autenticar,
            Mensaje::ResultadoAuth(_) => TipoMensaje::ResultadoAuth,
            Mensaje::InicioSesion(_) => TipoMensaje::InicioSesion,
            Mensaje::FrameVideo(_) => TipoMensaje::FrameVideo,
            Mensaje::CambioResolucion(_) => TipoMensaje::CambioResolucion,
            Mensaje::FormaCursor(_) => TipoMensaje::FormaCursor,
            Mensaje::PosicionCursor(_) => TipoMensaje::PosicionCursor,
            Mensaje::Tecla(_) => TipoMensaje::Tecla,
            Mensaje::Mouse(_) => TipoMensaje::Mouse,
            Mensaje::PedirKeyframe => TipoMensaje::PedirKeyframe,
            Mensaje::AjusteCalidad(_) => TipoMensaje::AjusteCalidad,
            Mensaje::Ping(_) => TipoMensaje::Ping,
            Mensaje::Pong(_) => TipoMensaje::Pong,
            Mensaje::Adios(_) => TipoMensaje::Adios,
            Mensaje::Portapapeles(_) => TipoMensaje::Portapapeles,
            Mensaje::EstadisticasServidor(_) => TipoMensaje::EstadisticasServidor,
            Mensaje::ListaMonitores(_) => TipoMensaje::ListaMonitores,
            Mensaje::ElegirMonitor(_) => TipoMensaje::ElegirMonitor,
            Mensaje::PausarVideo(_) => TipoMensaje::PausarVideo,
            Mensaje::ArchivoInicio(_) => TipoMensaje::ArchivoInicio,
            Mensaje::ArchivoRespuesta(_) => TipoMensaje::ArchivoRespuesta,
            Mensaje::ArchivoBloque(_) => TipoMensaje::ArchivoBloque,
            Mensaje::ArchivoAvance(_) => TipoMensaje::ArchivoAvance,
            Mensaje::ArchivoFin(_) => TipoMensaje::ArchivoFin,
            Mensaje::ArchivoResultado(_) => TipoMensaje::ArchivoResultado,
            Mensaje::ArchivoCancelar(_) => TipoMensaje::ArchivoCancelar,
            Mensaje::ListarCarpeta(_) => TipoMensaje::ListarCarpeta,
            Mensaje::ContenidoCarpeta(_) => TipoMensaje::ContenidoCarpeta,
            Mensaje::PedirArchivo(_) => TipoMensaje::PedirArchivo,
        }
    }

    /// Validaciones semánticas que el formato binario no garantiza.
    pub fn validar(&self) -> Result<(), String> {
        let resolucion_valida = |r: &Resolucion| {
            r.ancho > 0 && r.alto > 0 && r.ancho <= DIMENSION_MAXIMA && r.alto <= DIMENSION_MAXIMA
        };
        match self {
            Mensaje::Hola(h) if h.nombre.len() > TEXTO_MAXIMO => {
                Err("nombre demasiado largo".into())
            }
            Mensaje::Autenticar(a) if a.contrasena.len() > CONTRASENA_MAXIMA => {
                Err("contraseña demasiado larga".into())
            }
            Mensaje::ResultadoAuth(r) if r.mensaje.len() > TEXTO_MAXIMO => {
                Err("mensaje demasiado largo".into())
            }
            Mensaje::InicioSesion(i) if !resolucion_valida(&i.resolucion) => {
                Err("resolución inválida".into())
            }
            Mensaje::InicioSesion(i) if i.nombre_pantalla.len() > TEXTO_MAXIMO => {
                Err("nombre de pantalla demasiado largo".into())
            }
            Mensaje::CambioResolucion(r) if !resolucion_valida(r) => {
                Err("resolución inválida".into())
            }
            Mensaje::FormaCursor(c) => {
                if c.ancho > CURSOR_MAXIMO || c.alto > CURSOR_MAXIMO {
                    return Err("cursor demasiado grande".into());
                }
                if c.rgba.len() != c.ancho as usize * c.alto as usize * 4 {
                    return Err("tamaño de imagen del cursor inconsistente".into());
                }
                if (c.ancho > 0 && c.punto_x >= c.ancho) || (c.alto > 0 && c.punto_y >= c.alto) {
                    return Err("punto activo del cursor fuera de la imagen".into());
                }
                Ok(())
            }
            Mensaje::FrameVideo(f) if f.datos.is_empty() => Err("frame de video vacío".into()),
            Mensaje::Adios(a) if a.motivo.len() > TEXTO_MAXIMO => {
                Err("motivo demasiado largo".into())
            }
            Mensaje::Portapapeles(p) if p.texto.len() > PORTAPAPELES_MAXIMO => {
                Err("texto del portapapeles demasiado largo".into())
            }
            Mensaje::EstadisticasServidor(e) if e.codificador.len() > CODIFICADOR_MAXIMO => {
                Err("nombre del codificador demasiado largo".into())
            }
            Mensaje::ListaMonitores(l) => {
                if l.monitores.len() > MONITORES_MAXIMO {
                    return Err("demasiados monitores".into());
                }
                if !l.monitores.is_empty() && usize::from(l.actual) >= l.monitores.len() {
                    return Err("monitor actual fuera de la lista".into());
                }
                if l.aviso.len() > TEXTO_MAXIMO {
                    return Err("aviso demasiado largo".into());
                }
                for m in &l.monitores {
                    if m.nombre.len() > NOMBRE_MONITOR_MAXIMO {
                        return Err("nombre de monitor demasiado largo".into());
                    }
                    if !resolucion_valida(&Resolucion {
                        ancho: m.ancho,
                        alto: m.alto,
                    }) {
                        return Err("resolución de monitor inválida".into());
                    }
                }
                Ok(())
            }
            Mensaje::ElegirMonitor(e) if usize::from(e.indice) >= MONITORES_MAXIMO => {
                Err("monitor fuera de rango".into())
            }
            Mensaje::ListarCarpeta(l) if l.ruta.len() > RUTA_MAXIMA => {
                Err("ruta demasiado larga".into())
            }
            Mensaje::PedirArchivo(p) if p.ruta.is_empty() || p.ruta.len() > RUTA_MAXIMA => {
                Err("ruta vacía o demasiado larga".into())
            }
            Mensaje::ContenidoCarpeta(c) => {
                if c.ruta.len() > RUTA_MAXIMA
                    || c.padre.as_ref().is_some_and(|p| p.len() > RUTA_MAXIMA)
                    || c.error.len() > TEXTO_MAXIMO
                    || c.entradas.len() > ENTRADAS_MAXIMAS
                {
                    return Err("listado de carpeta fuera de límites".into());
                }
                if c.entradas.iter().any(|e| {
                    e.nombre.is_empty()
                        || e.nombre.len() > NOMBRE_ARCHIVO_MAXIMO
                        || e.destino.len() > RUTA_MAXIMA
                }) {
                    return Err("entrada de carpeta no válida".into());
                }
                Ok(())
            }
            Mensaje::ArchivoInicio(a) => {
                if a.nombre.is_empty() || a.nombre.len() > NOMBRE_ARCHIVO_MAXIMO {
                    return Err("nombre de archivo vacío o demasiado largo".into());
                }
                Ok(())
            }
            Mensaje::ArchivoRespuesta(r) if r.motivo.len() > TEXTO_MAXIMO => {
                Err("motivo demasiado largo".into())
            }
            Mensaje::ArchivoBloque(b)
                if b.datos.is_empty() || b.datos.len() > BLOQUE_ARCHIVO_MAXIMO =>
            {
                Err("bloque de archivo vacío o demasiado grande".into())
            }
            Mensaje::ArchivoResultado(r)
                if r.detalle.len() > TEXTO_MAXIMO + NOMBRE_ARCHIVO_MAXIMO =>
            {
                Err("detalle demasiado largo".into())
            }
            _ => Ok(()),
        }
    }
}
