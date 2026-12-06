//! Framing binario: `[tipo u8][longitud u32 BE][cuerpo postcard]`.

use crate::mensajes::{Mensaje, TipoMensaje};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const CABECERA: usize = 5;

#[derive(Debug, thiserror::Error)]
pub enum ErrorProtocolo {
    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("conexión cerrada por el otro extremo")]
    Cerrada,
    #[error("tipo de mensaje desconocido: {0}")]
    TipoDesconocido(u8),
    #[error("mensaje de tipo {tipo:?} demasiado largo: {longitud} bytes (máximo {maximo})")]
    DemasiadoLargo {
        tipo: TipoMensaje,
        longitud: u32,
        maximo: u32,
    },
    #[error("cuerpo de mensaje inválido ({tipo:?}): {detalle}")]
    CuerpoInvalido { tipo: TipoMensaje, detalle: String },
    #[error("mensaje inválido ({tipo:?}): {detalle}")]
    Invalido { tipo: TipoMensaje, detalle: String },
    #[error("mensaje {tipo:?} no permitido en la fase actual ({fase})")]
    FueraDeOrden {
        tipo: TipoMensaje,
        fase: &'static str,
    },
    #[error("versión de protocolo incompatible: el otro extremo usa la {0}")]
    VersionIncompatible(u16),
}

fn serializar<T: serde::Serialize>(
    tipo: TipoMensaje,
    valor: &T,
    salida: &mut Vec<u8>,
) -> Result<(), ErrorProtocolo> {
    postcard::to_io(valor, &mut *salida)
        .map(|_| ())
        .map_err(|e| ErrorProtocolo::CuerpoInvalido {
            tipo,
            detalle: e.to_string(),
        })
}

