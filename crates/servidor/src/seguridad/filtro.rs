//! Filtro de IPs (solo red privada) y límite de intentos de autenticación por IP.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Intentos fallidos antes de bloquear una IP.
pub const INTENTOS_MAXIMOS: u32 = 5;
/// Duración del bloqueo tras agotar los intentos.
pub const DURACION_BLOQUEO: Duration = Duration::from_secs(60);

/// IPs de red privada o loopback. Cualquier IP pública se rechaza.
pub fn es_ip_privada(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_private() || v4.is_loopback();
            }
            // Loopback y direcciones locales únicas (fc00::/7)
            v6.is_loopback() || (v6.segments()[0] & 0xFE00) == 0xFC00
        }
    }
}

/// Decide si una IP puede conectarse según la red y la lista opcional `ips_permitidas`.
pub fn ip_aceptada(ip: IpAddr, permitidas: &[IpAddr]) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        _ => ip,
    };
    es_ip_privada(ip) && (permitidas.is_empty() || permitidas.contains(&ip))
}

#[derive(Default)]
struct Registro {
    fallos: u32,
    bloqueado_hasta: Option<Instant>,
}

/// Cuenta fallos de autenticación por IP y bloquea temporalmente.
#[derive(Default)]
pub struct LimitadorIntentos {
    registros: Mutex<HashMap<IpAddr, Registro>>,
}

impl LimitadorIntentos {
    /// `Err(restante)` si la IP está bloqueada.
    pub fn verificar(&self, ip: IpAddr, ahora: Instant) -> Result<(), Duration> {
        let mut registros = self.registros.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = registros.get_mut(&ip)
            && let Some(hasta) = r.bloqueado_hasta
        {
            if ahora < hasta {
                return Err(hasta - ahora);
            }
            r.bloqueado_hasta = None;
            r.fallos = 0;
        }
        Ok(())
    }

    pub fn registrar_fallo(&self, ip: IpAddr, ahora: Instant) {
        let mut registros = self.registros.lock().unwrap_or_else(|e| e.into_inner());
        let r = registros.entry(ip).or_default();
        r.fallos += 1;
        if r.fallos >= INTENTOS_MAXIMOS {
            r.bloqueado_hasta = Some(ahora + DURACION_BLOQUEO);
        }
    }

    pub fn registrar_exito(&self, ip: IpAddr) {
        let mut registros = self.registros.lock().unwrap_or_else(|e| e.into_inner());
        registros.remove(&ip);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn clasifica_ips() {
        let privadas = [
            "192.168.100.10",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "127.0.0.1",
            "::1",
            "fd00::1",
            "::ffff:192.168.1.5",
        ];
        for ip in privadas {
            assert!(
                es_ip_privada(ip.parse().unwrap()),
                "{ip} debería ser privada"
            );
        }
        let publicas = [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "2800:200::1",
            "::ffff:8.8.8.8",
            "0.0.0.0",
        ];
        for ip in publicas {
            assert!(
                !es_ip_privada(ip.parse().unwrap()),
                "{ip} debería ser pública"
            );
        }
    }

    #[test]
    fn respeta_lista_permitida() {
        let windows = IpAddr::V4(Ipv4Addr::new(192, 168, 100, 50));
        let otra = IpAddr::V4(Ipv4Addr::new(192, 168, 100, 51));
        assert!(ip_aceptada(otra, &[]));
        assert!(ip_aceptada(windows, &[windows]));
        assert!(!ip_aceptada(otra, &[windows]));
        // IPv4 mapeada en IPv6 se compara como IPv4
        let mapeada = IpAddr::V6(Ipv4Addr::new(192, 168, 100, 50).to_ipv6_mapped());
        assert!(ip_aceptada(mapeada, &[windows]));
        // Una IP pública nunca, aunque esté en la lista
        let publica = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
        assert!(!ip_aceptada(publica, &[publica]));
        assert!(!ip_aceptada(
            IpAddr::V6(Ipv6Addr::new(0x2800, 0x200, 0, 0, 0, 0, 0, 1)),
            &[]
        ));
    }

    #[test]
    fn bloquea_tras_cinco_fallos_y_libera_despues() {
        let l = LimitadorIntentos::default();
        let ip: IpAddr = "192.168.1.9".parse().unwrap();
        let t0 = Instant::now();
        for _ in 0..INTENTOS_MAXIMOS - 1 {
            l.registrar_fallo(ip, t0);
            assert!(l.verificar(ip, t0).is_ok());
        }
        l.registrar_fallo(ip, t0);
        assert!(l.verificar(ip, t0).is_err());
        assert!(l.verificar(ip, t0 + Duration::from_secs(30)).is_err());
        assert!(
            l.verificar(ip, t0 + DURACION_BLOQUEO + Duration::from_millis(1))
                .is_ok()
        );
        // Tras el bloqueo, el contador vuelve a cero
        l.registrar_fallo(ip, t0 + DURACION_BLOQUEO * 2);
        assert!(l.verificar(ip, t0 + DURACION_BLOQUEO * 2).is_ok());
    }

    #[test]
    fn exito_reinicia_contador_y_ips_independientes() {
        let l = LimitadorIntentos::default();
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let t = Instant::now();
        for _ in 0..INTENTOS_MAXIMOS {
            l.registrar_fallo(a, t);
        }
        assert!(l.verificar(a, t).is_err());
        assert!(l.verificar(b, t).is_ok());
        l.registrar_exito(b);
        for _ in 0..INTENTOS_MAXIMOS - 1 {
            l.registrar_fallo(b, t);
        }
        l.registrar_exito(b);
        l.registrar_fallo(b, t);
        assert!(l.verificar(b, t).is_ok());
    }
}
