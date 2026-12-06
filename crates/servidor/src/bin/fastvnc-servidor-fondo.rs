//! `fastvnc-servidor-fondo`: el servidor sin ventana de consola, para arrancarlo al
//! iniciar sesión en Windows. Los logs van a `servidor.log` junto a la configuración.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    fastvnc_servidor::fondo()
}
