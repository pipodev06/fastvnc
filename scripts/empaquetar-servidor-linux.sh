#!/usr/bin/env bash
# Compila en el host Linux las dos variantes del servidor y arma
# target/paquetes/fastvnc-servidor-linux.tar.gz con un solo instalador:
#   fastvnc-servidor       video por CPU (OpenH264); funciona en cualquier Linux x86_64
#                          con glibc suficiente.
#   fastvnc-servidor-gpu   video por GPU (VAAPI); necesita las librerías de ffmpeg del
#                          sistema. El instalador la elige solo si están.
#
# Se ejecuta en el host, desde la raíz del código sincronizado.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release -p fastvnc-servidor
cargo build --release -p fastvnc-servidor --no-default-features --target-dir target/escritorio
destino=target/paquetes/fastvnc-servidor-linux
rm -rf "$destino" "$destino.tar.gz"
mkdir -p "$destino"
cp target/escritorio/release/fastvnc-servidor "$destino/fastvnc-servidor"
cp target/release/fastvnc-servidor "$destino/fastvnc-servidor-gpu"
strip "$destino/fastvnc-servidor" "$destino/fastvnc-servidor-gpu"
cp paquete/linux/instalar.sh paquete/linux/desinstalar.sh paquete/linux/LEEME.txt "$destino/"
chmod 755 "$destino"/*.sh "$destino"/fastvnc-servidor*
tar -C target/paquetes -czf "$destino.tar.gz" fastvnc-servidor-linux
ls -la "$destino.tar.gz"
# Versión mínima de glibc que pide cada binario (debe ser <= la del equipo destino).
for b in fastvnc-servidor fastvnc-servidor-gpu; do
  echo "$b: $(objdump -T "$destino/$b" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
done
