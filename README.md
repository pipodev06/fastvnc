<div align="center">

<img src="imagenes/logo.svg" alt="FastVNC" width="96">

# FastVNC

Escritorio remoto para la red local: ve y controla otro equipo desde Windows con video H.264 cifrado con TLS 1.3. Sin cuentas ni servicios en la nube.

![Versión](https://img.shields.io/github/v/release/pipodev06/fastvnc?label=versi%C3%B3n&color=2dd4c4)
![Plataformas](https://img.shields.io/badge/visor-Windows-0078d4)
![Plataformas](https://img.shields.io/badge/servidor-Windows%20%C2%B7%20Linux-6e7681)
![Rust](https://img.shields.io/badge/Rust-2024-dea584)
![Tauri](https://img.shields.io/badge/Tauri-2-24c8db)
![Licencia](https://img.shields.io/badge/licencia-MIT-2da44e)

[Descargas](#descargas) · [Funciones](#funciones) · [Cómo funciona](#cómo-funciona) · [Instalación](#instalación) · [Configuración](#configuración) · [Seguridad](#seguridad) · [Compilar](#compilar-desde-el-código)

![Inicio del visor](imagenes/inicio.png)

</div>

## Descargas

Baja solo lo que necesites desde la [última versión](https://github.com/pipodev06/fastvnc/releases/latest).

| Archivo | Para qué | Estado |
|---|---|---|
| `FastVNC-Visor_<versión>_x64-setup.exe` | Visor para Windows 10/11: desde aquí te conectas a otros equipos. | Probado |
| `FastVNC-Servidor_<versión>_x64-setup.exe` | Servidor para Windows: comparte el escritorio de ese equipo. | Compilado, instalador sin probar |
| `FastVNC-Servidor_<versión>_linux-x86_64.tar.gz` | Servidor para Linux con X11, o para VMs y otros servidores VNC. Incluye `instalar.sh`. | Probado en Ubuntu 26.04 (LXQt y MATE) |
| `FastVNC-Visor_<versión>_linux-x86_64.deb` / `.AppImage` | Visor para Linux. | Experimental, sin probar |
| `FastVNC-Visor_<versión>_macos-arm64.dmg` | Visor para macOS. | Experimental, sin probar |

## Funciones

| Video y pantalla | Control |
|---|---|
| H.264 decodificado por hardware en el visor (WebCodecs) · calidad adaptativa a la red · niveles Alta, Equilibrada y Baja · pantalla completa · cambio de monitor · estadísticas en vivo en una ventana movible | Teclado y mouse · teclas especiales y del sistema (Ctrl+Alt+Supr, Win+D…) · portapapeles de texto en los dos sentidos · hasta 6 sesiones a la vez en pestañas |
| **Archivos** | **Red** |
| Enviar archivos arrastrándolos o con un botón · explorar el equipo remoto y traer archivos · progreso, velocidad y cancelar | Descubrimiento automático en la LAN (mDNS) · barrido de servidores VNC · Wake-on-LAN · reconexión automática · lista de equipos recientes con latencia |

También funciona con servidores VNC que no son FastVNC (QEMU, Proxmox, x11vnc, wayvnc…) en **modo compatibilidad**: el visor abre un puente local que traduce el VNC. Esa conexión **no va cifrada** y el visor la marca con un aviso.

![Sesión remota](imagenes/sesion.png)

<details>
<summary>Ventana de estadísticas</summary>

![Estadísticas](imagenes/estadisticas.png)

</details>

## Cómo funciona

```
FastVNC Visor ──── TLS 1.3, puerto 5950 ────▶ FastVNC Servidor ────▶ pantalla del equipo
   (Windows)                                  (Windows o Linux X11)
                                                       └──▶ o un servidor VNC (VM, Proxmox…)
```

| Pieza | Qué hace |
|---|---|
| **FastVNC Visor** | App de escritorio (Tauri 2 + React). Decodifica el video por hardware, envía teclado y mouse, y gestiona las sesiones, los archivos y el portapapeles. |
| **FastVNC Servidor** | Captura la pantalla (DXGI en Windows, X11 en Linux, o lee un servidor VNC), la codifica en H.264 y la envía cifrada. Solo atiende una sesión a la vez. |

El servidor codifica por GPU cuando puede (Media Foundation en Windows, VAAPI en Linux) y, si no, con OpenH264 por CPU. Una sesión oculta en una pestaña pausa su video en el servidor y no consume CPU.

## Instalación

### Servidor en Windows

1. Ejecuta `FastVNC-Servidor_..._x64-setup.exe` como administrador.
2. Escribe la contraseña que pedirá el visor (mínimo 8 caracteres).
3. Anota la **huella TLS** que aparece al final: el visor la mostrará la primera vez para que la confirmes.

Arranca solo al iniciar sesión. Solo muestra el escritorio con la sesión abierta: no ve la pantalla de inicio de sesión, el bloqueo (Win+L) ni las ventanas de UAC.

### Servidor en Linux

Requiere Linux x86_64 con glibc 2.39 o superior (por ejemplo Ubuntu 24.04).

```bash
tar xzf FastVNC-Servidor_*_linux-x86_64.tar.gz
cd fastvnc-servidor-linux
./instalar.sh --escritorio                    # muestra tu sesión X11, sin sudo
sudo ./instalar.sh --vnc 127.0.0.1:5900       # o un servicio que lee un servidor VNC
./instalar.sh --simular                       # solo muestra lo que detectaría
```

El instalador pide la contraseña, arranca el servidor y muestra la huella TLS. En el modo escritorio hay que ejecutarlo dentro de la sesión gráfica; si usas Wayland, elige la sesión «X11» al iniciar sesión, o usa el modo VNC con `wayvnc`. Más detalles en `paquete/linux/LEEME.txt`.

### Visor

1. Instala `FastVNC-Visor_..._x64-setup.exe`.
2. Escribe la IP y el puerto (5950) del servidor, o pulsa **Conectar** en un equipo de «En la red».
3. La primera vez confirma la huella TLS comparándola con la que mostró el servidor.

## Configuración

El servidor lee `servidor.toml` (Windows: `%LOCALAPPDATA%\FastVNC`; Linux: `~/.config/fastvnc` o `/etc/fastvnc`). Tras editarlo, reinicia el servidor.

| Clave | Para qué |
|---|---|
| `escucha` | IP y puerto donde atiende, por ejemplo `192.168.1.20:5950`. |
| `ips_permitidas` | Lista de IPs que pueden conectar. Vacía: cualquier IP privada. |
| `nombre` | Nombre que muestra el visor. |
| `anunciar` | `false` para no anunciarse en la LAN. |
| `archivos`, `archivos_maximo_mb` | Recibir archivos del visor y su tamaño máximo. |
| `explorar_archivos` | Dejar que el visor explore carpetas y traiga archivos. |
| `[video]` | `encoder` (`auto`, GPU o CPU), `qp`, `bitrate_kbps` y `fps_maximo`. |
| `[fuente]` | `tipo = "pantalla"` (este equipo) o `tipo = "rfb"` con `host` y `puerto` de un servidor VNC. |

La contraseña se cambia con `fastvnc-servidor contrasena`. En el visor, **Ajustes** controla el tema, el color de acento, la tipografía, las redes y puertos que barre «Buscar VNC», el portapapeles y la captura de teclas del sistema.

## Seguridad

- La conexión va cifrada con **TLS 1.3**. El visor guarda la huella del certificado de cada servidor y avisa si cambia.
- La contraseña se guarda con **Argon2id**, y el visor puede recordarla en el Administrador de credenciales de Windows.
- El servidor **rechaza IPs públicas** y bloquea una IP por 60 s tras 5 contraseñas incorrectas.
- Cada acceso queda registrado (`accesos.log`) y el equipo controlado muestra un aviso al entrar, al salir y al recibir archivos.

> [!WARNING]
> - El **modo compatibilidad** (servidores VNC que no son FastVNC) viaja **sin cifrar**: úsalo solo en una red de confianza.
> - FastVNC está pensado para redes locales. No lo expongas directamente a internet; si necesitas acceso remoto, usa una VPN.
> - Compara siempre la huella TLS que muestra el visor con la que mostró el servidor al instalarlo.

## Compilar desde el código

Requisitos: Rust estable, Node 24 y pnpm. En Linux, para el visor, las dependencias de Tauri (`libwebkit2gtk-4.1-dev` y otras).

```bash
# Servidor (Windows o Linux)
cargo build --release -p fastvnc-servidor
cargo test -p fastvnc-servidor

# Visor
cd apps/visor
pnpm install
pnpm tauri build          # genera el instalador en target/release/bundle
```

Los instaladores se arman con `scripts/empaquetar-servidor-windows.sh` y `scripts/empaquetar-servidor-linux.sh`. El visor para Linux y macOS lo compila el flujo de GitHub Actions (`.github/workflows`).

## Límites conocidos

- Sin audio.
- El servidor no captura Wayland de forma directa: usa una sesión X11, o el modo VNC con `wayvnc`.
- El servidor atiende una sola sesión; el visor abre hasta 6 a la vez, una por equipo.
- El visor para Linux y macOS es experimental: WebCodecs y H.264 dependen del WebView de cada sistema.
- Los avisos en el escritorio de Linux necesitan `notify-send`.
- Con el encoder por CPU en equipos de 2-3 núcleos, la fluidez baja si el propio escritorio consume mucha CPU.
- OpenH264 se compila desde el código fuente y no incluye la cobertura de patentes H.264 que Cisco da a sus binarios: ver `THIRD_PARTY_NOTICES.md`.

## Licencia

[MIT](LICENSE). Los componentes de terceros y sus licencias están en [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
