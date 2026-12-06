//! Verificación del certificado por huella fijada (estilo SSH), no por autoridad certificadora.
//!
//! La firma del handshake TLS 1.3 sí se verifica con la clave del certificado:
//! así se prueba que el servidor posee la clave privada de la huella aceptada.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

/// Huella SHA-256 en formato `AB:CD:...`.
pub fn huella(certificado: &[u8]) -> String {
    Sha256::digest(certificado)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[derive(Debug)]
struct VerificadorHuella {
    esperada: Option<String>,
    vista: Arc<Mutex<Option<String>>>,
    proveedor: Arc<CryptoProvider>,
}

impl ServerCertVerifier for VerificadorHuella {
    fn verify_server_cert(
        &self,
        certificado: &CertificateDer<'_>,
        _intermedios: &[CertificateDer<'_>],
        _nombre: &ServerName<'_>,
        _ocsp: &[u8],
        _ahora: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let recibida = huella(certificado);
        if let Ok(mut v) = self.vista.lock() {
            *v = Some(recibida.clone());
        }
        match &self.esperada {
            Some(esperada) if esperada.eq_ignore_ascii_case(&recibida) => {
                Ok(ServerCertVerified::assertion())
            }
            Some(_) => Err(rustls::Error::General(
                "la huella del servidor no coincide".into(),
            )),
            // Sin huella guardada: se completa el handshake solo para mostrar la huella;
            // `conectar` corta antes de enviar la contraseña.
            None => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        mensaje: &[u8],
        certificado: &CertificateDer<'_>,
        firma: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            mensaje,
            certificado,
            firma,
            &self.proveedor.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        mensaje: &[u8],
        certificado: &CertificateDer<'_>,
        firma: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            mensaje,
            certificado,
            firma,
            &self.proveedor.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.proveedor
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub(crate) fn configuracion_cliente(
    esperada: Option<String>,
    vista: Arc<Mutex<Option<String>>>,
) -> Arc<rustls::ClientConfig> {
    // ring no ofrece intercambio post-cuántico (por eso está marcado obsoleto en rustls 0.23.48);
    // se mantiene para no depender de aws-lc-rs (CMake/NASM en Windows). Ver ADR-007.
    #[allow(deprecated)]
    let proveedor = Arc::new(rustls::crypto::ring::default_provider());
    let verificador = VerificadorHuella {
        esperada,
        vista,
        proveedor: proveedor.clone(),
    };
    let config = rustls::ClientConfig::builder_with_provider(proveedor)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map(|b| {
            b.dangerous()
                .with_custom_certificate_verifier(Arc::new(verificador))
                .with_no_client_auth()
        });
    match config {
        Ok(c) => Arc::new(c),
        // TLS 1.3 con ring siempre está disponible; si no, se usa la configuración por defecto,
        // que rechazará el certificado autofirmado (falla segura).
        Err(_) => Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth(),
        ),
    }
}
