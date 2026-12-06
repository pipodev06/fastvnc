// Contrato tipado con el backend Rust (apps/visor/src-tauri/src/lib.rs).
import { Channel, invoke } from "@tauri-apps/api/core";

export interface InfoSesion {
  /** Identificador de la sesión para los demás comandos. */
  id: number;
  nombre_servidor: string;
  nombre_pantalla: string;
  ancho: number;
  alto: number;
  fps_objetivo: number;
  huella: string;
  /** Bits de `CAPACIDAD`. */
  capacidades: number;
  /** false en modo compatibilidad (VNC sin cifrar). */
  cifrado: boolean;
}

/** Bits de `Hola.capacidades` (crates/protocolo/src/mensajes.rs). */
export const CAPACIDAD = {
  calidadEnVivo: 1,
  fuenteVnc: 1 << 1,
  fuenteWindows: 1 << 2,
  fuenteX11: 1 << 3,
  portapapeles: 1 << 4,
  calidadAdaptativa: 1 << 5,
  estadisticas: 1 << 6,
  monitores: 1 << 7,
  archivos: 1 << 8,
  explorar: 1 << 9,
  pausaVideo: 1 << 10,
} as const;

export interface EntradaCarpeta {
  nombre: string;
  carpeta: boolean;
  tamano: number;
  /** Segundos desde 1970 (0 si no se sabe). */
  modificado: number;
  /** Ruta completa; solo en las carpetas de inicio. */
  destino: string;
}

export interface ContenidoCarpeta {
  id: number;
  ruta: string;
  padre: string | null;
  entradas: EntradaCarpeta[];
  recortada: boolean;
  error: string;
}

export type EstadoArchivo = "en_cola" | "enviando" | "listo" | "error" | "cancelado";

export interface InfoMonitor {
  nombre: string;
  ancho: number;
  alto: number;
  principal: boolean;
}

export type NivelCalidad = "Automatica" | "Alta" | "Equilibrada" | "Baja";
export type Sistema = "linux" | "windows";

export type ErrorVisor =
  | { tipo: "huella_desconocida"; huella: string }
  | { tipo: "huella_cambiada"; esperada: string; recibida: string }
  | { tipo: "contrasena_rechazada"; mensaje: string }
  | { tipo: "es_vnc"; mensaje: string }
  | { tipo: "error"; mensaje: string };

export interface EquipoGuardado {
  host: string;
  puerto: number;
  nombre: string;
  alias: string | null;
  sistema: Sistema | null;
  /** Segundos desde 1970. */
  ultimo_uso: number;
  contrasena_guardada: boolean;
  /** Servidor VNC sin fastvnc-servidor (modo compatibilidad, sin cifrar). */
  vnc: boolean;
  /** MAC para Wake-on-LAN (`AA:BB:CC:DD:EE:FF`); null si no se conoce. */
  mac: string | null;
}

export type EventoSesion =
  | { tipo: "resolucion"; ancho: number; alto: number }
  | { tipo: "latencia"; rtt_ms: number }
  | { tipo: "desconectado"; motivo: string }
  | { tipo: "aviso"; mensaje: string }
  | ({ tipo: "servidor" } & EstadisticasServidor)
  | { tipo: "monitores"; monitores: InfoMonitor[]; actual: number; aviso: string }
  | {
      tipo: "archivo";
      id: number;
      nombre: string;
      tamano: number;
      confirmado: number;
      estado: EstadoArchivo;
      detalle: string;
      /** Del equipo remoto a este PC. */
      bajada: boolean;
    };

/** Lo que mide el servidor, una vez por segundo (servidores con la capacidad ESTADISTICAS). */
export interface EstadisticasServidor {
  fps: number;
  kbps: number;
  conversion_ms: number;
  codificacion_ms: number;
  codificador: string;
  fps_maximo: number;
  qp: number;
  bitrate_kbps: number;
  /** null: nivel de calidad elegido a mano. */
  escalon: number | null;
}

/** Tipos de paquete del canal binario de video. */
export const PAQUETE_VIDEO = 1;
export const PAQUETE_CURSOR = 2;

export function esErrorVisor(e: unknown): e is ErrorVisor {
  return typeof e === "object" && e !== null && "tipo" in e;
}

export function mensajeDeError(e: unknown): string {
  if (esErrorVisor(e)) {
    if (e.tipo === "error" || e.tipo === "contrasena_rechazada" || e.tipo === "es_vnc")
      return e.mensaje;
    if (e.tipo === "huella_desconocida")
      return "Servidor nuevo. Confirma su huella para continuar.";
    return "La huella del servidor cambió.";
  }
  return String(e);
}

/**
 * `contrasena` vacía o nula: se usa la guardada en el Administrador de credenciales.
 * `vnc`: modo compatibilidad, para un servidor VNC sin fastvnc-servidor (sin cifrar).
 */
export function conectar(
  host: string,
  puerto: number,
  contrasena: string | null,
  recordar: boolean,
  vnc: boolean,
  canalVideo: Channel<ArrayBuffer>,
  canalEventos: Channel<EventoSesion>,
): Promise<InfoSesion> {
  return invoke<InfoSesion>("conectar", {
    host,
    puerto,
    contrasena,
    recordar,
    vnc,
    canalVideo,
    canalEventos,
  });
}

export function reconectar(
  sesion: number,
  canalVideo: Channel<ArrayBuffer>,
  canalEventos: Channel<EventoSesion>,
): Promise<InfoSesion> {
  return invoke<InfoSesion>("reconectar", { sesion, canalVideo, canalEventos });
}

export function listarEquipos(): Promise<EquipoGuardado[]> {
  return invoke<EquipoGuardado[]>("listar_equipos");
}

