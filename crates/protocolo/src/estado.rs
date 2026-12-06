//! Máquina de estados: qué mensajes se aceptan en cada fase y en qué dirección.

use crate::VERSION_PROTOCOLO;
use crate::framing::ErrorProtocolo;
use crate::mensajes::{Mensaje, TipoMensaje};

/// Quién envía el mensaje que se valida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direccion {
    VisorAServidor,
    ServidorAVisor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fase {
    /// Esperando el `Hola` del otro extremo.
    Saludo,
    /// Saludo hecho; esperando `Autenticar` (servidor) o `ResultadoAuth` (visor).
    Autenticacion,
    /// Autenticado; el visor espera `InicioSesion`.
    EsperandoInicio,
    /// Sesión activa.
    Sesion,
    /// Se recibió `Adios` o hubo un error.
    Cerrada,
}

impl Fase {
    fn nombre(self) -> &'static str {
        match self {
            Fase::Saludo => "saludo",
            Fase::Autenticacion => "autenticación",
            Fase::EsperandoInicio => "esperando inicio de sesión",
            Fase::Sesion => "sesión",
            Fase::Cerrada => "cerrada",
        }
    }
}

/// Valida el orden de los mensajes **recibidos** por un extremo.
#[derive(Debug)]
pub struct MaquinaEstados {
    /// Dirección de los mensajes que esta máquina recibe.
    entrante: Direccion,
    fase: Fase,
}

impl MaquinaEstados {
    /// Máquina para el servidor: recibe mensajes del visor.
    pub fn para_servidor() -> Self {
        Self {
            entrante: Direccion::VisorAServidor,
            fase: Fase::Saludo,
        }
    }

    /// Máquina para el visor: recibe mensajes del servidor.
    pub fn para_visor() -> Self {
        Self {
            entrante: Direccion::ServidorAVisor,
            fase: Fase::Saludo,
        }
    }

    pub fn fase(&self) -> Fase {
        self.fase
    }

    /// Marca la sesión como cerrada (por ejemplo, tras un error local).
    pub fn cerrar(&mut self) {
        self.fase = Fase::Cerrada;
    }

    /// Acepta o rechaza un mensaje recibido y avanza la fase.
    pub fn recibir(&mut self, mensaje: &Mensaje) -> Result<(), ErrorProtocolo> {
        use TipoMensaje as T;
        let tipo = mensaje.tipo();
        let rechazo = |fase: Fase| ErrorProtocolo::FueraDeOrden {
            tipo,
            fase: fase.nombre(),
        };

        if self.fase == Fase::Cerrada {
            return Err(rechazo(self.fase));
        }
        // Adios es válido en cualquier fase abierta y cierra la sesión.
        if tipo == T::Adios {
            self.fase = Fase::Cerrada;
            return Ok(());
        }

        let siguiente = match (self.entrante, self.fase, tipo) {
            (_, Fase::Saludo, T::Hola) => {
                if let Mensaje::Hola(h) = mensaje
                    && h.version != VERSION_PROTOCOLO
                {
                    self.fase = Fase::Cerrada;
                    return Err(ErrorProtocolo::VersionIncompatible(h.version));
                }
                Fase::Autenticacion
            }
            (Direccion::VisorAServidor, Fase::Autenticacion, T::Autenticar) => Fase::Autenticacion,
            (Direccion::ServidorAVisor, Fase::Autenticacion, T::ResultadoAuth) => match mensaje {
                Mensaje::ResultadoAuth(r) if r.aceptado => Fase::EsperandoInicio,
                // Rechazo: el visor deja de aceptar más mensajes.
                _ => Fase::Cerrada,
            },
            (Direccion::ServidorAVisor, Fase::EsperandoInicio, T::InicioSesion) => Fase::Sesion,
            (
                Direccion::VisorAServidor,
                Fase::Sesion,
                T::Tecla
                | T::Mouse
                | T::PedirKeyframe
                | T::AjusteCalidad
                | T::Ping
                | T::Pong
                | T::Portapapeles
                | T::ElegirMonitor
                | T::PausarVideo
                | T::ArchivoInicio
                | T::ArchivoBloque
                | T::ArchivoFin
                | T::ArchivoCancelar
                | T::ArchivoRespuesta
                | T::ArchivoAvance
                | T::ArchivoResultado
                | T::ListarCarpeta
                | T::PedirArchivo,
            ) => Fase::Sesion,
            (
                Direccion::ServidorAVisor,
                Fase::Sesion,
                T::FrameVideo
                | T::CambioResolucion
                | T::FormaCursor
                | T::PosicionCursor
                | T::Ping
                | T::Pong
                | T::Portapapeles
                | T::EstadisticasServidor
                | T::ListaMonitores
                | T::ArchivoRespuesta
                | T::ArchivoAvance
                | T::ArchivoResultado
                | T::ArchivoCancelar
                | T::ArchivoInicio
                | T::ArchivoBloque
                | T::ArchivoFin
                | T::ContenidoCarpeta,
            ) => Fase::Sesion,
            _ => return Err(rechazo(self.fase)),
        };
        self.fase = siguiente;
        Ok(())
    }

