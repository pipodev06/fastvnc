#!/usr/bin/env bash
# Instala FastVNC Servidor en Linux. Un solo instalador con dos modos:
#
#   Escritorio  ./instalar.sh --escritorio
#               Muestra la sesión X11 de tu usuario. Sin sudo; arranca al iniciar sesión.
#   VNC         sudo ./instalar.sh --vnc [IP:PUERTO]
#               Servicio del sistema que lee un servidor VNC: una VM de QEMU/libvirt,
#               Proxmox, Xen, wayvnc, x11vnc… Arranca con el equipo. Cada VM tiene su
#               propia instancia del servicio, en su propio puerto.
#
# Sin modo, detecta qué hay (sesión gráfica, VMs de libvirt, VNC locales) y te deja elegir.
#
# Opciones:
#   --escucha IP:PUERTO   Dónde escucha el visor (por defecto la IP de la LAN y el primer
#                         puerto libre desde el 5950).
#   --monitor N           Escritorio: 0 = principal (por defecto); 1, 2… los demás.
#   --instancia NOMBRE    VNC: instancia a crear o actualizar (por defecto, el nombre de la
#                         VM elegida; la primera instalación es la instancia principal).
#   --independiente       VNC: la instancia nueva no copia el certificado y la contraseña
#                         de la principal (tendrá su propia huella).
#   --listar              VNC: muestra las instancias instaladas (con sudo).
#   --importar CARPETA    VNC: copia certificado y contraseñas de otra instalación
#                         (la huella TLS no cambia).
#   --binario RUTA        Instala este binario en vez de los del paquete (desarrollo).
#   --simular             Muestra lo detectado y lo que haría, sin cambiar nada.
#
# Es idempotente: al repetirlo actualiza el binario y conserva configuración, contraseñas
# y huella TLS.
set -euo pipefail

ORIGEN="$(cd "$(dirname "$0")" && pwd)"
MODO=""
VNC=""
NOMBRE_VM=""
ESCUCHA=""
MONITOR=0
INSTANCIA=""
INDEPENDIENTE=0
LISTAR=0
IMPORTAR=""
BINARIO=""
SIMULAR=0
PUERTOS_RESERVADOS=(80 81 443 5001 5900)
# Variables de entorno solo para probar con --simular sin tocar el sistema.
CONFIG_DIR="${FASTVNC_CONFIG_DIR:-/etc/fastvnc}"
DATOS_DIR="${FASTVNC_DATOS_DIR:-/var/lib/fastvnc}"

fallar() { echo "Error: $*" >&2; exit 1; }
paso() { echo "• $*"; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --escritorio) MODO=escritorio; shift ;;
    --vnc)
      MODO=vnc
      if [[ -n "${2:-}" && "${2:-}" != --* ]]; then VNC="$2"; shift; fi
      shift ;;
    --escucha) ESCUCHA="${2:-}"; shift 2 ;;
    --monitor) MONITOR="${2:-}"; shift 2 ;;
    --instancia) INSTANCIA="${2:-}"; MODO=vnc; shift 2 ;;
    --independiente) INDEPENDIENTE=1; shift ;;
    --listar) LISTAR=1; shift ;;
    --importar) IMPORTAR="${2:-}"; shift 2 ;;
    --binario) BINARIO="${2:-}"; shift 2 ;;
    --simular) SIMULAR=1; shift ;;
    -h|--help) sed -n '2,29p' "$0"; exit 0 ;;
    *) fallar "opción desconocida: $1" ;;
  esac
done

# ---------------------------------------------------------------- detección

