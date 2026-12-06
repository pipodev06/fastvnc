//! MAC de un equipo de la red local, para Wake-on-LAN (ADR-027).

use fastvnc_cliente::wol::Mac;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};

/// IPv4 del equipo: la IP escrita o, si es un nombre, la primera que resuelve.
pub fn ipv4_de(host: &str, puerto: u16) -> Option<Ipv4Addr> {
    (host.trim(), puerto)
        .to_socket_addrs()
        .ok()?
        .find_map(|d| match d.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
}

/// MAC de una IP de la misma red, desde la caché ARP de Windows (tras una conexión TCP
/// la entrada ya existe). `None` fuera de la red local o en otros sistemas.
#[cfg(windows)]
pub fn mac_de(ip: Ipv4Addr) -> Option<Mac> {
    use windows_sys::Win32::NetworkManagement::IpHelper::SendARP;
    if ip.is_loopback() || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
        return None;
    }
    let mut mac = [0u8; 8];
    let mut largo = mac.len() as u32;
    // SAFETY: SendARP escribe como mucho `largo` bytes en `mac`, un búfer propio de 8 bytes.
    let resultado = unsafe {
        SendARP(
            u32::from_ne_bytes(ip.octets()),
            0,
            mac.as_mut_ptr().cast(),
            &mut largo,
        )
    };
    if resultado != 0 || largo != 6 {
        return None;
    }
    let mut seis = [0u8; 6];
    seis.copy_from_slice(&mac[..6]);
    Mac::leer(&Mac(seis).to_string())
}

#[cfg(not(windows))]
pub fn mac_de(_ip: Ipv4Addr) -> Option<Mac> {
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Manual: `FASTVNC_IP_ARP=192.168.1.10 cargo test -p fastvnc-visor mac_real -- --ignored`.
    #[test]
    #[ignore]
    fn mac_real() {
        let Ok(ip) = std::env::var("FASTVNC_IP_ARP") else {
            return;
        };
        let ip = ipv4_de(&ip, 0).unwrap();
        let _ = std::net::TcpStream::connect_timeout(
            &(ip, 22).into(),
            std::time::Duration::from_secs(1),
        );
        println!("MAC de {ip}: {:?}", mac_de(ip).map(|m| m.to_string()));
    }
}
