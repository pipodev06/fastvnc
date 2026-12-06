//! Scancodes XT (Set 1) del visor a keycodes de X.
//!
//! En Linux el keycode de X es el código evdev + 8, y para las teclas comunes el código
//! evdev coincide con el scancode Set 1. Las extendidas (prefijo 0xE0) van por tabla.
//! La distribución del teclado (ñ, tildes, AltGr) la aplica X con el keymap del usuario.

/// Diferencia fija entre un código evdev y el keycode de X.
const DESPLAZAMIENTO_X: u16 = 8;

/// Keycode de X para un scancode, o `None` si la tecla no tiene equivalente.
pub fn keycode_x(scancode: u16) -> Option<u8> {
    let evdev = if scancode & 0xFF00 == 0xE000 {
        extendida(scancode as u8)?
    } else if scancode & 0xFF00 == 0 {
        simple(scancode as u8)?
    } else {
        return None;
    };
    u8::try_from(evdev + DESPLAZAMIENTO_X).ok()
}

fn simple(codigo: u8) -> Option<u16> {
    match codigo {
        // De Esc (1) a F10 (68), Bloq Num, Bloq Despl, teclado numérico y la tecla <> (86).
        0x01..=0x53 | 0x56 => Some(codigo as u16),
        0x57 => Some(87),  // F11
        0x58 => Some(88),  // F12
        0x70 => Some(93),  // Katakana/Hiragana
        0x73 => Some(89),  // Ro (teclado japonés y brasileño)
        0x79 => Some(92),  // Henkan
        0x7B => Some(94),  // Muhenkan
        0x7D => Some(124), // Yen
        _ => None,
    }
}

fn extendida(codigo: u8) -> Option<u16> {
    Some(match codigo {
        0x1C => 96,  // Intro del teclado numérico
        0x1D => 97,  // Ctrl derecho
        0x35 => 98,  // / del teclado numérico
        0x37 => 99,  // Imprimir pantalla
        0x38 => 100, // Alt derecho (AltGr)
        0x45 => 69,  // Bloq Num enviado como extendida
        0x46 => 119, // Pausa (Ctrl+Pausa)
        0x47 => 102, // Inicio
        0x48 => 103, // Flecha arriba
        0x49 => 104, // Re Pág
        0x4B => 105, // Flecha izquierda
        0x4D => 106, // Flecha derecha
        0x4F => 107, // Fin
        0x50 => 108, // Flecha abajo
        0x51 => 109, // Av Pág
        0x52 => 110, // Insertar
        0x53 => 111, // Suprimir
        0x5B => 125, // Windows izquierda
        0x5C => 126, // Windows derecha
        0x5D => 127, // Menú contextual
        _ => return None,
    })
}

#[cfg(test)]
mod pruebas {
    use super::keycode_x;

    #[test]
    fn teclas_comunes_son_evdev_mas_ocho() {
        assert_eq!(keycode_x(0x01), Some(9)); // Esc
        assert_eq!(keycode_x(0x1E), Some(38)); // A
        assert_eq!(keycode_x(0x27), Some(47)); // Ñ en distribución latinoamericana
        assert_eq!(keycode_x(0x56), Some(94)); // <>
        assert_eq!(keycode_x(0x58), Some(96)); // F12
    }

    #[test]
    fn teclas_extendidas() {
        assert_eq!(keycode_x(0xE038), Some(108)); // AltGr
        assert_eq!(keycode_x(0xE053), Some(119)); // Suprimir
        assert_eq!(keycode_x(0xE05B), Some(133)); // Windows
        assert_eq!(keycode_x(0xE048), Some(111)); // Flecha arriba
    }

    #[test]
    fn desconocidas_se_ignoran() {
        assert_eq!(keycode_x(0x00), None);
        assert_eq!(keycode_x(0x60), None);
        assert_eq!(keycode_x(0xE099), None);
        assert_eq!(keycode_x(0x1234), None);
    }
}
