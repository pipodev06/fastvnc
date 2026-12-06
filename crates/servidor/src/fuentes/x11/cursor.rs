//! Forma del cursor de XFIXES a RGBA.

use fastvnc_protocolo::FormaCursor;

/// Lado máximo aceptado: X no debería dar cursores más grandes, pero se limita igual.
const LADO_MAXIMO: u16 = 256;

/// XFIXES entrega ARGB de 32 bits con alfa premultiplicado; el visor espera RGBA normal.
pub fn convertir(
    ancho: u16,
    alto: u16,
    punto_x: u16,
    punto_y: u16,
    argb: &[u32],
) -> Option<FormaCursor> {
    if ancho == 0 || alto == 0 || ancho > LADO_MAXIMO || alto > LADO_MAXIMO {
        return None;
    }
    if argb.len() != ancho as usize * alto as usize {
        return None;
    }
    let mut rgba = Vec::with_capacity(argb.len() * 4);
    for &p in argb {
        let a = (p >> 24) as u8;
        let mut canales = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        if a != 0 && a != 255 {
            for c in &mut canales {
                *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
            }
        }
        rgba.extend_from_slice(&[canales[0], canales[1], canales[2], a]);
    }
    Some(FormaCursor {
        ancho,
        alto,
        punto_x: punto_x.min(ancho - 1),
        punto_y: punto_y.min(alto - 1),
        rgba,
    })
}

#[cfg(test)]
mod pruebas {
    use super::convertir;

    #[test]
    fn quita_el_premultiplicado() {
        // Rojo puro al 50 %: premultiplicado vale 0x80 en rojo.
        let f = convertir(1, 1, 0, 0, &[0x8080_0000]).expect("cursor válido");
        assert_eq!(f.rgba, vec![255, 0, 0, 0x80]);
    }

    #[test]
    fn opaco_y_transparente_quedan_igual() {
        let f = convertir(2, 1, 5, 5, &[0xFF11_2233, 0x0000_0000]).expect("cursor válido");
        assert_eq!(f.rgba, vec![0x11, 0x22, 0x33, 0xFF, 0, 0, 0, 0]);
        // El punto activo se recorta al tamaño.
        assert_eq!((f.punto_x, f.punto_y), (1, 0));
    }

    #[test]
    fn rechaza_tamanos_invalidos() {
        assert!(convertir(0, 1, 0, 0, &[]).is_none());
        assert!(convertir(2, 2, 0, 0, &[0; 3]).is_none());
        assert!(convertir(300, 1, 0, 0, &[0; 300]).is_none());
    }
}
