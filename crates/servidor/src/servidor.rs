//! Escucha TCP, filtro de IPs y aceptación TLS.

use crate::seguridad::filtro::ip_aceptada;
use crate::seguridad::tls::IdentidadTls;
use crate::sesion::{EstadoServidor, atender};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

const TIEMPO_TLS: Duration = Duration::from_secs(10);
/// Buffer de envío TCP por conexión: ~0,25 s de video a 8 Mbps.
const BUFFER_ENVIO: usize = 256 * 1024;

pub async fn ejecutar(estado: Arc<EstadoServidor>, identidad: &IdentidadTls) -> Result<(), String> {
    let aceptador = TlsAcceptor::from(
        identidad
            .configuracion_servidor()
            .map_err(|e| e.to_string())?,
    );
    let escucha = TcpListener::bind(estado.config.escucha)
        .await
        .map_err(|e| format!("no se pudo escuchar en {}: {e}", estado.config.escucha))?;
    tracing::info!(
        "FastVNC escuchando en {} (huella TLS {})",
        estado.config.escucha,
        identidad.huella
    );
    // Se retira al soltarse, también al detener el servidor.
    let _anuncio = anunciar(&estado, &identidad.huella);
    aceptar(escucha, aceptador, estado, senal_de_parada()).await;
    Ok(())
}

/// Acepta conexiones hasta que termine `parada` y atiende cada una en su propia tarea.
/// Lo usan el servidor normal y el puente local del visor.
pub(crate) async fn aceptar(
    escucha: TcpListener,
    aceptador: TlsAcceptor,
    estado: Arc<EstadoServidor>,
    parada: impl std::future::Future<Output = ()>,
) {
    tokio::pin!(parada);
    loop {
        tokio::select! {
            _ = &mut parada => {
                tracing::info!("deteniendo el servidor");
                return;
            }
            aceptada = escucha.accept() => {
                let (tcp, origen) = match aceptada {
                    Ok(par) => par,
                    Err(e) => {
                        tracing::warn!("error al aceptar conexión: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let ip = origen.ip();
                if !ip_aceptada(ip, &estado.config.ips_permitidas) {
                    tracing::warn!(%ip, "conexión rechazada: IP no permitida");
                    estado.registrar_acceso(ip, "", crate::accesos::EventoAcceso::IpNoPermitida);
                    continue;
                }
                let _ = tcp.set_nodelay(true);
                // Buffer de envío pequeño: con la red saturada la escritura se bloquea pronto
                // (señal de la calidad adaptativa) en vez de acumular segundos de retraso.
                let _ = socket2::SockRef::from(&tcp).set_send_buffer_size(BUFFER_ENVIO);
                let (aceptador, estado) = (aceptador.clone(), estado.clone());
                tokio::spawn(async move {
                    let tls = match tokio::time::timeout(TIEMPO_TLS, aceptador.accept(tcp)).await {
                        Ok(Ok(tls)) => tls,
                        // Conexión cerrada sin saludo TLS: el visor comprobando si el equipo responde.
                        Ok(Err(e)) if fastvnc_protocolo::es_cierre(&e) => {
                            tracing::debug!(%ip, "sondeo de disponibilidad");
                            return;
                        }
                        Ok(Err(e)) => {
                            tracing::warn!(%ip, "TLS fallido: {e}");
                            return;
                        }
                        Err(_) => {
                            tracing::warn!(%ip, "TLS: tiempo de espera agotado");
                            return;
                        }
                    };
                    tracing::info!(%ip, "conexión TLS establecida");
                    if let Err(e) = atender(tls, ip, estado).await {
                        if e.es_cierre_del_visor() {
                            tracing::info!(%ip, "sesión terminada: el visor cerró la conexión");
                            return;
                        }
                        tracing::warn!(%ip, "sesión terminada con error: {e}");
                    }
                });
            }
        }
    }
}

/// Ctrl+C o, en Linux, SIGTERM (lo que envía systemd al detener el servicio). Así el
/// servidor termina ordenado y retira su anuncio de la LAN.
async fn senal_de_parada() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Anuncia el servidor en la LAN si la configuración lo permite. Un fallo no impide
/// arrancar: solo deja de aparecer en la lista del visor.
fn anunciar(estado: &EstadoServidor, huella: &str) -> Option<fastvnc_descubrimiento::Anuncio> {
    use fastvnc_descubrimiento::TipoFuente;
    if !estado.config.anunciar {
        return None;
    }
    let fuente = match estado.config.fuente {
        crate::config::ConfigFuente::Rfb { .. } => TipoFuente::Vnc,
        crate::config::ConfigFuente::Pantalla { .. } if cfg!(windows) => TipoFuente::Windows,
        crate::config::ConfigFuente::Pantalla { .. } => TipoFuente::X11,
    };
    let escucha = estado.config.escucha;
    match fastvnc_descubrimiento::Anuncio::nuevo(
        &estado.nombre_equipo,
        escucha.ip(),
        escucha.port(),
        fuente,
        huella,
    ) {
        Ok(a) => {
            tracing::info!("anunciado en la LAN como _fastvnc._tcp");
            Some(a)
        }
        Err(e) => {
            tracing::warn!("no se pudo anunciar en la LAN: {e}");
            None
        }
    }
}