/// Codifica un mensaje completo (cabecera + cuerpo).
pub fn codificar(mensaje: &Mensaje) -> Result<Vec<u8>, ErrorProtocolo> {
    let tipo = mensaje.tipo();
    let mut salida = vec![tipo as u8, 0, 0, 0, 0];
    match mensaje {
        Mensaje::Hola(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Autenticar(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ResultadoAuth(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::InicioSesion(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::FrameVideo(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::CambioResolucion(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::FormaCursor(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::PosicionCursor(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Tecla(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Mouse(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::PedirKeyframe => {}
        Mensaje::AjusteCalidad(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Ping(m) | Mensaje::Pong(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Adios(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::Portapapeles(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::EstadisticasServidor(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ListaMonitores(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ElegirMonitor(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::PausarVideo(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoInicio(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoRespuesta(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoBloque(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoAvance(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoFin(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoResultado(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ArchivoCancelar(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ListarCarpeta(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::ContenidoCarpeta(m) => serializar(tipo, m, &mut salida)?,
        Mensaje::PedirArchivo(m) => serializar(tipo, m, &mut salida)?,
    }
    let longitud = (salida.len() - CABECERA) as u32;
    let maximo = tipo.longitud_maxima();
    if longitud > maximo {
        return Err(ErrorProtocolo::DemasiadoLargo {
            tipo,
            longitud,
            maximo,
        });
    }
    salida[1..CABECERA].copy_from_slice(&longitud.to_be_bytes());
    Ok(salida)
}

fn deserializar<'a, T: serde::Deserialize<'a>>(
    tipo: TipoMensaje,
    cuerpo: &'a [u8],
) -> Result<T, ErrorProtocolo> {
    let (valor, resto) =
        postcard::take_from_bytes(cuerpo).map_err(|e| ErrorProtocolo::CuerpoInvalido {
            tipo,
            detalle: e.to_string(),
        })?;
    if !resto.is_empty() {
        return Err(ErrorProtocolo::CuerpoInvalido {
            tipo,
            detalle: format!("{} bytes sobrantes", resto.len()),
        });
    }
    Ok(valor)
}

/// Decodifica el cuerpo de un mensaje ya leído.
pub(crate) fn decodificar_cuerpo(
    tipo: TipoMensaje,
    cuerpo: &[u8],
) -> Result<Mensaje, ErrorProtocolo> {
    let mensaje = match tipo {
        TipoMensaje::Hola => Mensaje::Hola(deserializar(tipo, cuerpo)?),
        TipoMensaje::Autenticar => Mensaje::Autenticar(deserializar(tipo, cuerpo)?),
        TipoMensaje::ResultadoAuth => Mensaje::ResultadoAuth(deserializar(tipo, cuerpo)?),
        TipoMensaje::InicioSesion => Mensaje::InicioSesion(deserializar(tipo, cuerpo)?),
        TipoMensaje::FrameVideo => Mensaje::FrameVideo(deserializar(tipo, cuerpo)?),
        TipoMensaje::CambioResolucion => Mensaje::CambioResolucion(deserializar(tipo, cuerpo)?),
        TipoMensaje::FormaCursor => Mensaje::FormaCursor(deserializar(tipo, cuerpo)?),
        TipoMensaje::PosicionCursor => Mensaje::PosicionCursor(deserializar(tipo, cuerpo)?),
        TipoMensaje::Tecla => Mensaje::Tecla(deserializar(tipo, cuerpo)?),
        TipoMensaje::Mouse => Mensaje::Mouse(deserializar(tipo, cuerpo)?),
        TipoMensaje::PedirKeyframe => {
            if !cuerpo.is_empty() {
                return Err(ErrorProtocolo::CuerpoInvalido {
                    tipo,
                    detalle: "debe estar vacío".into(),
                });
            }
            Mensaje::PedirKeyframe
        }
        TipoMensaje::AjusteCalidad => Mensaje::AjusteCalidad(deserializar(tipo, cuerpo)?),
        TipoMensaje::Ping => Mensaje::Ping(deserializar(tipo, cuerpo)?),
        TipoMensaje::Pong => Mensaje::Pong(deserializar(tipo, cuerpo)?),
        TipoMensaje::Adios => Mensaje::Adios(deserializar(tipo, cuerpo)?),
        TipoMensaje::Portapapeles => Mensaje::Portapapeles(deserializar(tipo, cuerpo)?),
        TipoMensaje::EstadisticasServidor => {
            Mensaje::EstadisticasServidor(deserializar(tipo, cuerpo)?)
        }
        TipoMensaje::ListaMonitores => Mensaje::ListaMonitores(deserializar(tipo, cuerpo)?),
        TipoMensaje::ElegirMonitor => Mensaje::ElegirMonitor(deserializar(tipo, cuerpo)?),
        TipoMensaje::PausarVideo => Mensaje::PausarVideo(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoInicio => Mensaje::ArchivoInicio(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoRespuesta => Mensaje::ArchivoRespuesta(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoBloque => Mensaje::ArchivoBloque(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoAvance => Mensaje::ArchivoAvance(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoFin => Mensaje::ArchivoFin(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoResultado => Mensaje::ArchivoResultado(deserializar(tipo, cuerpo)?),
        TipoMensaje::ArchivoCancelar => Mensaje::ArchivoCancelar(deserializar(tipo, cuerpo)?),
        TipoMensaje::ListarCarpeta => Mensaje::ListarCarpeta(deserializar(tipo, cuerpo)?),
        TipoMensaje::ContenidoCarpeta => Mensaje::ContenidoCarpeta(deserializar(tipo, cuerpo)?),
        TipoMensaje::PedirArchivo => Mensaje::PedirArchivo(deserializar(tipo, cuerpo)?),
    };
    mensaje
        .validar()
        .map_err(|detalle| ErrorProtocolo::Invalido { tipo, detalle })?;
    Ok(mensaje)
}

/// El otro extremo cerró la conexión: fin limpio (Windows lo informa como reset o abort).
pub fn es_cierre(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        e.kind(),
        UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe
    )
}

/// Lee un mensaje completo validando tipo, longitud y contenido antes de reservar memoria.
pub async fn leer_mensaje<R: AsyncRead + Unpin>(lector: &mut R) -> Result<Mensaje, ErrorProtocolo> {
    let mut cabecera = [0u8; CABECERA];
    match lector.read_exact(&mut cabecera).await {
        Ok(_) => {}
        Err(e) if es_cierre(&e) => return Err(ErrorProtocolo::Cerrada),
        Err(e) => return Err(e.into()),
    }
    let tipo =
        TipoMensaje::desde_byte(cabecera[0]).ok_or(ErrorProtocolo::TipoDesconocido(cabecera[0]))?;
    let longitud = u32::from_be_bytes([cabecera[1], cabecera[2], cabecera[3], cabecera[4]]);
    let maximo = tipo.longitud_maxima();
    if longitud > maximo {
        return Err(ErrorProtocolo::DemasiadoLargo {
            tipo,
            longitud,
            maximo,
        });
    }
    let mut cuerpo = vec![0u8; longitud as usize];
    lector.read_exact(&mut cuerpo).await.map_err(|e| {
        if es_cierre(&e) {
            ErrorProtocolo::Cerrada
        } else {
            e.into()
        }
    })?;
    decodificar_cuerpo(tipo, &cuerpo)
}

/// Escribe un mensaje completo. No hace `flush`: el llamador decide cuándo.
pub async fn escribir_mensaje<W: AsyncWrite + Unpin>(
    escritor: &mut W,
    mensaje: &Mensaje,
) -> Result<(), ErrorProtocolo> {
    let bytes = codificar(mensaje)?;
    escritor.write_all(&bytes).await?;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::mensajes::*;

    fn ejemplos() -> Vec<Mensaje> {
        vec![
            Mensaje::Hola(Hola {
                version: 1,
                nombre: "visor".into(),
                capacidades: 0,
            }),
            Mensaje::Autenticar(Autenticar {
                contrasena: "ñandú-123".into(),
            }),
            Mensaje::ResultadoAuth(ResultadoAuth {
                aceptado: false,
                mensaje: "Contraseña incorrecta".into(),
            }),
            Mensaje::InicioSesion(InicioSesion {
                resolucion: Resolucion {
                    ancho: 1920,
                    alto: 958,
                },
                fps_objetivo: 60,
                nombre_pantalla: "QEMU (linuxmint)".into(),
            }),
            Mensaje::FrameVideo(FrameVideo {
                numero: 7,
                marca_us: 123_456,
                clave: true,
                datos: vec![0, 0, 0, 1, 0x67, 0x42],
            }),
            Mensaje::CambioResolucion(Resolucion {
                ancho: 1280,
                alto: 720,
            }),
            Mensaje::FormaCursor(FormaCursor {
                ancho: 2,
                alto: 2,
                punto_x: 1,
                punto_y: 0,
                rgba: vec![255; 16],
            }),
            Mensaje::PosicionCursor(PosicionCursor { x: 10, y: 20 }),
            Mensaje::Tecla(Tecla {
                scancode: 0xE048,
                presionada: true,
            }),
            Mensaje::Mouse(Mouse {
                x: 100,
                y: 200,
                botones: botones::IZQUIERDO,
                rueda_vertical: -1,
                rueda_horizontal: 0,
            }),
            Mensaje::PedirKeyframe,
            Mensaje::AjusteCalidad(AjusteCalidad {
                nivel: NivelCalidad::Equilibrada,
            }),
            Mensaje::Ping(Ping { marca_us: 42 }),
            Mensaje::Pong(Ping { marca_us: 42 }),
            Mensaje::EstadisticasServidor(EstadisticasServidor {
                fps_x10: 598,
                kbps: 4200,
                conversion_us: 1800,
                codificacion_us: 3900,
                codificador: "VAAPI (GPU)".into(),
                fps_maximo: 60,
                qp: 24,
                bitrate_kbps: 8000,
                escalon: Some(0),
            }),
            Mensaje::ListaMonitores(ListaMonitores {
                monitores: vec![
                    InfoMonitor {
                        nombre: "DISPLAY1".into(),
                        ancho: 1920,
                        alto: 1080,
                        principal: true,
                    },
                    InfoMonitor {
                        nombre: "HDMI-1".into(),
                        ancho: 2560,
                        alto: 1440,
                        principal: false,
                    },
                ],
                actual: 1,
                aviso: String::new(),
            }),
            Mensaje::ElegirMonitor(ElegirMonitor { indice: 1 }),
            Mensaje::PausarVideo(PausarVideo { pausado: true }),
            Mensaje::ArchivoInicio(ArchivoInicio {
                id: 7,
                nombre: "informe.pdf".into(),
                tamano: 1_048_576,
            }),
            Mensaje::ArchivoRespuesta(ArchivoRespuesta {
                id: 7,
                aceptado: true,
                motivo: String::new(),
            }),
            Mensaje::ArchivoBloque(ArchivoBloque {
                id: 7,
                desplazamiento: 262_144,
                datos: vec![1, 2, 3],
            }),
            Mensaje::ArchivoAvance(ArchivoAvance {
                id: 7,
                recibido: 262_147,
            }),
            Mensaje::ArchivoFin(ArchivoFin {
                id: 7,
                sha256: [9; 32],
            }),
            Mensaje::ArchivoResultado(ArchivoResultado {
                id: 7,
                correcto: true,
                detalle: "informe (1).pdf".into(),
            }),
            Mensaje::ArchivoCancelar(ArchivoCancelar { id: 7 }),
            Mensaje::ListarCarpeta(ListarCarpeta {
                id: 8,
                ruta: "C:\\Users".into(),
            }),
            Mensaje::ContenidoCarpeta(ContenidoCarpeta {
                id: 8,
                ruta: "C:\\Users".into(),
                padre: Some("C:\\".into()),
                entradas: vec![EntradaCarpeta {
                    nombre: "informe.pdf".into(),
                    carpeta: false,
                    tamano: 10,
                    modificado: 1_800_000_000,
                    destino: String::new(),
                }],
                recortada: false,
                error: String::new(),
            }),
            Mensaje::PedirArchivo(PedirArchivo {
                id: 9,
                ruta: "C:\\Users\\informe.pdf".into(),
            }),
            Mensaje::Adios(Adios {
                motivo: "cierre normal".into(),
            }),
            Mensaje::Portapapeles(Portapapeles {
                texto: "ñandú
línea 2 ✓"
                    .into(),
            }),
        ]
    }

    #[tokio::test]
    async fn ida_y_vuelta_de_todos_los_mensajes() {
        for original in ejemplos() {
            let bytes = codificar(&original).unwrap();
            let mut lector = &bytes[..];
            let leido = leer_mensaje(&mut lector).await.unwrap();
            assert_eq!(leido, original);
            assert!(lector.is_empty(), "sobraron bytes en {:?}", original.tipo());
        }
    }

    #[tokio::test]
    async fn varios_mensajes_seguidos_en_un_flujo() {
        let mut flujo = Vec::new();
        for m in ejemplos() {
            escribir_mensaje(&mut flujo, &m).await.unwrap();
        }
        let mut lector = &flujo[..];
        for esperado in ejemplos() {
            assert_eq!(leer_mensaje(&mut lector).await.unwrap(), esperado);
        }
        assert!(matches!(
            leer_mensaje(&mut lector).await,
            Err(ErrorProtocolo::Cerrada)
        ));
    }

    #[tokio::test]
    async fn rechaza_tipo_desconocido() {
        let bytes = [99u8, 0, 0, 0, 0];
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::TipoDesconocido(99))
        ));
    }

    #[tokio::test]
    async fn rechaza_longitud_excesiva_sin_reservar_memoria() {
        // Declara 4 GiB para un Ping: debe fallar por la cabecera, sin leer el cuerpo.
        let bytes = [TipoMensaje::Ping as u8, 0xFF, 0xFF, 0xFF, 0xFF];
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::DemasiadoLargo {
                tipo: TipoMensaje::Ping,
                ..
            })
        ));
        let bytes = [TipoMensaje::FrameVideo as u8, 0x10, 0, 0, 0]; // 256 MiB
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::DemasiadoLargo { .. })
        ));
    }

    #[tokio::test]
    async fn detecta_mensaje_truncado() {
        let bytes = codificar(&ejemplos()[0]).unwrap();
        for corte in 0..bytes.len() {
            let resultado = leer_mensaje(&mut &bytes[..corte]).await;
            assert!(
                matches!(resultado, Err(ErrorProtocolo::Cerrada)),
                "corte en {corte}: {resultado:?}"
            );
        }
    }

    #[tokio::test]
    async fn rechaza_cuerpo_corrupto_y_bytes_sobrantes() {
        // Tecla con cuerpo vacío
        let bytes = [TipoMensaje::Tecla as u8, 0, 0, 0, 0];
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::CuerpoInvalido { .. })
        ));
        // Ping válido con un byte extra declarado en la longitud
        let mut bytes = codificar(&Mensaje::Ping(Ping { marca_us: 1 })).unwrap();
        bytes.push(0);
        let largo = (bytes.len() - 5) as u32;
        bytes[1..5].copy_from_slice(&largo.to_be_bytes());
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::CuerpoInvalido { .. })
        ));
        // PedirKeyframe con cuerpo
        let bytes = [TipoMensaje::PedirKeyframe as u8, 0, 0, 0, 1, 0];
        assert!(matches!(
            leer_mensaje(&mut &bytes[..]).await,
            Err(ErrorProtocolo::CuerpoInvalido { .. })
        ));
    }

    #[tokio::test]
    async fn rechaza_valores_semanticamente_invalidos() {
        let invalidos = [
            Mensaje::CambioResolucion(Resolucion {
                ancho: 0,
                alto: 100,
            }),
            Mensaje::CambioResolucion(Resolucion {
                ancho: 9000,
                alto: 100,
            }),
            Mensaje::FormaCursor(FormaCursor {
                ancho: 2,
                alto: 2,
                punto_x: 0,
                punto_y: 0,
                rgba: vec![0; 15],
            }),
            Mensaje::FormaCursor(FormaCursor {
                ancho: 2,
                alto: 2,
                punto_x: 2,
                punto_y: 0,
                rgba: vec![0; 16],
            }),
            Mensaje::FrameVideo(FrameVideo {
                numero: 0,
                marca_us: 0,
                clave: false,
                datos: vec![],
            }),
            Mensaje::Autenticar(Autenticar {
                contrasena: "x".repeat(300),
            }),
        ];
        for m in invalidos {
            let tipo = m.tipo();
            // Se codifica igual (el emisor podría ser malicioso) y el lector debe rechazarlo.
            let bytes = codificar(&m).unwrap();
            let r = leer_mensaje(&mut &bytes[..]).await;
            assert!(
                matches!(r, Err(ErrorProtocolo::Invalido { .. })),
                "{tipo:?} debió rechazarse: {r:?}"
            );
        }
    }

    #[test]
    fn el_emisor_no_puede_enviar_mas_del_limite() {
        let enorme = Mensaje::FrameVideo(FrameVideo {
            numero: 0,
            marca_us: 0,
            clave: true,
            datos: vec![1; 9 * 1024 * 1024],
        });
        assert!(matches!(
            codificar(&enorme),
            Err(ErrorProtocolo::DemasiadoLargo { .. })
        ));
    }

    #[test]
    fn la_contrasena_no_aparece_en_debug() {
        let m = Mensaje::Autenticar(Autenticar {
            contrasena: "secreta".into(),
        });
        assert!(!format!("{m:?}").contains("secreta"));
    }

    #[tokio::test]
    async fn portapapeles_en_el_limite_y_fuera_de_el() {
        let justo = Mensaje::Portapapeles(Portapapeles {
            texto: "a".repeat(PORTAPAPELES_MAXIMO),
        });
        let bytes = codificar(&justo).unwrap();
        assert_eq!(leer_mensaje(&mut &bytes[..]).await.unwrap(), justo);

        let grande = Mensaje::Portapapeles(Portapapeles {
            texto: "a".repeat(PORTAPAPELES_MAXIMO + 1),
        });
        // El emisor lo rechaza por validación o por longitud: nunca sale a la red.
        assert!(grande.validar().is_err());
    }

    #[test]
    fn el_portapapeles_no_aparece_en_debug() {
        let m = Mensaje::Portapapeles(Portapapeles {
            texto: "clave-copiada".into(),
        });
        let texto = format!("{m:?}");
        assert!(!texto.contains("clave-copiada"));
        assert!(texto.contains("13 bytes"));
    }

    #[test]
    fn lista_de_monitores_valida() {
        let monitor = |ancho| InfoMonitor {
            nombre: "M".into(),
            ancho,
            alto: 1080,
            principal: false,
        };
        let lista = |monitores: Vec<InfoMonitor>, actual| {
            Mensaje::ListaMonitores(ListaMonitores {
                monitores,
                actual,
                aviso: String::new(),
            })
            .validar()
        };
        assert!(lista(vec![monitor(1920)], 0).is_ok());
        assert!(lista(vec![], 0).is_ok(), "sin monitores: lista vacía");
        assert!(
            lista(vec![monitor(1920)], 1).is_err(),
            "actual fuera de rango"
        );
        assert!(lista(vec![monitor(0)], 0).is_err(), "resolución inválida");
        assert!(lista((0..17).map(|_| monitor(800)).collect(), 0).is_err());
        assert!(
            Mensaje::ElegirMonitor(ElegirMonitor { indice: 16 })
                .validar()
                .is_err()
        );
    }
}
