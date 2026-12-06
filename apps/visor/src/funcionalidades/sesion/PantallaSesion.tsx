import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { SesionEnCurso } from "../../App";
import {
  CAPACIDAD,
  ajustarCalidad,
  mensajeDeError,
  capturarTeclasSistema,
  abrirDescargas,
  cancelarArchivo,
  desconectar,
  elegirArchivos,
  elegirMonitor,
  enviarArchivos,
  traerArchivos,
  enviarCombinacion,
  enviarMouse,
  enviarTecla,
  pausarVideo,
  pedirKeyframe,
  type EstadisticasServidor,
  type InfoMonitor,
  type NivelCalidad,
  type Sistema,
} from "../../compartido/ipc";
import { useNotificar } from "../../compartido/notificaciones";
import { usePreferencias } from "../../compartido/preferencias";
import { BarraSesion, MUESTRAS_HISTORIAL, type Historial } from "./BarraSesion";
import { OPCIONES_CALIDAD, type Escala } from "./calidad";
import { Decodificador, type Cursor, type Metricas } from "./decodificador";
import { AcumuladorRueda, FiltroAltGr } from "./entrada";
import { scancodeDe } from "./teclado";
import { cn } from "../../compartido/cn";
import { PanelArchivos, type EnvioArchivo } from "./PanelArchivos";
import { ModalExplorador } from "./ModalExplorador";

interface Props {
  sesion: SesionEnCurso;
  /** `inesperada`: la conexión se cayó (no la cerró el usuario) y conviene reintentar. */
  alTerminar: (motivo: string, inesperada: boolean) => void;
  /** Pestaña a la vista: solo ella toma el teclado, los archivos soltados y la pantalla completa. */
  activa: boolean;
  /** Avisa si esta sesión está en pantalla completa (la barra de pestañas se oculta). */
  alCompleta: (completa: boolean) => void;
}

// Botones del protocolo: bit0 izquierdo, bit1 central, bit2 derecho.
const BIT_BOTON = [1, 2, 4] as const;
const AVISO_COMPLETA_MS = 3500;

function bitBoton(boton: number): number | undefined {
  return BIT_BOTON[boton as 0 | 1 | 2];
}

const ignorar = () => undefined;