ip_lan() { ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p'; }

hay_escritorio() {
  [[ -n "${DISPLAY:-}" && "${XDG_SESSION_TYPE:-x11}" == "x11" ]]
}

# ¿Responde un servidor VNC (saludo "RFB xxx.yyy") en host:puerto?
es_vnc() {
  local saludo
  saludo="$(timeout 2 bash -c "exec 3<>/dev/tcp/$1/$2 && head -c 12 <&3" 2>/dev/null || true)"
  [[ "$saludo" == RFB\ * ]]
}

# Líneas "IP:PUERTO|descripción|nombre de la VM" de los VNC encontrados.
detectar_vnc() {
  local vistos=" " d url host disp puerto
  if command -v virsh >/dev/null; then
    while read -r d; do
      [[ -n "$d" ]] || continue
      url="$(virsh -c qemu:///system domdisplay --type vnc "$d" 2>/dev/null || true)"
      [[ "$url" =~ ^vnc://([^:/]+|\[[^]]+\]):([0-9]+) ]] || continue
      host="${BASH_REMATCH[1]}"; disp="${BASH_REMATCH[2]}"
      [[ "$host" != localhost ]] || host=127.0.0.1
      puerto=$((5900 + disp))
      echo "$host:$puerto|VM de libvirt «$d»|$d"
      vistos+="$puerto "
    done < <(virsh -c qemu:///system list --name 2>/dev/null || true)
  fi
  if command -v ss >/dev/null; then
    while read -r direccion; do
      puerto="${direccion##*:}"
      host="${direccion%:*}"
      [[ "$vistos" != *" $puerto "* ]] || continue
      case "$host" in 0.0.0.0|\*|\[::\]|::) host=127.0.0.1 ;; esac
      host="${host#[}"; host="${host%]}"
      [[ "$host" != *:* ]] || continue # IPv6: se omite en la lista
      es_vnc "$host" "$puerto" || continue
      echo "$host:$puerto|VNC local|"
      vistos+="$puerto "
    done < <(ss -ltnH 2>/dev/null | awk '{print $4}' | grep -E ':59[0-9][0-9]$' | sort -u)
  fi
}

# Qué hay detrás de IP:PUERTO, según lo detectado: «VM de libvirt «x»» o «VNC local».
describir_vnc() {
  local destino texto nombre
  while IFS='|' read -r destino texto nombre; do
    if [[ "$destino" == "$1" || "${destino##*:}" == "${1##*:}" ]]; then
      echo "$texto"
      return
    fi
  done < <(detectar_vnc)
}

proxmox_aviso() {
  command -v qm >/dev/null || return 0
  echo
  echo "Proxmox: sus VMs no exponen un VNC fijo. Para leer una, actívalo en su configuración,"
  echo "por ejemplo:  qm set ID --args '-vnc 127.0.0.1:77,password=on'  (puerto 5977)"
  echo "y vuelve a ejecutar este instalador. Detalles en LEEME.txt."
}

elegir_binario() {
  if [[ -n "$BINARIO" ]]; then
    [[ -x "$BINARIO" ]] || fallar "no existe el binario $BINARIO."
    echo "$BINARIO"
    return
  fi
  local gpu="$ORIGEN/fastvnc-servidor-gpu" cpu="$ORIGEN/fastvnc-servidor"
  [[ -x "$cpu" ]] || fallar "falta fastvnc-servidor junto a este script."
  # Variante con GPU (VAAPI): solo si hay GPU y están las librerías de ffmpeg que pide.
  if [[ -x "$gpu" && -e /dev/dri/renderD128 ]] && ! ldd "$gpu" 2>&1 | grep -q "not found"; then
    echo "$gpu"
  else
    echo "$cpu"
  fi
}

validar_escucha() {
  [[ "$1" =~ ^[0-9.]+:[0-9]+$ ]] || fallar "$1 no es IP:PUERTO."
  local p
  for p in "${PUERTOS_RESERVADOS[@]}"; do
    [[ "${1##*:}" != "$p" ]] || fallar "el puerto $p está reservado; usa otro (recomendado 5950)."
  done
}

# ---------------------------------------------------------------- instancias (modo VNC)

# Valor de una clave de primer nivel o de [fuente] en un servidor.toml.
leer_clave() {
  sed -n "s/^$2 *= *\"\{0,1\}\([^\"]*\)\"\{0,1\}.*/\1/p" "$1" | head -1
}

# Líneas "instancia|config|IP:PUERTO del VNC|escucha|servicio" de lo instalado.
# La principal es /etc/fastvnc/servidor.toml (instancia vacía).
instancias() {
  [[ -r "$CONFIG_DIR" ]] || return 0
  local c nombre
  for c in "$CONFIG_DIR"/*.toml; do
    [[ -f "$c" ]] || continue
    nombre="$(basename "$c" .toml)"
    if [[ "$nombre" == servidor ]]; then
      echo "|$c|$(leer_clave "$c" host):$(leer_clave "$c" puerto)|$(leer_clave "$c" escucha)|fastvnc-servidor"
    else
      echo "$nombre|$c|$(leer_clave "$c" host):$(leer_clave "$c" puerto)|$(leer_clave "$c" escucha)|fastvnc-servidor@$nombre"
    fi
  done
}

# Instancia que ya muestra ese VNC: "instancia|escucha" o nada.
instancia_de_vnc() {
  local nombre config vnc escucha servicio
  while IFS='|' read -r nombre config vnc escucha servicio; do
    if [[ "$vnc" == "$1" ]]; then
      echo "$nombre|$escucha"
      return
    fi
  done < <(instancias)
}

# Primer puerto libre desde el 5950: ni de otra instancia ni en uso ni reservado.
puerto_libre() {
  local usados=" " p nombre config vnc escucha servicio
  while IFS='|' read -r nombre config vnc escucha servicio; do
    usados+="${escucha##*:} "
  done < <(instancias)
  usados+="$(ss -ltnH 2>/dev/null | awk '{print $4}' | sed 's/.*://' | tr '\n' ' ') "
  usados+="${PUERTOS_RESERVADOS[*]} "
  for ((p = 5950; p < 6000; p++)); do
    [[ "$usados" == *" $p "* ]] || { echo "$p"; return; }
  done
  fallar "no hay puertos libres entre 5950 y 5999; usa --escucha."
}

# Nombre de instancia válido a partir del de la VM: minúsculas, dígitos y guiones.
nombre_instancia() {
  local n
  n="$(echo "$1" | tr '[:upper:]' '[:lower:]' | sed 's/[^a-z0-9-]/-/g; s/--*/-/g; s/^-//; s/-$//' | cut -c1-30)"
  [[ -n "$n" && "$n" != servidor ]] || n="vnc-${VNC##*:}"
  echo "$n"
}

listar_instancias() {
  [[ -r "$CONFIG_DIR" ]] || fallar "ejecútalo con sudo para leer $CONFIG_DIR."
  local nombre config vnc escucha servicio hay=0
  while IFS='|' read -r nombre config vnc escucha servicio; do
    hay=1
    printf '  %-14s %-22s VNC %-22s %s  (%s)\n' "${nombre:-principal}" "escucha $escucha" "$vnc" \
      "$(systemctl is-active "$servicio" 2>/dev/null || true)" "$(describir_vnc "$vnc")"
  done < <(instancias)
  [[ $hay -eq 1 ]] || echo "No hay instancias instaladas."
}

if [[ $LISTAR -eq 1 ]]; then
  listar_instancias
  exit 0
fi

# ---------------------------------------------------------------- elección del modo

if [[ -z "$MODO" ]]; then
  echo "Buscando qué puede mostrar FastVNC en este equipo…"
  opciones=()
  descripciones=()
  nombres=()
  if hay_escritorio && [[ $EUID -ne 0 ]]; then
    opciones+=("escritorio")
    descripciones+=("Este escritorio (sesión X11 de $USER)")
    nombres+=("")
  fi
  while IFS='|' read -r destino texto nombre; do
    servida="$(instancia_de_vnc "$destino")"
    opciones+=("vnc:$destino")
    descripciones+=("$texto en $destino${servida:+ — ya servida en :${servida##*:}}")
    nombres+=("$nombre")
  done < <(detectar_vnc)
  opciones+=("vnc:")
  descripciones+=("Otro servidor VNC (escribir IP:PUERTO)")
  nombres+=("")

  echo
  for i in "${!opciones[@]}"; do
    printf '  %d) %s\n' "$((i + 1))" "${descripciones[$i]}"
  done
  proxmox_aviso
  [[ -r "$CONFIG_DIR" || ! -d "$CONFIG_DIR" ]] || echo "(Sin sudo no se ven las instancias ya instaladas.)"
  echo
  if [[ $SIMULAR -eq 1 ]]; then
    echo "Binario que se instalaría: $(basename "$(elegir_binario)")"
    echo "(--simular: no se cambió nada)"
    exit 0
  fi
  [[ -t 0 ]] || fallar "elige el modo con --escritorio o --vnc IP:PUERTO."
  read -rp "Elige una opción [1-${#opciones[@]}]: " n
  [[ "$n" =~ ^[0-9]+$ && $n -ge 1 && $n -le ${#opciones[@]} ]] || fallar "opción no válida."
  eleccion="${opciones[$((n - 1))]}"
  if [[ "$eleccion" == escritorio ]]; then
    MODO=escritorio
  else
    MODO=vnc
    VNC="${eleccion#vnc:}"
    NOMBRE_VM="${nombres[$((n - 1))]}"
  fi
fi

if [[ "$MODO" == vnc && -z "$VNC" && -z "$INSTANCIA" && ! -f "$CONFIG_DIR/servidor.toml" ]]; then
  [[ -t 0 ]] || fallar "indica el VNC con --vnc IP:PUERTO."
  read -rp "IP:PUERTO del servidor VNC: " VNC
fi
if [[ -n "$VNC" ]]; then
  [[ "$VNC" =~ ^[0-9.]+:[0-9]+$ ]] || fallar "$VNC no es IP:PUERTO."
fi
if [[ -n "$INSTANCIA" ]]; then
  [[ "$INSTANCIA" =~ ^[a-z0-9][a-z0-9-]{0,29}$ && "$INSTANCIA" != servidor ]] ||
    fallar "--instancia: usa minúsculas, dígitos y guiones (hasta 30), y no «servidor»."
fi
[[ "$MONITOR" =~ ^[0-9]+$ ]] || fallar "--monitor debe ser un número."
# Nombre de la VM si el VNC se dio a mano: se busca en libvirt.
if [[ "$MODO" == vnc && -n "$VNC" && -z "$NOMBRE_VM" ]]; then
  while IFS='|' read -r destino texto nombre; do
    if [[ "$destino" == "$VNC" ]]; then NOMBRE_VM="$nombre"; fi
  done < <(detectar_vnc)
fi

BIN_ORIGEN="$(elegir_binario)"
# Por lo que enlaza, no por el nombre: en desarrollo el binario con GPU se llama igual.
VARIANTE="CPU (OpenH264)"
if ldd "$BIN_ORIGEN" 2>/dev/null | grep -q 'libva\.so'; then VARIANTE="GPU (VAAPI) si el equipo la admite"; fi

# ---------------------------------------------------------------- modo escritorio

instalar_escritorio() {
  [[ $EUID -ne 0 ]] || fallar "el modo escritorio se instala con tu usuario, sin sudo: el servidor muestra tu escritorio."
  hay_escritorio || fallar "no hay una sesión X11 (DISPLAY=${DISPLAY:-vacío}, XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-?}). Ejecútalo en una terminal dentro del escritorio; si la sesión es Wayland, elige «X11» o «Xorg» al iniciar sesión."

  local bin="$HOME/.local/bin"
  local config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/fastvnc"
  local config="$config_dir/servidor.toml"
  local datos="${XDG_DATA_HOME:-$HOME/.local/share}/fastvnc"
  local autoarranque="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/fastvnc-servidor.desktop"

  paso "Deteniendo la versión anterior"
  pkill -u "$USER" -f "bin/fastvnc-servidor(-fondo| fondo)" 2>/dev/null && sleep 1 || true

  paso "Binario: video por $VARIANTE"
  mkdir -p "$bin" "$config_dir" "$datos"
  install -m 755 "$BIN_ORIGEN" "$bin/fastvnc-servidor"
  rm -f "$bin/fastvnc-servidor-fondo" # versiones anteriores
  chmod 700 "$config_dir" "$datos"

  if [[ -f "$config" ]]; then
    paso "Configuración existente conservada: $config"
  else
    if [[ -z "$ESCUCHA" ]]; then
      ESCUCHA="$(ip_lan):5950"
      [[ "$ESCUCHA" != :5950 ]] || fallar "no se detectó la IP de la LAN; usa --escucha IP:5950."
    fi
    validar_escucha "$ESCUCHA"
    cat > "$config" <<EOF
# Configuración de fastvnc-servidor (escritorio Linux X11). Ver LEEME.txt.
escucha = "$ESCUCHA"
directorio_datos = "$datos"

[fuente]
tipo = "pantalla"
monitor = $MONITOR

[video]
# auto = GPU (VAAPI) si el binario y el equipo lo permiten; si no, OpenH264 por CPU.
encoder = "auto"
fps_maximo = 30
bitrate_kbps = 6000
EOF
    chmod 600 "$config"
    paso "Configuración creada en $config (escucha $ESCUCHA)"
  fi

  if [[ ! -f "$datos/contrasena.hash" ]]; then
    echo "Elige la contraseña que pedirá el visor (mínimo 8 caracteres):"
    "$bin/fastvnc-servidor" contrasena --config "$config"
  fi

  mkdir -p "$(dirname "$autoarranque")"
  cat > "$autoarranque" <<EOF
[Desktop Entry]
Type=Application
Name=FastVNC Servidor
Comment=Permite ver y controlar este escritorio desde FastVNC Visor
Exec=$bin/fastvnc-servidor fondo --config $config
X-GNOME-Autostart-enabled=true
NoDisplay=true
EOF

  setsid "$bin/fastvnc-servidor" fondo --config "$config" </dev/null >/dev/null 2>&1 &
  sleep 2
  if pgrep -u "$USER" -f "bin/fastvnc-servidor fondo" >/dev/null; then
    paso "Servidor en marcha. Log: $config_dir/servidor.log"
  else
    echo "El servidor no arrancó. Revisa $config_dir/servidor.log" >&2
    tail -n 5 "$config_dir/servidor.log" >&2 || true
    exit 1
  fi
  FIN_CONFIG="$config"
  FIN_HUELLA=("$bin/fastvnc-servidor" huella --config "$config")
}

# ---------------------------------------------------------------- modo VNC (servicio)

# Unidad systemd. $1: ruta de la configuración; $2: carpeta de datos; $3: descripción.
# La de las instancias es una plantilla (fastvnc-servidor@.service) con %i.
unidad_systemd() {
  local grupos=""
  getent group render >/dev/null && grupos="SupplementaryGroups=render"
  cat <<EOF
[Unit]
Description=$3
Documentation=file://$1
# La IP de escucha debe existir y, si es una VM de libvirt, su VNC debe estar arriba.
After=network-online.target libvirtd.service
Wants=network-online.target

[Service]
Type=simple
User=fastvnc
Group=fastvnc
# Acceso a /dev/dri/renderD128 para VAAPI.
$grupos
ExecStart=/usr/local/bin/fastvnc-servidor iniciar --config $1
Restart=on-failure
RestartSec=3
Environment=RUST_LOG=info
UMask=0077

# Endurecimiento: solo lectura del sistema, escritura únicamente en su carpeta de datos.
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
ReadWritePaths=$2
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK
RestrictNamespaces=yes
RestrictRealtime=yes
RestrictSUIDSGID=yes
LockPersonality=yes
SystemCallArchitectures=native
DevicePolicy=closed
DeviceAllow=/dev/dri/renderD128 rw

[Install]
WantedBy=multi-user.target
EOF
}

# Decide qué instancia se instala o actualiza. Deja listas INSTANCIA, CONFIG, DATOS y
# SERVICIO. Sin --instancia: la que ya muestra ese VNC; si no hay principal, la principal;
# si no, una nueva con el nombre de la VM.
resolver_instancia() {
  local existente
  if [[ -z "$INSTANCIA" && -n "$VNC" ]]; then
    existente="$(instancia_de_vnc "$VNC")"
    if [[ -n "$existente" ]]; then
      INSTANCIA="${existente%%|*}"
    elif [[ -f "$CONFIG_DIR/servidor.toml" ]]; then
      INSTANCIA="$(nombre_instancia "${NOMBRE_VM:-}")"
    fi
  fi
  if [[ -z "$INSTANCIA" ]]; then
    CONFIG="$CONFIG_DIR/servidor.toml"
    DATOS="$DATOS_DIR"
    SERVICIO=fastvnc-servidor
  else
    CONFIG="$CONFIG_DIR/$INSTANCIA.toml"
    DATOS="$DATOS_DIR/$INSTANCIA"
    SERVICIO="fastvnc-servidor@$INSTANCIA"
  fi
  if [[ ! -f "$CONFIG" ]]; then
    [[ -n "$VNC" ]] || fallar "instancia nueva: indica su VNC con --vnc IP:PUERTO."
    [[ -n "$ESCUCHA" ]] || ESCUCHA="$(ip_lan):$(puerto_libre)"
    [[ "${ESCUCHA%:*}" != "" ]] || fallar "no se detectó la IP de la LAN; usa --escucha IP:PUERTO."
    validar_escucha "$ESCUCHA"
  fi
}

instalar_vnc() {
  [[ $EUID -eq 0 ]] || fallar "el modo VNC instala un servicio del sistema: ejecútalo con sudo${VNC:+ (sudo $0 --vnc $VNC)}."
  command -v systemctl >/dev/null || fallar "se necesita systemd."
  resolver_instancia
  local nueva=0
  [[ -f "$CONFIG" ]] || nueva=1

  if [[ $nueva -eq 1 ]] && ! es_vnc "${VNC%:*}" "${VNC##*:}"; then
    echo "Aviso: no respondió un servidor VNC en $VNC; se configura igual." >&2
  fi
  paso "Instancia: ${INSTANCIA:-principal} (servicio $SERVICIO)"

  paso "Usuario del servicio: fastvnc"
  if ! id fastvnc >/dev/null 2>&1; then
    useradd --system --no-create-home --home-dir "$DATOS_DIR" --shell /usr/sbin/nologin fastvnc
  fi
  if getent group render >/dev/null; then usermod -aG render fastvnc; fi

  paso "Binario: video por $VARIANTE"
  install -m 0755 "$BIN_ORIGEN" /usr/local/bin/fastvnc-servidor
  install -d -m 0750 -o root -g fastvnc "$CONFIG_DIR"
  install -d -m 0700 -o fastvnc -g fastvnc "$DATOS_DIR" "$DATOS"

  if [[ $nueva -eq 0 ]]; then
    paso "Configuración existente conservada: $CONFIG"
  else
    {
      echo "# Configuración de fastvnc-servidor. Tras editarla: sudo systemctl restart $SERVICIO"
      if [[ -n "$NOMBRE_VM" ]]; then
        echo "# Nombre visible en el visor: «$NOMBRE_VM (equipo)»."
        echo "nombre = \"$NOMBRE_VM\""
      fi
      cat <<EOF
escucha = "$ESCUCHA"
# ips_permitidas = ["192.168.1.10"]   # vacío = cualquier IP privada
directorio_datos = "$DATOS"

[fuente]
tipo = "rfb"
host = "${VNC%:*}"
puerto = ${VNC##*:}

[video]
# auto = GPU (VAAPI) si el binario y el equipo lo permiten; si no, OpenH264 por CPU.
encoder = "auto"
modo = "lp"      # VAAPI: lp = menor latencia (CQP); normal = bitrate constante
qp = 24          # menor = más calidad
fps_maximo = 60
EOF
    } > "$CONFIG"
    chown root:fastvnc "$CONFIG"
    chmod 0640 "$CONFIG"
    paso "Configuración creada en $CONFIG (escucha $ESCUCHA, VNC $VNC)"
  fi

  local f
  if [[ -n "$IMPORTAR" ]]; then
    paso "Importando datos de $IMPORTAR"
    for f in certificado.der clave.der contrasena.hash fuente.pass; do
      if [[ -f "$IMPORTAR/$f" ]]; then
        install -m 0600 -o fastvnc -g fastvnc "$IMPORTAR/$f" "$DATOS/$f"
      fi
    done
  elif [[ $nueva -eq 1 && -n "$INSTANCIA" && $INDEPENDIENTE -eq 0 ]]; then
    # Misma huella y contraseña que la principal: el visor no pregunta en cada VM.
    local copiados=0
    for f in certificado.der clave.der contrasena.hash; do
      if [[ -f "$DATOS_DIR/$f" ]]; then
        install -m 0600 -o fastvnc -g fastvnc "$DATOS_DIR/$f" "$DATOS/$f"
        copiados=$((copiados + 1))
      fi
    done
    [[ $copiados -eq 0 ]] || paso "Misma huella TLS y contraseña que la instancia principal"
  fi

  paso "Servicio systemd"
  if [[ -z "$INSTANCIA" ]]; then
    unidad_systemd "$CONFIG_DIR/servidor.toml" "$DATOS_DIR" \
      "FastVNC servidor (lee un VNC y lo envía al visor)" > /etc/systemd/system/fastvnc-servidor.service
    chmod 0644 /etc/systemd/system/fastvnc-servidor.service
  fi
  # La plantilla se escribe siempre: así una actualización también renueva las instancias.
  unidad_systemd "$CONFIG_DIR/%i.toml" "$DATOS_DIR/%i" \
    "FastVNC servidor, instancia %i (lee un VNC y lo envía al visor)" > /etc/systemd/system/fastvnc-servidor@.service
  chmod 0644 /etc/systemd/system/fastvnc-servidor@.service
  systemctl daemon-reload
  systemctl enable "$SERVICIO" >/dev/null 2>&1

  como_fastvnc() { runuser -u fastvnc -- /usr/local/bin/fastvnc-servidor "$@" --config "$CONFIG"; }

  if [[ ! -f "$DATOS/contrasena.hash" ]]; then
    [[ -t 0 ]] || fallar "falta la contraseña de FastVNC: sudo runuser -u fastvnc -- fastvnc-servidor contrasena --config $CONFIG"
    echo "Elige la contraseña que pedirá el visor (mínimo 8 caracteres):"
    como_fastvnc contrasena
  fi
  # Qué se va a mostrar: el VNC configurado y, si se reconoce, la VM a la que pertenece.
  local origen quien
  origen="$(leer_clave "$CONFIG" host):$(leer_clave "$CONFIG" puerto)"
  quien="$(describir_vnc "$origen")"
  paso "Mostrará: ${quien:-un VNC no reconocido} en $origen"

  if [[ ! -f "$DATOS/fuente.pass" && -t 0 ]]; then
    local clave
    read -rsp "Contraseña del VNC de ${quien:-$origen} (Enter si no tiene): " clave
    echo
    if [[ -n "$clave" ]]; then
      printf '%s\n' "$clave" | como_fastvnc contrasena-fuente --stdin >/dev/null
      paso "Contraseña del VNC guardada"
    fi
    unset clave
  fi

  systemctl restart "$SERVICIO"
  # El binario es común: las demás instancias en marcha pasan a la versión nueva.
  local otra nombre config vnc escucha servicio
  while IFS='|' read -r nombre config vnc escucha servicio; do
    otra="$servicio"
    if [[ "$otra" != "$SERVICIO" ]] && systemctl is-active --quiet "$otra"; then
      systemctl restart "$otra"
    fi
  done < <(instancias)
  sleep 1
  if systemctl is-active --quiet "$SERVICIO"; then
    paso "Servicio en marcha. Logs: journalctl -u $SERVICIO -f"
  else
    echo "El servicio no arrancó:" >&2
    journalctl -u "$SERVICIO" -n 5 --no-pager >&2 || true
    exit 1
  fi
  FIN_CONFIG="$CONFIG"
  FIN_HUELLA=(runuser -u fastvnc -- /usr/local/bin/fastvnc-servidor huella --config "$CONFIG")
}

if [[ $SIMULAR -eq 1 ]]; then
  echo "Modo: $MODO${VNC:+ (VNC en $VNC${NOMBRE_VM:+, VM «$NOMBRE_VM»})}"
  echo "Binario: $(basename "$BIN_ORIGEN"), video por $VARIANTE"
  if [[ "$MODO" == vnc ]]; then
    if [[ -r "$CONFIG_DIR" ]]; then
      resolver_instancia
      if [[ -f "$CONFIG" ]]; then
        echo "Actualizaría la instancia ${INSTANCIA:-principal} ($CONFIG)."
      else
        echo "Crearía la instancia ${INSTANCIA:-principal}: $CONFIG, escucha $ESCUCHA, servicio $SERVICIO."
      fi
    else
      echo "(Con sudo se vería qué instancia crearía o actualizaría.)"
    fi
  fi
  echo "(--simular: no se cambió nada)"
  exit 0
fi

case "$MODO" in
  escritorio) instalar_escritorio ;;
  vnc) instalar_vnc ;;
esac

puerto="$(sed -n 's/^escucha *= *"[^"]*:\([0-9]*\)".*/\1/p' "$FIN_CONFIG")"
if command -v ufw >/dev/null && systemctl is-active --quiet ufw 2>/dev/null; then
  echo
  echo "ufw está activo. Para permitir el visor desde la LAN (requiere sudo):"
  echo "  sudo ufw allow from 192.168.0.0/16 to any port ${puerto:-5950} proto tcp"
  echo "Si el visor no lo muestra en «En la red» (ufw suele permitir mDNS por defecto):"
  echo "  sudo ufw allow from 192.168.0.0/16 to any port 5353 proto udp"
fi
echo
echo "Huella TLS (el visor la mostrará la primera vez; deben coincidir):"
"${FIN_HUELLA[@]}"