export function olvidarEquipo(host: string, puerto: number): Promise<void> {
  return invoke("olvidar_equipo", { host, puerto });
}

export function renombrarEquipo(host: string, puerto: number, alias: string): Promise<void> {
  return invoke("renombrar_equipo", { host, puerto, alias });
}

/** MAC para Wake-on-LAN; vacía la quita. */
export function fijarMac(host: string, puerto: number, mac: string): Promise<void> {
  return invoke("fijar_mac", { host, puerto, mac });
}

/** Envía el paquete mágico de Wake-on-LAN al equipo guardado. */
export function encenderEquipo(host: string, puerto: number): Promise<void> {
  return invoke("encender_equipo", { host, puerto });
}

/** Milisegundos que tardó en aceptar la conexión TCP, o null si no respondió. */
export function sondear(host: string, puerto: number): Promise<number | null> {
  return invoke<number | null>("sondear", { host, puerto });
}

/** Servidor FastVNC anunciado en la LAN (mDNS). */
export interface EquipoEnRed {
  nombre: string;
  host: string;
  puerto: number;
  /** "windows", "x11", "vnc" u otro valor de un servidor más nuevo. */
  fuente: string;
  huella_corta: string;
}

/** Servidores anunciados en la LAN; la primera llamada inicia la búsqueda. */
export function equiposEnRed(): Promise<EquipoEnRed[]> {
  return invoke<EquipoEnRed[]>("equipos_en_red");
}

/** Servidor VNC sin FastVNC encontrado al barrer la red. */
export interface VncEnRed {
  host: string;
  puerto: number;
  seguridad: "sin_contrasena" | "con_contrasena" | "no_soportada";
  /** Métodos de seguridad ofrecidos (números RFB). */
  metodos: number[];
  /** Motivo de rechazo que envió el servidor, si lo hubo. */
  motivo: string | null;
}

/**
 * Barre redes y puertos en busca de VNC. Texto vacío: automático (la /24 de cada red local,
 * puertos 5900–5920). Tarda unos segundos.
 */
export function buscarVnc(redes: string, puertos: string): Promise<VncEnRed[]> {
  return invoke<VncEnRed[]>("buscar_vnc", { redes, puertos });
}

export function detenerBusqueda(): Promise<void> {
  return invoke("detener_busqueda");
}

/** Envía archivos (rutas locales) al equipo remoto. */
export function enviarArchivos(sesion: number, rutas: string[]): Promise<void> {
  return invoke("enviar_archivos", { sesion, rutas });
}

/** Abre el selector de archivos y envía los elegidos; false si no eligió ninguno. */
export function elegirArchivos(sesion: number): Promise<boolean> {
  return invoke("elegir_archivos", { sesion });
}

/** Contenido de una carpeta del equipo remoto (ruta vacía: carpetas de inicio). */
export function listarCarpeta(sesion: number, ruta: string): Promise<ContenidoCarpeta> {
  return invoke("listar_carpeta", { sesion, ruta });
}

/** Trae archivos del equipo remoto a Descargas\FastVNC de este PC. */
export function traerArchivos(sesion: number, rutas: string[]): Promise<void> {
  return invoke("traer_archivos", { sesion, rutas });
}

export function abrirDescargas(): Promise<void> {
  return invoke("abrir_descargas");
}

export function cancelarArchivo(sesion: number, id: number): Promise<void> {
  return invoke("cancelar_archivo", { sesion, id });
}

/** Pide ver otro monitor del equipo remoto (0 = el principal). */
export function elegirMonitor(sesion: number, indice: number): Promise<void> {
  return invoke("elegir_monitor", { sesion, indice });
}

export function ajustarCalidad(sesion: number, nivel: NivelCalidad): Promise<void> {
  return invoke("ajustar_calidad", { sesion, nivel });
}

/** Presiona los scancodes en orden y los suelta al revés. */
export function enviarCombinacion(sesion: number, scancodes: number[]): Promise<void> {
  return invoke("enviar_combinacion", { sesion, scancodes });
}

/** Preferencia "Compartir portapapeles": el backend la consulta en cada sesión. */
export function compartirPortapapeles(activo: boolean): Promise<void> {
  return invoke("compartir_portapapeles", { activo });
}

export function capturarTeclasSistema(activa: boolean): Promise<void> {
  return invoke("capturar_teclas_sistema", { activa });
}

export function confirmarHuella(host: string, puerto: number, huella: string): Promise<void> {
  return invoke("confirmar_huella", { host, puerto, huella });
}

export function enviarTecla(sesion: number, scancode: number, presionada: boolean): Promise<void> {
  return invoke("enviar_tecla", { sesion, scancode, presionada });
}

export function enviarMouse(
  sesion: number,
  x: number,
  y: number,
  botones: number,
  ruedaVertical: number,
  ruedaHorizontal: number,
): Promise<void> {
  return invoke("enviar_mouse", { sesion, x, y, botones, ruedaVertical, ruedaHorizontal });
}

/** Pausa o reanuda el vídeo de la sesión (pestaña oculta); el servidor deja de enviarlo. */
export function pausarVideo(sesion: number, pausado: boolean, capacidades: number): Promise<void> {
  return invoke("pausar_video", { sesion, pausado, capacidades });
}

export function pedirKeyframe(sesion: number): Promise<void> {
  return invoke("pedir_keyframe", { sesion });
}

/** Cierra una sesión y libera su identificador. */
export function desconectar(sesion: number): Promise<void> {
  return invoke("desconectar", { sesion });
}

/** Pone una sesión a la vista (o ninguna): solo ella recibe las teclas del sistema. */
export function activarSesion(sesion: number | null): Promise<void> {
  return invoke("activar_sesion", { sesion });
}
