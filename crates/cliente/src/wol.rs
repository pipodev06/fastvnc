//! Wake-on-LAN (ADR-027): el «paquete mágico» que enciende un equipo apagado de la red local.
//!
//! Son 6 bytes `FF` seguidos de la MAC repetida 16 veces, por UDP a la difusión. La tarjeta
//! de red del equipo apagado lo reconoce si tiene Wake-on-LAN activo (BIOS y controlador).

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

/// Puertos habituales del paquete mágico.
const PUERTOS: [u16; 2] = [9, 7];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mac(pub [u8; 6]);

impl Mac {
    /// Acepta `AA:BB:CC:DD:EE:FF`, `aa-bb-cc-dd-ee-ff` o `AABBCCDDEEFF`.
    pub fn leer(texto: &str) -> Option<Self> {
        let hex: String = texto
            .trim()
            .chars()
            .filter(|c| !matches!(c, ':' | '-' | '.' | ' '))
            .collect();
        if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let mut mac = [0u8; 6];
        for (i, byte) in mac.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        // Ni la MAC vacía ni la de difusión identifican a un equipo.
        if mac == [0; 6] || mac == [0xFF; 6] {
            return None;
        }
        Some(Self(mac))
    }

    pub fn paquete_magico(&self) -> [u8; 102] {
        let mut paquete = [0xFFu8; 102];
        for i in 0..16 {
            paquete[6 + i * 6..12 + i * 6].copy_from_slice(&self.0);
        }
        paquete
    }
}

impl std::fmt::Display for Mac {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.0;
        write!(
            f,
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        )
    }
}

/// Envía el paquete mágico a la difusión general, a la de cada red local y, si se conoce,
/// a la IP del equipo. Basta con que llegue uno; falla solo si no salió ninguno.
pub fn despertar(mac: Mac, ip_equipo: Option<Ipv4Addr>) -> std::io::Result<usize> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    let mut destinos = vec![Ipv4Addr::BROADCAST];
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for i in interfaces {
            if let if_addrs::IfAddr::V4(v4) = i.addr
                && !v4.ip.is_loopback()
                && let Some(difusion) = v4.broadcast
            {
                destinos.push(difusion);
            }
        }
    }
    // Unicast: sirve si el router o el switch aún recuerdan la MAC del equipo.
    destinos.extend(ip_equipo);
    destinos.sort();
    destinos.dedup();

    let paquete = mac.paquete_magico();
    let mut enviados = 0;
    let mut ultimo_error = None;
    for ip in destinos {
        for puerto in PUERTOS {
            match socket.send_to(&paquete, SocketAddr::from((ip, puerto))) {
                Ok(_) => enviados += 1,
                Err(e) => ultimo_error = Some(e),
            }
        }
    }
    match (enviados, ultimo_error) {
        (0, Some(e)) => Err(e),
        _ => Ok(enviados),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_y_muestra_macs() {
        let esperada = Mac([0xAA, 0xBB, 0xCC, 0x01, 0x02, 0x0F]);
        for texto in [
            "AA:BB:CC:01:02:0F",
            "aa-bb-cc-01-02-0f",
            "aabbcc01020f",
            " AA:BB:CC:01:02:0F ",
        ] {
            assert_eq!(Mac::leer(texto), Some(esperada), "{texto}");
        }
        assert_eq!(esperada.to_string(), "AA:BB:CC:01:02:0F");
        for mala in [
            "",
            "AA:BB:CC:01:02",
            "AA:BB:CC:01:02:0G",
            "00:00:00:00:00:00",
            "FF:FF:FF:FF:FF:FF",
            "AA:BB:CC:01:02:0F:11",
        ] {
            assert_eq!(Mac::leer(mala), None, "{mala}");
        }
    }

    #[test]
    fn paquete_magico_de_102_bytes() {
        let mac = Mac([1, 2, 3, 4, 5, 6]);
        let p = mac.paquete_magico();
        assert_eq!(&p[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&p[6 + i * 6..12 + i * 6], &mac.0);
        }
    }
}
