//! Conversión BGRX → NV12 (BT.709, rango limitado) en paralelo.
//!
//! Sustituye a swscale, que hacía esta conversión en un solo hilo y tardaba unos 8 ms por
//! frame a 1920×958. Aritmética entera de 8 bits con coeficientes ×256 cuyas filas de
//! croma suman 0 (el gris queda exactamente en 128).

/// Hilos máximos para la conversión: el host también ejecuta la VM.
pub const HILOS_MAXIMOS: usize = 4;

#[inline]
fn luma(b: i32, g: i32, r: i32) -> u8 {
    (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16) as u8
}

#[inline]
fn croma(b: i32, g: i32, r: i32) -> (u8, u8) {
    let u = ((-26 * r - 86 * g + 112 * b + 128) >> 8) + 128;
    let v = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
    (u.clamp(16, 240) as u8, v.clamp(16, 240) as u8)
}

/// Un plano de destino con su paso (bytes por fila).
pub struct Plano<'a> {
    pub datos: &'a mut [u8],
    pub paso: usize,
}

/// Convierte una imagen BGRX de `ancho`×`alto` (ambos pares) a los planos Y y UV de NV12.
/// Devuelve error si algún búfer es más pequeño de lo necesario (nunca entra en pánico).
pub fn bgrx_a_nv12(
    origen: &[u8],
    paso_origen: usize,
    ancho: usize,
    alto: usize,
    y: Plano<'_>,
    uv: Plano<'_>,
    hilos: usize,
) -> Result<(), String> {
    if !ancho.is_multiple_of(2) || !alto.is_multiple_of(2) || ancho == 0 || alto == 0 {
        return Err(format!("dimensiones no pares: {ancho}x{alto}"));
    }
    let suficiente = |len: usize, paso: usize, filas: usize, fila: usize| {
        paso >= fila && len >= paso * (filas - 1) + fila
    };
    if !suficiente(origen.len(), paso_origen, alto, ancho * 4)
        || !suficiente(y.datos.len(), y.paso, alto, ancho)
        || !suficiente(uv.datos.len(), uv.paso, alto / 2, ancho)
    {
        return Err("búfer de conversión demasiado pequeño".into());
    }

    // Se reparte por pares de filas: cada hilo escribe 2 filas de Y y 1 de UV por par.
    let pares = alto / 2;
    let hilos = hilos.clamp(1, HILOS_MAXIMOS).min(pares);
    let pares_por_hilo = pares.div_ceil(hilos);
    let (paso_y, paso_uv) = (y.paso, uv.paso);

    std::thread::scope(|s| {
        let trozos_y = y.datos.chunks_mut(paso_y * 2 * pares_por_hilo);
        let trozos_uv = uv.datos.chunks_mut(paso_uv * pares_por_hilo);
        for (i, (trozo_y, trozo_uv)) in trozos_y.zip(trozos_uv).enumerate() {
            let primero = i * pares_por_hilo;
            let ultimo = (primero + pares_por_hilo).min(pares);
            if primero >= ultimo {
                break;
            }
            s.spawn(move || {
                for par in primero..ultimo {
                    let local = par - primero;
                    let f0 = &origen[2 * par * paso_origen..][..ancho * 4];
                    let f1 = &origen[(2 * par + 1) * paso_origen..][..ancho * 4];
                    let (y0, resto) = trozo_y[2 * local * paso_y..].split_at_mut(paso_y);
                    let y1 = &mut resto[..ancho];
                    let fila_uv = &mut trozo_uv[local * paso_uv..][..ancho];
                    for x in (0..ancho).step_by(2) {
                        let p = |f: &[u8], c: usize| {
                            (f[c * 4] as i32, f[c * 4 + 1] as i32, f[c * 4 + 2] as i32)
                        };
                        let (a, b, c, d) = (p(f0, x), p(f0, x + 1), p(f1, x), p(f1, x + 1));
                        y0[x] = luma(a.0, a.1, a.2);
                        y0[x + 1] = luma(b.0, b.1, b.2);
                        y1[x] = luma(c.0, c.1, c.2);
                        y1[x + 1] = luma(d.0, d.1, d.2);
                        let (u, v) = croma(
                            (a.0 + b.0 + c.0 + d.0 + 2) >> 2,
                            (a.1 + b.1 + c.1 + d.1 + 2) >> 2,
                            (a.2 + b.2 + c.2 + d.2 + 2) >> 2,
                        );
                        fila_uv[x] = u;
                        fila_uv[x + 1] = v;
                    }
                }
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn convertir(bgrx: [u8; 4], hilos: usize) -> (Vec<u8>, Vec<u8>) {
        let (w, h) = (4, 6);
        let origen: Vec<u8> = bgrx.iter().copied().cycle().take(w * h * 4).collect();
        let mut y = vec![0; w * h];
        let mut uv = vec![0; w * h / 2];
        bgrx_a_nv12(
            &origen,
            w * 4,
            w,
            h,
            Plano {
                datos: &mut y,
                paso: w,
            },
            Plano {
                datos: &mut uv,
                paso: w,
            },
            hilos,
        )
        .unwrap();
        (y, uv)
    }

    #[test]
    fn colores_de_referencia_bt709() {
        // (B, G, R, X) → (Y, U, V) esperados en BT.709 de rango limitado.
        let casos = [
            ([0, 0, 0, 0], (16, 128, 128)),
            ([255, 255, 255, 0], (235, 128, 128)),
            ([128, 128, 128, 0], (126, 128, 128)),
            ([0, 0, 255, 0], (63, 102, 240)),
            ([0, 255, 0, 0], (172, 42, 26)),
            ([255, 0, 0, 0], (32, 240, 118)),
        ];
        for (bgrx, (ey, eu, ev)) in casos {
            for hilos in [1, 3] {
                let (y, uv) = convertir(bgrx, hilos);
                assert!(y.iter().all(|&v| v == ey), "Y de {bgrx:?}: {y:?}");
                assert!(
                    uv.chunks(2).all(|c| c[0] == eu && c[1] == ev),
                    "UV de {bgrx:?}: {uv:?}"
                );
            }
        }
    }

    #[test]
    fn respeta_pasos_con_relleno_y_promedia_croma() {
        // 2×2 con relleno: origen con paso 12, Y con paso 5, UV con paso 3.
        let mut origen = vec![0u8; 12 * 2];
        origen[0..4].copy_from_slice(&[255, 255, 255, 0]); // blanco arriba a la izquierda
        let mut y = vec![9; 5 * 2];
        let mut uv = vec![9; 3];
        bgrx_a_nv12(
            &origen,
            12,
            2,
            2,
            Plano {
                datos: &mut y,
                paso: 5,
            },
            Plano {
                datos: &mut uv,
                paso: 3,
            },
            2,
        )
        .unwrap();
        assert_eq!(&y[0..2], &[235, 16]);
        assert_eq!(&y[5..7], &[16, 16]);
        assert_eq!(y[2], 9, "el relleno no se toca");
        assert_eq!(&uv[0..2], &[128, 128]);
        assert_eq!(uv[2], 9);
    }

    #[test]
    fn rechaza_buferes_pequenos_y_dimensiones_impares() {
        let mut y = vec![0; 4];
        let mut uv = vec![0; 2];
        fn p(d: &mut [u8], paso: usize) -> Plano<'_> {
            Plano { datos: d, paso }
        }
        assert!(bgrx_a_nv12(&[0; 16], 8, 2, 2, p(&mut y, 2), p(&mut uv, 2), 1).is_ok());
        assert!(bgrx_a_nv12(&[0; 15], 8, 2, 2, p(&mut y, 2), p(&mut uv, 2), 1).is_err());
        assert!(bgrx_a_nv12(&[0; 16], 8, 3, 2, p(&mut y, 2), p(&mut uv, 2), 1).is_err());
        let mut uv_corto = vec![0; 1];
        assert!(bgrx_a_nv12(&[0; 16], 8, 2, 2, p(&mut y, 2), p(&mut uv_corto, 2), 1).is_err());
    }
}
