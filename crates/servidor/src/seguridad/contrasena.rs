//! Hash y verificación de la contraseña FastVNC con Argon2id.

use crate::archivos::escribir_privado;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use std::path::Path;

pub const LARGO_MINIMO: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum ErrorContrasena {
    #[error("la contraseña debe tener al menos {LARGO_MINIMO} caracteres")]
    MuyCorta,
    #[error("no hay contraseña configurada; ejecuta `fastvnc-servidor contrasena`")]
    NoConfigurada,
    #[error("archivo de contraseña inválido")]
    HashInvalido,
    #[error("no se pudo calcular el hash: {0}")]
    Hash(String),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
}

pub fn generar_hash(contrasena: &str) -> Result<String, ErrorContrasena> {
    if contrasena.chars().count() < LARGO_MINIMO {
        return Err(ErrorContrasena::MuyCorta);
    }
    Argon2::default()
        .hash_password(contrasena.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| ErrorContrasena::Hash(e.to_string()))
}

pub fn guardar(ruta: &Path, contrasena: &str) -> Result<(), ErrorContrasena> {
    let hash = generar_hash(contrasena)?;
    escribir_privado(ruta, hash.as_bytes())?;
    Ok(())
}

/// Hash cargado en memoria; la verificación es costosa a propósito (usar `spawn_blocking`).
#[derive(Clone)]
pub struct HashContrasena(String);

impl HashContrasena {
    /// Hash de una contraseña en memoria (puente local: no se guarda en disco).
    pub fn desde_contrasena(contrasena: &str) -> Result<Self, ErrorContrasena> {
        generar_hash(contrasena).map(Self)
    }

    pub fn cargar(ruta: &Path) -> Result<Self, ErrorContrasena> {
        let texto = match std::fs::read_to_string(ruta) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ErrorContrasena::NoConfigurada);
            }
            Err(e) => return Err(e.into()),
        };
        let texto = texto.trim().to_string();
        PasswordHash::new(&texto).map_err(|_| ErrorContrasena::HashInvalido)?;
        Ok(Self(texto))
    }

    /// Comparación en tiempo constante a cargo de argon2.
    pub fn verificar(&self, contrasena: &str) -> bool {
        match PasswordHash::new(&self.0) {
            Ok(hash) => Argon2::default()
                .verify_password(contrasena.as_bytes(), &hash)
                .is_ok(),
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn hash_y_verificacion() {
        let hash = generar_hash("contraseña-larga").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        let h = HashContrasena(hash);
        assert!(h.verificar("contraseña-larga"));
        assert!(!h.verificar("contraseña-largA"));
        assert!(!h.verificar(""));
    }

    #[test]
    fn rechaza_contrasena_corta() {
        assert!(matches!(
            generar_hash("1234567"),
            Err(ErrorContrasena::MuyCorta)
        ));
    }

    #[test]
    fn archivo_inexistente_indica_no_configurada() {
        let r = HashContrasena::cargar(Path::new("/no/existe/fastvnc.hash"));
        assert!(matches!(r, Err(ErrorContrasena::NoConfigurada)));
    }
}
