#!/usr/bin/env bash
# Compila el servidor para Windows y arma en target/paquetes/:
#   fastvnc-servidor-windows.zip         los dos ejecutables, los scripts de instalación y un LEEME.
#   FastVNC-Servidor_<versión>_x64-setup.exe   instalador (NSIS) que ejecuta instalar.ps1.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p fastvnc-servidor
destino=target/paquetes/fastvnc-servidor-windows
rm -rf "$destino" "$destino.zip"
mkdir -p "$destino"
cp target/release/fastvnc-servidor.exe target/release/fastvnc-servidor-fondo.exe "$destino/"
cp paquete/windows/instalar.ps1 paquete/windows/desinstalar.ps1 paquete/windows/LEEME.txt "$destino/"
powershell -NoProfile -Command "Compress-Archive -Path '$destino/*' -DestinationPath '$destino.zip'"
ls -la "$destino.zip"

# Instalador .exe: usa el NSIS que descarga Tauri (o el que haya en el PATH).
version="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
makensis="$(command -v makensis || ls "$LOCALAPPDATA"/tauri/NSIS*/makensis.exe 2>/dev/null | head -1 || true)"
if [[ -n "$makensis" ]]; then
  salida="target/paquetes/FastVNC-Servidor_${version}_x64-setup.exe"
  MSYS2_ARG_CONV_EXCL='*' "$makensis" /V2 "/DVERSION=$version" "/DORIGEN=$(cd "$destino" && pwd -W)"     "/DSALIDA=$(pwd -W)/$salida" paquete/windows/instalador.nsi
  ls -la "$salida"
else
  echo "Aviso: no hay makensis; solo se generó el .zip." >&2
fi
