#!/usr/bin/env bash
# Desinstala FastVNC Servidor.
#   ./desinstalar.sh                          Modo escritorio (tu usuario).
#   sudo ./desinstalar.sh                     Modo VNC: todas las instancias y el binario.
#   sudo ./desinstalar.sh --instancia NOMBRE  Modo VNC: solo esa instancia (esa VM).
#   Con --purgar también borra la configuración, el certificado y las contraseñas.
set -euo pipefail

PURGAR=0
INSTANCIA=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --purgar) PURGAR=1; shift ;;
    --instancia) INSTANCIA="${2:-}"; shift 2 ;;
    *) echo "Error: opción desconocida: $1" >&2; exit 1 ;;
  esac
done

if [[ $EUID -eq 0 ]]; then
  if [[ -n "$INSTANCIA" ]]; then
    [[ "$INSTANCIA" =~ ^[a-z0-9][a-z0-9-]{0,29}$ ]] || { echo "Error: nombre de instancia inválido." >&2; exit 1; }
    systemctl disable --now "fastvnc-servidor@$INSTANCIA" 2>/dev/null || true
    if [[ $PURGAR -eq 1 ]]; then
      rm -rf "/etc/fastvnc/$INSTANCIA.toml" "/var/lib/fastvnc/$INSTANCIA"
      echo "Instancia $INSTANCIA eliminada con su configuración y datos."
    else
      echo "Instancia $INSTANCIA detenida. Se conservan /etc/fastvnc/$INSTANCIA.toml y /var/lib/fastvnc/$INSTANCIA (usa --purgar para borrarlos)."
    fi
    exit 0
  fi
  for c in /etc/fastvnc/*.toml; do
    n="$(basename "$c" .toml)"
    [[ -f "$c" && "$n" != servidor ]] || continue
    systemctl disable --now "fastvnc-servidor@$n" 2>/dev/null || true
  done
  systemctl disable --now fastvnc-servidor 2>/dev/null || true
  rm -f /etc/systemd/system/fastvnc-servidor.service /etc/systemd/system/fastvnc-servidor@.service \
    /usr/local/bin/fastvnc-servidor
  systemctl daemon-reload
  if [[ $PURGAR -eq 1 ]]; then
    rm -rf /etc/fastvnc /var/lib/fastvnc
    userdel fastvnc 2>/dev/null || true
    echo "Servicio, instancias, configuración, datos y usuario eliminados."
  else
    echo "Servicio e instancias eliminados. Se conservan /etc/fastvnc y /var/lib/fastvnc (usa --purgar para borrarlos)."
  fi
  exit 0
fi

[[ -z "$INSTANCIA" ]] || { echo "Error: --instancia es del modo VNC: ejecútalo con sudo." >&2; exit 1; }
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/fastvnc"
DATOS="${XDG_DATA_HOME:-$HOME/.local/share}/fastvnc"

pkill -u "$USER" -f "bin/fastvnc-servidor(-fondo| fondo)" 2>/dev/null || true
rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/fastvnc-servidor.desktop"
rm -f "$HOME/.local/bin/fastvnc-servidor" "$HOME/.local/bin/fastvnc-servidor-fondo"
echo "FastVNC Servidor desinstalado."

if [[ $PURGAR -eq 1 ]]; then
  rm -rf "$CONFIG_DIR" "$DATOS"
  echo "Configuración y datos borrados."
else
  echo "Configuración conservada en $CONFIG_DIR y $DATOS (usa --purgar para borrarla)."
  echo "Si lo instalaste como servicio (modo VNC), ejecútalo con sudo."
fi
