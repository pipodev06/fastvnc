# Avisos de terceros

FastVNC se publica bajo la licencia MIT (ver `LICENSE`). Este archivo lista los componentes de terceros que usa y sus licencias. La lista exacta, con las dependencias transitivas, sale de `Cargo.lock` y `apps/visor/pnpm-lock.yaml`.

## Dependencias directas

| Componente | Versión | Licencia | Notas |
|---|---|---|---|
| Tauri | 2.13.0 | MIT OR Apache-2.0 | |
| tokio | 1.54.1 | MIT | |
| rustls | 0.23.48 | Apache-2.0 OR ISC OR MIT | |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | |
| rcgen | 0.14.10 | MIT OR Apache-2.0 | |
| des (RustCrypto) | 0.9.0 | MIT OR Apache-2.0 | |
| argon2 (RustCrypto) | 0.6.0 | MIT OR Apache-2.0 | |
| ffmpeg-next / ffmpeg-sys-next | 9.1.0 / 9.1.1 | WTFPL | Bindings a FFmpeg |
| openh264 (crate y código de OpenH264) | 0.9.10 | BSD-2-Clause | Se compila desde el código fuente; ver nota de patentes |
| serde | 1.0.229 | MIT OR Apache-2.0 | |
| postcard | 1.2.0 | MIT OR Apache-2.0 | |
| tracing | 0.1.44 | MIT | |
| keyring | 4.2.0 | MIT OR Apache-2.0 | Visor: Administrador de credenciales |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | Visor: hook de teclado |
| React / React DOM | 19.3.1 | MIT | |
| Vite | 8.4.1 | MIT | Solo desarrollo |
| TypeScript | 7.0.2 | Apache-2.0 | Solo desarrollo |

## Bibliotecas del sistema (enlace dinámico, no se redistribuyen)

| Componente | Versión | Licencia | Notas |
|---|---|---|---|
| FFmpeg (libavcodec, libavformat, libavutil) | libavcodec 62.11.100 | LGPL-2.1+ o GPL según la compilación de Ubuntu | Revisar antes de distribuir binarios |
| libva | 1.23.0 | MIT | |
| Intel Media Driver (`intel-media-va-driver-non-free`) | 26.1.2 | MIT y BSD-3-Clause; partes con componentes propietarios | Instalado por el propietario en el host |
| Microsoft Edge WebView2 Runtime | 158 | Términos de Microsoft | Lo provee Windows |

## Notas

- **H.264 y patentes:** OpenH264 compilado desde el código fuente no incluye la cobertura de patentes que Cisco da a sus binarios oficiales. Quien distribuya binarios de FastVNC debe evaluar si necesita licencias de patentes H.264 en su país o usar el binario de Cisco o el encoder por hardware.
- No se reutiliza código de TigerVNC, QEMU, RealVNC, UltraVNC, TightVNC, noVNC, AnyDesk ni RustDesk. La interoperabilidad con el VNC de QEMU se implementa a partir del RFC 6143 y de la documentación pública de las extensiones de QEMU.
