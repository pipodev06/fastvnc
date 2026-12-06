// Sin consola extra en Windows en compilaciones de lanzamiento.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fastvnc_visor_lib::ejecutar();
}
