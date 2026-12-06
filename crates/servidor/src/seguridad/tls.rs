//! Identidad TLS del servidor: certificado autofirmado persistente y su huella.

use crate::archivos::escribir_privado;
use crate::config::Configuracion;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct IdentidadTls {
    pub certificado: CertificateDer<'static>,
    clave: Vec<u8>,
    pub huella: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ErrorTls {
    #[error("no se pudo leer o guardar la identidad TLS: {0}")]
    Io(#[from] std::io::Error),
    #[error("no se pudo generar el certificado: {0}")]
    Generacion(#[from] rcgen::Error),
    #[error("configuración TLS inválida: {0}")]
    Rustls(#[from] rustls::Error),
}

/// Huella SHA-256 del certificado en formato `AB:CD:...` (la que el visor muestra al usuario).
pub fn huella(certificado: &[u8]) -> String {
    Sha256::digest(certificado)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

impl IdentidadTls {
    /// Carga el certificado existente o genera uno nuevo la primera vez.
    pub fn cargar_o_generar(config: &Configuracion) -> Result<Self, ErrorTls> {
        let (ruta_cert, ruta_clave) = (config.ruta_certificado(), config.ruta_clave());
        let (cert, clave) = if ruta_cert.exists() && ruta_clave.exists() {
            (std::fs::read(&ruta_cert)?, std::fs::read(&ruta_clave)?)
        } else {
            let generado = rcgen::generate_simple_self_signed(vec!["fastvnc".to_string()])?;
            let cert = generado.cert.der().to_vec();
            let clave = generado.signing_key.serialize_der();
            escribir_privado(&ruta_clave, &clave)?;
            escribir_privado(&ruta_cert, &cert)?;
            tracing::info!("certificado TLS generado en {}", ruta_cert.display());
            (cert, clave)
        };
        Ok(Self {
            huella: huella(&cert),
            certificado: CertificateDer::from(cert),
            clave,
        })
    }

    /// Identidad efímera, solo en memoria (puente local del visor). Devuelve también un
    /// secreto aleatorio derivado de la clave, útil como contraseña de un solo uso.
    pub fn temporal() -> Result<(Self, String), ErrorTls> {
        let generado = rcgen::generate_simple_self_signed(vec!["fastvnc".to_string()])?;
        let cert = generado.cert.der().to_vec();
        let clave = generado.signing_key.serialize_der();
        let secreto = Sha256::digest(&clave)
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok((
            Self {
                huella: huella(&cert),
                certificado: CertificateDer::from(cert),
                clave,
            },
            secreto,
        ))
    }

    /// Configuración rustls del servidor: solo TLS 1.3.
    pub fn configuracion_servidor(&self) -> Result<Arc<rustls::ServerConfig>, ErrorTls> {
        let clave = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.clave.clone()));
        let config =
            rustls::ServerConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
                .with_no_client_auth()
                .with_single_cert(vec![self.certificado.clone()], clave)?;
        Ok(Arc::new(config))
    }
}
