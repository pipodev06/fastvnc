#!/usr/bin/env bash
# Atajo de desarrollo: quita el servicio del host (ver paquete/linux/desinstalar.sh).
#   sudo scripts/desinstalar-servidor.sh [--purgar]
set -euo pipefail
[[ $EUID -eq 0 ]] || { echo "Error: ejecútalo con sudo." >&2; exit 1; }
exec "$(cd "$(dirname "$0")/.." && pwd)/paquete/linux/desinstalar.sh" "$@"