    /// El servidor llama a esto cuando la contraseña fue aceptada.
    pub fn autenticado(&mut self) {
        if self.entrante == Direccion::VisorAServidor && self.fase == Fase::Autenticacion {
            self.fase = Fase::Sesion;
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::mensajes::*;

    fn hola(version: u16) -> Mensaje {
        Mensaje::Hola(Hola {
            version,
            nombre: "x".into(),
            capacidades: 0,
        })
    }
    fn tecla() -> Mensaje {
        Mensaje::Tecla(Tecla {
            scancode: 0x1E,
            presionada: true,
        })
    }

    #[test]
    fn servidor_flujo_normal() {
        let mut m = MaquinaEstados::para_servidor();
        m.recibir(&hola(VERSION_PROTOCOLO)).unwrap();
        m.recibir(&Mensaje::Autenticar(Autenticar {
            contrasena: "a".into(),
        }))
        .unwrap();
        m.autenticado();
        m.recibir(&tecla()).unwrap();
        m.recibir(&Mensaje::PedirKeyframe).unwrap();
        m.recibir(&Mensaje::Portapapeles(Portapapeles {
            texto: "hola".into(),
        }))
        .unwrap();
        m.recibir(&Mensaje::Adios(Adios {
            motivo: String::new(),
        }))
        .unwrap();
        assert_eq!(m.fase(), Fase::Cerrada);
        assert!(m.recibir(&tecla()).is_err());
    }

    #[test]
    fn servidor_rechaza_entrada_antes_de_autenticar() {
        let mut m = MaquinaEstados::para_servidor();
        assert!(m.recibir(&tecla()).is_err());
        m.recibir(&hola(VERSION_PROTOCOLO)).unwrap();
        assert!(m.recibir(&tecla()).is_err());
        // El portapapeles tampoco se acepta sin autenticar.
        assert!(
            m.recibir(&Mensaje::Portapapeles(Portapapeles { texto: "x".into() }))
                .is_err()
        );
        assert!(m.recibir(&Mensaje::PedirKeyframe).is_err());
        // Sin autenticado(), sigue sin aceptar entrada.
        m.recibir(&Mensaje::Autenticar(Autenticar {
            contrasena: "mala".into(),
        }))
        .unwrap();
        assert!(m.recibir(&tecla()).is_err());
    }

    #[test]
    fn servidor_rechaza_mensajes_de_servidor() {
        let mut m = MaquinaEstados::para_servidor();
        m.recibir(&hola(VERSION_PROTOCOLO)).unwrap();
        m.recibir(&Mensaje::Autenticar(Autenticar {
            contrasena: "a".into(),
        }))
        .unwrap();
        m.autenticado();
        let frame = Mensaje::FrameVideo(FrameVideo {
            numero: 0,
            marca_us: 0,
            clave: true,
            datos: vec![1],
        });
        assert!(m.recibir(&frame).is_err());
    }

    #[test]
    fn version_incompatible_cierra() {
        let mut m = MaquinaEstados::para_servidor();
        assert!(matches!(
            m.recibir(&hola(99)),
            Err(ErrorProtocolo::VersionIncompatible(99))
        ));
        assert_eq!(m.fase(), Fase::Cerrada);
    }

    #[test]
    fn visor_flujo_normal_y_rechazo() {
        let mut m = MaquinaEstados::para_visor();
        m.recibir(&hola(VERSION_PROTOCOLO)).unwrap();
        let frame = Mensaje::FrameVideo(FrameVideo {
            numero: 0,
            marca_us: 0,
            clave: true,
            datos: vec![1],
        });
        assert!(m.recibir(&frame).is_err(), "frame antes de autenticar");
        m.recibir(&Mensaje::ResultadoAuth(ResultadoAuth {
            aceptado: true,
            mensaje: String::new(),
        }))
        .unwrap();
        assert!(m.recibir(&frame).is_err(), "frame antes de InicioSesion");
        m.recibir(&Mensaje::InicioSesion(InicioSesion {
            resolucion: Resolucion {
                ancho: 10,
                alto: 10,
            },
            fps_objetivo: 60,
            nombre_pantalla: String::new(),
        }))
        .unwrap();
        m.recibir(&frame).unwrap();
        assert!(m.recibir(&tecla()).is_err(), "el visor no recibe teclas");

        let mut rechazado = MaquinaEstados::para_visor();
        rechazado.recibir(&hola(VERSION_PROTOCOLO)).unwrap();
        rechazado
            .recibir(&Mensaje::ResultadoAuth(ResultadoAuth {
                aceptado: false,
                mensaje: "no".into(),
            }))
            .unwrap();
        assert_eq!(rechazado.fase(), Fase::Cerrada);
    }
}
