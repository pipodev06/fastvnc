#!/usr/bin/env bash
# Atajo de desarrollo: instala en el host el servidor recién compilado como servicio que lee
# un VNC (modo VNC de paquete/linux/instalar.sh).
#
# Uso (en el host, desde la carpeta del código ya compilado):
#   sudo scripts/instalar-servidor.sh [--escucha IP:PUERTO] [--fuente IP:PUERTO] [otras opciones]
#
#   --fuente   VNC de origen (equivale a --vnc). En una instalación nueva sin --fuente, la
#              IP de --escucha con el puerto 5900 (el VNC de QEMU).
# Las demás opciones (--instancia, --independiente, --listar, --importar, --simular…) pasan
# tal cual a instalar.sh. Una instalación existente conserva configuración y huella.
set -euo pipefail

RAIZ="$(cd "$(dirname "$0")/.." && pwd)"
ARGS=(--binario "$RAIZ/target/release/fastvnc-servidor")
ESCUCHA=""
FUENTE=""
CON_VNC=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --escucha) ESCUCHA="${2:-}"; ARGS+=(--escucha "$ESCUCHA"); shift 2 ;;
    --fuente) FUENTE="${2:-}"; shift 2 ;;
    --vnc|--instancia|--listar) CON_VNC=1; ARGS+=("$1"); shift ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    *) ARGS+=("$1"); shift ;;
  esac
done
if [[ -z "$FUENTE" && -n "$ESCUCHA" && $CON_VNC -eq 0 ]]; then FUENTE="${ESCUCHA%:*}:5900"; fi
if [[ -n "$FUENTE" ]]; then
  ARGS=(--vnc "$FUENTE" "${ARGS[@]}")
elif [[ $CON_VNC -eq 0 ]]; then
  ARGS=(--vnc "${ARGS[@]}")
fi

exec "$RAIZ/paquete/linux/instalar.sh" "${ARGS[@]}"
