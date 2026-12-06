//! Conversión de la forma del cursor que entrega DXGI a RGBA para el visor.

use fastvnc_protocolo::{CURSOR_MAXIMO, FormaCursor};

/// Tipos de `DXGI_OUTDUPL_POINTER_SHAPE_TYPE`.
pub const MONOCROMO: u32 = 1;
pub const COLOR: u32 = 2;
pub const COLOR_ENMASCARADO: u32 = 4;

/// Datos crudos de la forma, tal como los da `GetFramePointerShape`.
pub struct FormaDxgi<'a> {
    pub tipo: u32,
    pub ancho: u32,
    /// En monocromo es el doble del alto real (máscara AND y luego XOR).
    pub alto: u32,
    pub paso: u32,
    pub punto_x: i32,
    pub punto_y: i32,
    pub datos: &'a [u8],
}

/// Convierte a RGBA. `None` si la forma es inválida o más grande que `CURSOR_MAXIMO`.
///
/// Los píxeles que en Windows invierten el fondo (cursor de texto, por ejemplo) se
/// dibujan en negro: el visor no puede invertir lo que hay debajo.
pub fn convertir(f: &FormaDxgi) -> Option<FormaCursor> {
    let alto = if f.tipo == MONOCROMO {
        f.alto / 2
    } else {
        f.alto
    };
    if f.ancho == 0 || alto == 0 || f.ancho > CURSOR_MAXIMO as u32 || alto > CURSOR_MAXIMO as u32 {
        return None;
    }
    let (w, h, paso) = (f.ancho as usize, alto as usize, f.paso as usize);
    let mut rgba = vec![0u8; w * h * 4];
    match f.tipo {
        MONOCROMO => {
            if paso < w.div_ceil(8) || f.datos.len() < paso * h * 2 {
                return None;
            }
            let bit =
                |fila: usize, col: usize| f.datos[fila * paso + col / 8] & (0x80 >> (col % 8)) != 0;
            for fila in 0..h {
                for col in 0..w {
                    let (y, x) = (bit(fila, col), bit(fila + h, col));
                    let i = (fila * w + col) * 4;
                    // AND=1, XOR=0: transparente. AND=0: color fijo (XOR=1 blanco, 0 negro).
                    // AND=1, XOR=1: invertir → negro.
                    let (valor, visible) = match (y, x) {
                        (true, false) => (0, false),
                        (false, true) => (255, true),
                        _ => (0, true),
                    };
                    rgba[i..i + 4].copy_from_slice(&[
                        valor,
                        valor,
                        valor,
                        if visible { 255 } else { 0 },
                    ]);
                }
            }
        }
        COLOR | COLOR_ENMASCARADO => {
            if paso < w * 4 || f.datos.len() < paso * (h - 1) + w * 4 {
                return None;
            }
            for fila in 0..h {
                for col in 0..w {
                    let o = fila * paso + col * 4;
                    let (b, g, r, a) = (f.datos[o], f.datos[o + 1], f.datos[o + 2], f.datos[o + 3]);
                    let alfa = if f.tipo == COLOR {
                        a
                    } else if a == 0 {
                        // Enmascarado con alfa 0: el color reemplaza al fondo.
                        255
                    } else if (r, g, b) == (0, 0, 0) {
                        // XOR con negro no cambia el fondo.
                        0
                    } else {
                        255
                    };
                    let i = (fila * w + col) * 4;
                    rgba[i..i + 4].copy_from_slice(&[r, g, b, alfa]);
                }
            }
        }
        _ => return None,
    }
    let ajustar = |p: i32, limite: usize| p.clamp(0, limite as i32 - 1) as u16;
    Some(FormaCursor {
        ancho: w as u16,
        alto: h as u16,
        punto_x: ajustar(f.punto_x, w),
        punto_y: ajustar(f.punto_y, h),
        rgba,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn monocromo_transparente_negro_blanco_e_invertido() {
        // 4x1 real (alto 2): AND = 1010, XOR = 0011 (MSB primero, 1 byte por fila).
        let datos = [0b1010_0000, 0b0011_0000];
        let c = convertir(&FormaDxgi {
            tipo: MONOCROMO,
            ancho: 4,
            alto: 2,
            paso: 1,
            punto_x: 1,
            punto_y: 0,
            datos: &datos,
        })
        .unwrap();
        assert_eq!((c.ancho, c.alto, c.punto_x), (4, 1, 1));
        let px: Vec<&[u8]> = c.rgba.chunks(4).collect();
        assert_eq!(px[0], [0, 0, 0, 0]); // AND 1, XOR 0
        assert_eq!(px[1], [0, 0, 0, 255]); // AND 0, XOR 0
        assert_eq!(px[2], [0, 0, 0, 255]); // AND 1, XOR 1 (invertir)
        assert_eq!(px[3], [255, 255, 255, 255]); // AND 0, XOR 1
    }

    #[test]
    fn color_bgra_a_rgba_con_paso_mayor() {
        // 1x2 con paso 8 (relleno): azul opaco y rojo semitransparente.
        let datos = [255, 0, 0, 255, 9, 9, 9, 9, 0, 0, 255, 128];
        let c = convertir(&FormaDxgi {
            tipo: COLOR,
            ancho: 1,
            alto: 2,
            paso: 8,
            punto_x: 5,
            punto_y: -1,
            datos: &datos,
        })
        .unwrap();
        assert_eq!(c.rgba, [0, 0, 255, 255, 255, 0, 0, 128]);
        assert_eq!((c.punto_x, c.punto_y), (0, 0));
    }

    #[test]
    fn rechaza_formas_invalidas() {
        let base = FormaDxgi {
            tipo: COLOR,
            ancho: 2,
            alto: 2,
            paso: 8,
            punto_x: 0,
            punto_y: 0,
            datos: &[0; 15],
        };
        assert!(convertir(&base).is_none(), "búfer corto");
        assert!(
            convertir(&FormaDxgi { ancho: 300, ..base }).is_none(),
            "demasiado grande"
        );
        assert!(
            convertir(&FormaDxgi {
                tipo: 7,
                datos: &[0; 16],
                ..base
            })
            .is_none(),
            "tipo desconocido"
        );
    }
}