export function PantallaSesion({ sesion, alTerminar, activa, alCompleta }: Props) {
  const decRef = useRef<Decodificador | null>(null);
  const activaRef = useRef(activa);
  useEffect(() => {
    activaRef.current = activa;
  }, [activa]);
  const lienzoRef = useRef<HTMLCanvasElement>(null);
  const escenarioRef = useRef<HTMLDivElement>(null);
  const botonesRef = useRef(0);
  const teclasRef = useRef(new Set<number>());
  const terminadoRef = useRef(false);
  const ruedaV = useRef(new AcumuladorRueda());
  const ruedaH = useRef(new AcumuladorRueda());
  const movimientoRef = useRef<{ x: number; y: number } | null>(null);
  const cuadroRef = useRef<number | null>(null);
  const [resolucion, setResolucion] = useState({
    ancho: sesion.info.ancho,
    alto: sesion.info.alto,
  });
  const [rtt, setRtt] = useState<number | null>(null);
  const [metricas, setMetricas] = useState<Metricas | null>(null);
  const [servidor, setServidor] = useState<EstadisticasServidor | null>(null);
  const [monitores, setMonitores] = useState<{ lista: InfoMonitor[]; actual: number } | null>(null);
  const [envios, setEnvios] = useState<EnvioArchivo[]>([]);
  const [soltando, setSoltando] = useState(false);
  // Redibuja la velocidad de los envíos en curso.
  const [, setTicArchivos] = useState(0);
  // Última muestra de cada segundo para las gráficas (RTT llega aparte, por Pong).
  const rttRef = useRef<number | null>(null);
  const [historial, setHistorial] = useState<Historial>({ rtt: [], fps: [], mbps: [] });
  const [cursor, setCursor] = useState<Cursor | null>(null);
  const [hayImagen, setHayImagen] = useState(false);
  const [completa, setCompleta] = useState(false);
  const [barraVisible, setBarraVisible] = useState(false);
  const [avisoCompleta, setAvisoCompleta] = useState(false);
  const [saliendo, setSaliendo] = useState(false);
  const [prefs] = usePreferencias();
  const notificarBase = useNotificar();
  // Un aviso de una pestaña de fondo nombra el equipo, para saber de cuál viene.
  const nombreEquipo = sesion.info.nombre_pantalla;
  const notificar = useCallback(
    (n: Parameters<typeof notificarBase>[0]) =>
      notificarBase(activaRef.current ? n : { ...n, titulo: `${nombreEquipo}: ${n.titulo}` }),
    [notificarBase, nombreEquipo],
  );
  const capacidades = sesion.info.capacidades;
  const archivosDisponible = (capacidades & CAPACIDAD.archivos) !== 0;
  const explorarDisponible = (capacidades & CAPACIDAD.explorar) !== 0;
  const [explorando, setExplorando] = useState(false);
  const calidadDisponible = (capacidades & CAPACIDAD.calidadEnVivo) !== 0;
  const sistema: Sistema | null =
    capacidades & CAPACIDAD.fuenteWindows
      ? "windows"
      : capacidades & (CAPACIDAD.fuenteVnc | CAPACIDAD.fuenteX11)
        ? "linux"
        : null;
  const [calidad, setCalidad] = useState<NivelCalidad>("Automatica");
  const [escala, setEscala] = useState<Escala>("ajustar");
  // Menú o panel de la barra abierto: en pantalla completa la barra no se oculta.
  const [barraOcupada, setBarraOcupada] = useState(false);

  // `alTerminar` cambia en cada render del padre: se guarda en una ref para que `terminar`
  // sea estable y el decodificador no se recree al cambiar de pestaña.
  const alTerminarRef = useRef(alTerminar);
  useEffect(() => {
    alTerminarRef.current = alTerminar;
  });
  const terminar = useCallback((motivo: string, inesperada = false) => {
    if (terminadoRef.current) return;
    terminadoRef.current = true;
    // Una pestaña de fondo que termina no debe tocar el teclado ni la ventana de la activa.
    if (activaRef.current) {
      void capturarTeclasSistema(false).catch(ignorar);
      void getCurrentWindow().setFullscreen(false).catch(ignorar);
    }
    alTerminarRef.current(motivo, inesperada);
  }, []);

  // Archivos soltados sobre la ventana: se envían al equipo remoto.
  useEffect(() => {
    if (!activa) return;
    let quitar: (() => void) | undefined;
    let vigente = true;
    void getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === "enter" || payload.type === "over") setSoltando(true);
        else if (payload.type === "leave") setSoltando(false);
        else if (payload.type === "drop") {
          setSoltando(false);
          if (!archivosDisponible) {
            notificar({ tipo: "advertencia", titulo: "Este equipo no recibe archivos" });
            return;
          }
          if (payload.paths.length === 0) return;
          void enviarArchivos(sesion.info.id, payload.paths).catch((e) =>
            notificar({
              tipo: "error",
              titulo: "No se pudieron enviar los archivos",
              texto: mensajeDeError(e),
            }),
          );
        }
      })
      .then((f) => {
        if (vigente) quitar = f;
        else f();
      }, ignorar);
    return () => {
      vigente = false;
      quitar?.();
    };
  }, [archivosDisponible, notificar, activa, sesion.info.id]);

  const enviandoArchivos = envios.some((e) => e.estado === "enviando");
  useEffect(() => {
    if (!enviandoArchivos) return;
    const t = window.setInterval(() => setTicArchivos((n) => n + 1), 1000);
    return () => window.clearInterval(t);
  }, [enviandoArchivos]);

  // Video, eventos y métricas.
  useEffect(() => {
    const lienzo = lienzoRef.current;
    if (!lienzo) return;
    if (!Decodificador.soportado()) {
      void desconectar(sesion.info.id);
      terminar("Este equipo no puede decodificar H.264 (WebCodecs no disponible).");
      return;
    }
    const dec = new Decodificador(
      lienzo,
      setCursor,
      () => void pedirKeyframe(sesion.info.id).catch(ignorar),
      (m) => terminar(m),
    );
    decRef.current = dec;
    if (!activaRef.current) dec.pausar();
    sesion.canalVideo.onmessage = (datos) => dec.recibir(datos);
    sesion.canalEventos.onmessage = (ev) => {
      if (ev.tipo === "resolucion") setResolucion({ ancho: ev.ancho, alto: ev.alto });
      else if (ev.tipo === "latencia") {
        setRtt(ev.rtt_ms);
        rttRef.current = ev.rtt_ms;
      } else if (ev.tipo === "aviso") notificar({ tipo: "advertencia", titulo: ev.mensaje });
      else if (ev.tipo === "servidor") setServidor(ev);
      else if (ev.tipo === "monitores") {
        setMonitores({ lista: ev.monitores, actual: ev.actual });
        if (ev.aviso) notificar({ tipo: "advertencia", titulo: ev.aviso });
      } else if (ev.tipo === "archivo") {
        setEnvios((lista) => {
          const previo = lista.find((e) => e.id === ev.id);
          const inicio = previo?.inicio ?? (ev.estado === "enviando" ? Date.now() : null);
          const nuevo: EnvioArchivo = { ...ev, inicio };
          return previo ? lista.map((e) => (e.id === ev.id ? nuevo : e)) : [...lista, nuevo];
        });
        if (ev.estado === "listo")
          notificar({
            tipo: "exito",
            titulo: ev.bajada ? `Archivo traído: ${ev.detalle}` : `Archivo enviado: ${ev.detalle}`,
          });
        else if (ev.estado === "error")
          notificar({
            tipo: "error",
            titulo: ev.bajada ? `No se pudo traer ${ev.nombre}` : `No se pudo enviar ${ev.nombre}`,
            texto: ev.detalle,
          });
      } else if (ev.tipo === "desconectado") terminar(ev.motivo, true);
    };
    // Por si el primer keyframe llegó antes de registrar el manejador.
    void pedirKeyframe(sesion.info.id).catch(ignorar);
    const intervalo = window.setInterval(() => {
      // Pestaña oculta: no se mide ni se agrega a las gráficas.
      if (!activaRef.current) return;
      const m = dec.medir();
      setMetricas(m);
      const rttSegundo = rttRef.current;
      rttRef.current = null;
      const agregar = (lista: (number | null)[], v: number | null) =>
        [...lista, v].slice(-MUESTRAS_HISTORIAL);
      setHistorial((h) => ({
        rtt: agregar(h.rtt, rttSegundo),
        fps: agregar(h.fps, m.fps),
        mbps: agregar(h.mbps, m.mbps),
      }));
      if (m.fps > 0) setHayImagen(true);
    }, 1000);
    escenarioRef.current?.focus();
    return () => {
      window.clearInterval(intervalo);
      sesion.canalVideo.onmessage = ignorar;
      sesion.canalEventos.onmessage = ignorar;
      dec.cerrar();
      decRef.current = null;
    };
  }, [sesion, terminar, notificar]);

  // Pestaña oculta: el servidor deja de enviar vídeo y aquí no se decodifica (ahorra red, CPU
  // y GPU en los dos lados); al volver, un keyframe.
  useEffect(() => {
    const { id, capacidades } = sesion.info;
    void pausarVideo(id, !activa, capacidades).catch(ignorar);
    if (activa) decRef.current?.reanudar();
    else decRef.current?.pausar();
  }, [activa, sesion.info]);

  // Coordenadas del puntero en píxeles remotos (el lienzo se escala para caber).
  const coordenadas = useCallback(
    (e: { clientX: number; clientY: number }) => {
      const lienzo = lienzoRef.current;
      if (!lienzo) return null;
      const r = lienzo.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return null;
      const x = Math.round(((e.clientX - r.left) / r.width) * resolucion.ancho);
      const y = Math.round(((e.clientY - r.top) / r.height) * resolucion.alto);
      return {
        x: Math.min(Math.max(x, 0), resolucion.ancho - 1),
        y: Math.min(Math.max(y, 0), resolucion.alto - 1),
      };
    },
    [resolucion],
  );

  /** Envía ya el estado del mouse (botones o rueda); descarta el movimiento pendiente. */
  const enviarAhora = useCallback(
    (e: { clientX: number; clientY: number }, v = 0, h = 0) => {
      const c = coordenadas(e);
      if (!c) return;
      movimientoRef.current = null;
      void enviarMouse(sesion.info.id, c.x, c.y, botonesRef.current, v, h).catch(ignorar);
    },
    [coordenadas],
  );

  /** Movimiento: como mucho un envío por cuadro de pantalla. */
  const mover = useCallback(
    (e: { clientX: number; clientY: number }) => {
      const c = coordenadas(e);
      if (!c) return;
      movimientoRef.current = c;
      if (cuadroRef.current !== null) return;
      cuadroRef.current = requestAnimationFrame(() => {
        cuadroRef.current = null;
        const m = movimientoRef.current;
        movimientoRef.current = null;
        if (m) void enviarMouse(sesion.info.id, m.x, m.y, botonesRef.current, 0, 0).catch(ignorar);
      });
    },
    [coordenadas],
  );

  useEffect(() => {
    // La rueda va a la VM: el documento del visor nunca debe desplazarse
    // (onWheel de React es pasivo y no puede cancelar el desplazamiento).
    const escenario = escenarioRef.current;
    const bloquear = (e: WheelEvent) => e.preventDefault();
    escenario?.addEventListener("wheel", bloquear, { passive: false });
    return () => {
      escenario?.removeEventListener("wheel", bloquear);
      if (cuadroRef.current !== null) cancelAnimationFrame(cuadroRef.current);
    };
  }, []);

  // Teclado: se captura a nivel de ventana para que Tab, F1–F12, etc. no se escapen.
  // Solo la pestaña a la vista lo captura.
  useEffect(() => {
    if (!activa) return;
    const filtro = new FiltroAltGr((sc, presionada) => {
      if (presionada) teclasRef.current.add(sc);
      else if (!teclasRef.current.delete(sc)) return; // nunca se envió la pulsación
      void enviarTecla(sesion.info.id, sc, presionada).catch(ignorar);
    });
    const soltarTodo = () => {
      filtro.reiniciar();
      for (const sc of teclasRef.current)
        void enviarTecla(sesion.info.id, sc, false).catch(ignorar);
      teclasRef.current.clear();
      botonesRef.current = 0;
    };
    const alBajar = (e: KeyboardEvent) => {
      // Ctrl+Alt+Enter: alternar pantalla completa localmente (no se envía Enter).
      if (e.ctrlKey && e.altKey && e.code === "Enter") {
        e.preventDefault();
        setCompleta((v) => !v);
        return;
      }
      const sc = scancodeDe(e.code);
      if (sc === undefined) return;
      e.preventDefault();
      // La VM genera su propia autorrepetición mientras la tecla siga presionada.
      if (e.repeat) return;
      filtro.bajar(sc, e.timeStamp);
    };
    const alSubir = (e: KeyboardEvent) => {
      const sc = scancodeDe(e.code);
      if (sc === undefined) return;
      e.preventDefault();
      filtro.subir(sc);
    };
    // Al perder el foco no llegan los keyup: se sueltan las teclas para que no queden pegadas.
    window.addEventListener("keydown", alBajar);
    window.addEventListener("keyup", alSubir);
    window.addEventListener("blur", soltarTodo);
    return () => {
      window.removeEventListener("keydown", alBajar);
      window.removeEventListener("keyup", alSubir);
      window.removeEventListener("blur", soltarTodo);
      soltarTodo();
    };
  }, [activa, sesion.info.id]);

  // Calidad preferida al empezar la sesión (si el servidor la soporta).
  useEffect(() => {
    if (!calidadDisponible || prefs.calidad === "Automatica") return;
    setCalidad(prefs.calidad);
    void ajustarCalidad(sesion.info.id, prefs.calidad).catch(ignorar);
    // Solo al montar: luego manda el menú de la sesión.
  }, []);

  // Tecla Windows, Alt+Tab, etc.: al equipo remoto en pantalla completa o siempre.
  useEffect(() => {
    if (!activa) return;
    void capturarTeclasSistema(prefs.captura === "siempre" || completa).catch(ignorar);
  }, [prefs.captura, completa, activa]);

  // Pantalla completa: la barra se oculta y aparece al llevar el mouse al borde superior.
  useEffect(() => {
    if (!activa) return;
    void getCurrentWindow().setFullscreen(completa).catch(ignorar);
    alCompleta(completa);
    setBarraVisible(false);
    if (!completa) {
      setAvisoCompleta(false);
      return;
    }
    setAvisoCompleta(true);
    const t = window.setTimeout(() => setAvisoCompleta(false), AVISO_COMPLETA_MS);
    escenarioRef.current?.focus();
    return () => window.clearTimeout(t);
  }, [completa, activa, alCompleta]);

  // Al volver a la pestaña, el teclado y el foco vuelven al escenario.
  useEffect(() => {
    if (activa) escenarioRef.current?.focus();
  }, [activa]);

  async function salir() {
    setSaliendo(true);
    await desconectar(sesion.info.id).catch(ignorar);
    terminar("Sesión cerrada.");
  }

  const ocuparBarra = useCallback((ocupada: boolean) => setBarraOcupada(ocupada), []);

  const estiloCursor = cursor
    ? `url(${cursor.url}) ${cursor.puntoX} ${cursor.puntoY}, default`
    : "default";
  // En ventana, fija arriba; en pantalla completa, flotante y oculta hasta que se pide.
  const clasesBarra = cn(
    "z-5 shrink-0 border-b border-borde bg-superficie",
    completa &&
      "absolute top-2 left-1/2 -translate-x-1/2 translate-y-[calc(-100%-1rem)] rounded-md border border-borde-fuerte shadow-md transition-transform duration-150 ease-out",
    completa && (barraVisible || barraOcupada) && "translate-y-0",
  );

  return (
    <div className="relative flex h-full flex-col overflow-hidden bg-lienzo">
      {completa && (
        <div
          className="absolute inset-x-0 top-0 z-4 h-1"
          aria-hidden
          onMouseEnter={() => setBarraVisible(true)}
        />
      )}
      <header className={clasesBarra} onMouseLeave={() => completa && setBarraVisible(false)}>
        <BarraSesion
          info={sesion.info}
          destino={sesion.destino}
          sistema={sistema}
          resolucion={resolucion}
          archivosDisponible={archivosDisponible}
          explorarDisponible={explorarDisponible}
          alTraerArchivos={() => setExplorando(true)}
          alEnviarArchivos={() => {
            void elegirArchivos(sesion.info.id).catch((e) =>
              notificar({
                tipo: "error",
                titulo: "No se pudieron enviar los archivos",
                texto: mensajeDeError(e),
              }),
            );
          }}
          rtt={rtt}
          metricas={metricas}
          historial={historial}
          servidor={servidor}
          estadisticasServidor={(capacidades & CAPACIDAD.estadisticas) !== 0}
          monitores={(capacidades & CAPACIDAD.monitores) !== 0 ? monitores : null}
          alMonitor={(i) => {
            void elegirMonitor(sesion.info.id, i).catch((e) =>
              notificar({
                tipo: "error",
                titulo: "No se pudo cambiar de monitor",
                texto: mensajeDeError(e),
              }),
            );
          }}
          completa={completa}
          calidad={calidad}
          calidadDisponible={calidadDisponible}
          calidadAdaptativa={(capacidades & CAPACIDAD.calidadAdaptativa) !== 0}
          portapapeles={
            !(capacidades & CAPACIDAD.portapapeles)
              ? "no_disponible"
              : prefs.portapapeles
                ? "activo"
                : "desactivado"
          }
          escala={escala}
          saliendo={saliendo}
          alCalidad={(n) => {
            setCalidad(n);
            const texto = OPCIONES_CALIDAD.find((o) => o.nivel === n)?.texto ?? n;
            ajustarCalidad(sesion.info.id, n).then(
              () => notificar({ tipo: "exito", titulo: `Calidad: ${texto}` }),
              (e) =>
                notificar({
                  tipo: "error",
                  titulo: "No se pudo cambiar la calidad",
                  texto: mensajeDeError(e),
                }),
            );
          }}
          alEscala={setEscala}
          alCombinacion={(c) => {
            enviarCombinacion(sesion.info.id, c.scancodes).then(
              () => notificar({ tipo: "exito", titulo: `Enviado: ${c.etiqueta}` }),
              (e) =>
                notificar({
                  tipo: "error",
                  titulo: `No se pudo enviar ${c.etiqueta}`,
                  texto: mensajeDeError(e),
                }),
            );
            escenarioRef.current?.focus();
          }}
          alCompleta={() => setCompleta((v) => !v)}
          activa={activa}
          alDesconectar={() => void salir()}
          alOcupada={ocuparBarra}
        />
      </header>
      {avisoCompleta && !barraVisible && (
        <div
          className="pointer-events-none absolute top-4 left-1/2 z-4 -translate-x-1/2 rounded-sm border border-borde bg-superficie px-4 py-2 text-sm shadow-md [&_kbd]:rounded-xs [&_kbd]:border [&_kbd]:border-borde [&_kbd]:bg-superficie-2 [&_kbd]:px-1 [&_kbd]:py-px [&_kbd]:font-sans [&_kbd]:text-xs"
          role="status"
        >
          Para salir: <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Enter</kbd> o lleva el mouse al borde
          superior
        </div>
      )}
      <div
        ref={escenarioRef}
        className={cn(
          "relative grid min-h-0 flex-1 focus:outline-none",
          escala === "ajustar"
            ? "place-items-center overflow-hidden"
            : "[place-items:safe_center] overflow-auto",
        )}
        tabIndex={0}
        style={{ cursor: estiloCursor }}
        onContextMenu={(e) => e.preventDefault()}
        onMouseMove={mover}
        onMouseDown={(e) => {
          const bit = bitBoton(e.button);
          // Solo clics sobre la imagen (no en las barras de desplazamiento ni en los bordes).
          if (bit === undefined || e.target !== lienzoRef.current) return;
          e.preventDefault();
          escenarioRef.current?.focus();
          botonesRef.current |= bit;
          enviarAhora(e);
        }}
        onMouseUp={(e) => {
          const bit = bitBoton(e.button);
          if (bit === undefined || (botonesRef.current & bit) === 0) return;
          botonesRef.current &= ~bit;
          enviarAhora(e);
        }}
        onMouseLeave={(e) => {
          if (botonesRef.current !== 0) {
            botonesRef.current = 0;
            enviarAhora(e);
          }
        }}
        onWheel={(e) => {
          const v = -ruedaV.current.pasos(e.deltaY, e.deltaMode);
          const h = ruedaH.current.pasos(e.deltaX, e.deltaMode);
          if (v !== 0 || h !== 0) enviarAhora(e, v, h);
        }}
      >
        <canvas
          ref={lienzoRef}
          className={escala === "ajustar" ? "max-h-full max-w-full" : "max-h-none max-w-none"}
          width={resolucion.ancho}
          height={resolucion.alto}
        />
        {soltando && (
          <div className="pointer-events-none absolute inset-4 z-3 grid place-items-center rounded-md border-2 border-dashed border-primario bg-overlay text-md text-texto">
            {archivosDisponible
              ? `Suelta para enviar a Descargas\\FastVNC de ${sesion.destino}`
              : "Este equipo no recibe archivos"}
          </div>
        )}
        {!hayImagen && (
          <div className="pointer-events-none absolute inset-0 grid place-items-center text-tenue">
            Esperando imagen…
          </div>
        )}
      </div>
      {explorando && (
        <ModalExplorador
          sesion={sesion.info.id}
          destino={sesion.destino}
          alCerrar={() => {
            setExplorando(false);
            escenarioRef.current?.focus();
          }}
          alTraer={(rutas) => {
            setExplorando(false);
            escenarioRef.current?.focus();
            void traerArchivos(sesion.info.id, rutas).catch((e) =>
              notificar({
                tipo: "error",
                titulo: "No se pudieron traer los archivos",
                texto: mensajeDeError(e),
              }),
            );
          }}
        />
      )}
      <PanelArchivos
        envios={envios}
        destino={sesion.destino}
        alAbrirDescargas={() =>
          void abrirDescargas().catch((e) =>
            notificar({
              tipo: "error",
              titulo: "No se pudo abrir la carpeta",
              texto: mensajeDeError(e),
            }),
          )
        }
        alCancelar={(id) => void cancelarArchivo(sesion.info.id, id).catch(ignorar)}
        alLimpiar={() =>
          setEnvios((l) => l.filter((e) => e.estado === "en_cola" || e.estado === "enviando"))
        }
      />
    </div>
  );
}
