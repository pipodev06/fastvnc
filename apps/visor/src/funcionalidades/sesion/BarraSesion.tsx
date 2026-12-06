import { useState } from "react";
import { Boton } from "../../compartido/componentes/Boton";
import { Insignia } from "../../compartido/componentes/Insignia";
import { clasesBoton } from "../../compartido/componentes/Boton";
import { claseEtiqueta } from "../../compartido/componentes/Campo";
import { Menu } from "../../compartido/componentes/Menu";
import { VentanaMovil } from "../../compartido/componentes/VentanaMovil";
import { MiniGrafica } from "../../compartido/componentes/MiniGrafica";
import { Huella } from "../../compartido/componentes/Superficies";
import { cn } from "../../compartido/cn";
import {
  ICONO,
  IconoCalidad,
  IconoCompleta,
  IconoEnviarArchivo,
  IconoMonitor,
  IconoDesconectar,
  IconoSalirCompleta,
  IconoTeclas,
} from "../../compartido/iconos";
import type {
  EstadisticasServidor,
  InfoMonitor,
  InfoSesion,
  NivelCalidad,
  Sistema,
} from "../../compartido/ipc";
import logo from "../../compartido/marca/logo.svg";
import { OPCIONES_CALIDAD, type Escala } from "./calidad";
import type { Metricas } from "./decodificador";
import { combinacionesPara, type Combinacion } from "./teclasEspeciales";

/** Lista de datos del medidor: rótulo tenue a la izquierda, cifra en mono a la derecha. */
const claseDatos =
  "m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm [&_dd]:m-0 [&_dd]:text-right [&_dd]:font-mono [&_dd]:text-xs [&_dd]:leading-5 [&_dd]:tabular-nums [&_dt]:text-tenue";

/** Segundos que muestran las gráficas del panel de estadísticas. */
export const MUESTRAS_HISTORIAL = 60;

/** Una muestra por segundo de cada métrica; null si ese segundo no hubo dato. */
export interface Historial {
  rtt: (number | null)[];
  fps: (number | null)[];
  mbps: (number | null)[];
}

interface Props {
  info: InfoSesion;
  destino: string;
  sistema: Sistema | null;
  resolucion: { ancho: number; alto: number };
  rtt: number | null;
  metricas: Metricas | null;
  historial: Historial;
  /** Última medición del servidor; null mientras no llegue ninguna. */
  servidor: EstadisticasServidor | null;
  /** El servidor envía sus estadísticas (servidores anteriores no). */
  estadisticasServidor: boolean;
  /** Monitores del equipo remoto; null si el servidor no permite cambiarlos. */
  monitores: { lista: InfoMonitor[]; actual: number } | null;
  alMonitor: (indice: number) => void;
  /** El equipo remoto recibe archivos (no con una VM ni en modo compatibilidad). */
  archivosDisponible: boolean;
  /** El equipo remoto deja explorar sus carpetas y traer archivos. */
  explorarDisponible: boolean;
  alEnviarArchivos: () => void;
  alTraerArchivos: () => void;
  completa: boolean;
  calidad: NivelCalidad;
  /** El servidor aplica cambios de calidad (servidores anteriores no). */
  calidadDisponible: boolean;
  /** En "Automática" el servidor adapta fps y calidad a la red. */
  calidadAdaptativa: boolean;
  /** Portapapeles compartido: lo anuncia el servidor y se puede apagar en Ajustes. */
  portapapeles: "activo" | "desactivado" | "no_disponible";
  escala: Escala;
  saliendo: boolean;
  alCalidad: (n: NivelCalidad) => void;
  alEscala: (e: Escala) => void;
  alCombinacion: (c: Combinacion) => void;
  alCompleta: () => void;
  /** Pestaña a la vista: la ventana de estadísticas solo se muestra en ella. */
  activa: boolean;
  alDesconectar: () => void;
  /** Un menú o panel abierto: la barra flotante no debe ocultarse. */
  alOcupada: (ocupada: boolean) => void;
}

function estadoLatencia(rtt: number | null): "exito" | "advertencia" | "peligro" | "neutro" {
  if (rtt === null) return "neutro";
  if (rtt < 20) return "exito";
  if (rtt < 60) return "advertencia";
  return "peligro";
}

const n = (v: number | undefined, dec = 0) => (v === undefined ? "—" : v.toFixed(dec));

function textoCalidadServidor(s: EstadisticasServidor): string {
  const modo = s.escalon === null ? "manual" : `automática, escalón ${s.escalon}`;
  return `${s.fps_maximo} fps máx. · qp ${s.qp} · ${s.bitrate_kbps} kbps (${modo})`;
}

/** Texto plano del panel, para copiar y pegar en un reporte. */
function textoEstadisticas(p: Props): string {
  const m = p.metricas ?? undefined;
  const s = p.servidor;
  const lineas = [
    `FastVNC · ${p.info.nombre_servidor} · ${p.destino}`,
    `Resolución: ${p.resolucion.ancho}×${p.resolucion.alto}`,
    `RTT${p.info.cifrado ? "" : " (hasta el puente local)"}: ${p.rtt === null ? "—" : `${p.rtt.toFixed(1)} ms`}`,
    `Visor: ${n(m?.fps, 1)} fps, ${n(m?.mbps, 2)} Mbps, decodificación ${n(m?.decodificacionMs, 1)} ms${
      m?.hardware === true ? " (GPU)" : m?.hardware === false ? " (CPU)" : ""
    }, ${m?.descartados ?? "—"} descartados`,
  ];
  if (!p.estadisticasServidor) lineas.push("Servidor: No disponible (versión anterior)");
  else if (s)
    lineas.push(
      `Servidor: ${s.fps.toFixed(1)} fps, ${(s.kbps / 1000).toFixed(2)} Mbps, conversión ${s.conversion_ms.toFixed(1)} ms, codificación ${s.codificacion_ms.toFixed(1)} ms, ${s.codificador}`,
      `Calidad: ${textoCalidadServidor(s)}`,
    );
  lineas.push(`Cifrado: ${p.info.cifrado ? `TLS ${p.info.huella}` : "no (modo compatibilidad)"}`);
  return lineas.join("\n");
}

export function BarraSesion(p: Props) {
  const [estadisticas, setEstadisticas] = useState(false);
  const [copiado, setCopiado] = useState<"si" | "error" | null>(null);
  const copiar = () =>
    navigator.clipboard.writeText(textoEstadisticas(p)).then(
      () => setCopiado("si"),
      () => setCopiado("error"),
    );

  const m = p.metricas ?? undefined;
  const rttTexto = p.rtt === null ? "—" : p.rtt < 1 ? "<1" : p.rtt.toFixed(0);

  return (
    <div className="flex h-11 items-center gap-3 px-3">
      <img src={logo} alt="" className="size-5 shrink-0" />
      <span
        className="flex min-w-0 items-baseline gap-2"
        title={`${p.info.nombre_pantalla} · ${p.destino}`}
      >
        <span className="max-w-[32ch] truncate font-medium">{p.info.nombre_pantalla}</span>
        <span className="cifra hidden truncate text-xs text-tenue lg:inline">{p.destino}</span>
      </span>

      <div className="relative">
        <button
          type="button"
          className={clasesBoton({ compacto: true, activo: estadisticas })}
          aria-expanded={estadisticas}
          title="Estadísticas de la conexión"
          onClick={() => {
            setEstadisticas((v) => !v);
          }}
        >
          <Insignia
            estado={estadoLatencia(p.rtt)}
            punto
            className="h-auto border-0 bg-transparent p-0"
          >
            {rttTexto} ms
          </Insignia>
          <span className="cifra text-2xs text-tenue">{n(m?.fps)} fps</span>
        </button>
        {estadisticas && p.activa && (
          <VentanaMovil
            titulo={`Estadísticas · ${p.info.nombre_pantalla}`}
            alCerrar={() => setEstadisticas(false)}
          >
            <div className="grid grid-cols-3 gap-3">
              <MiniGrafica
                titulo={p.info.cifrado ? "RTT" : "RTT (puente local)"}
                valores={p.historial.rtt}
                unidad="ms"
                decimales={1}
                capacidad={MUESTRAS_HISTORIAL}
              />
              <MiniGrafica
                titulo="Fps"
                valores={p.historial.fps}
                unidad="fps"
                capacidad={MUESTRAS_HISTORIAL}
              />
              <MiniGrafica
                titulo="Video"
                valores={p.historial.mbps}
                unidad="Mbps"
                decimales={2}
                capacidad={MUESTRAS_HISTORIAL}
              />
            </div>
            <p className="m-0 text-2xs text-tenue">Últimos {MUESTRAS_HISTORIAL} s.</p>
            <dl className={claseDatos}>
              <dt
                title={
                  p.info.cifrado
                    ? undefined
                    : "En modo compatibilidad mide hasta el puente local de este PC, no hasta el VNC."
                }
              >
                {p.info.cifrado ? "Ida y vuelta (RTT)" : "RTT (puente local)"}
              </dt>
              <dd>{p.rtt === null ? "—" : `${p.rtt.toFixed(1)} ms`}</dd>
              <dt>Frames por segundo</dt>
              <dd>{n(m?.fps, 1)}</dd>
              <dt>Video recibido</dt>
              <dd>{n(m?.mbps, 2)} Mbps</dd>
              <dt>Decodificación</dt>
              <dd>
                {n(m?.decodificacionMs, 1)} ms
                {m?.hardware === true && " · GPU"}
                {m?.hardware === false && " · CPU"}
              </dd>
              <dt>Frames descartados</dt>
              <dd>{m?.descartados ?? "—"}</dd>
              <dt>Portapapeles</dt>
              <dd>
                {
                  {
                    activo: "Compartido",
                    desactivado: "Desactivado en Ajustes",
                    no_disponible: "No disponible",
                  }[p.portapapeles]
                }
              </dd>
              <dt>Resolución</dt>
              <dd>
                {p.resolucion.ancho}×{p.resolucion.alto}
              </dd>
              <dt>Servidor</dt>
              <dd>
                {p.info.nombre_servidor} · {p.destino}
              </dd>
            </dl>
            <div className={claseEtiqueta}>Medido en el servidor</div>
            {!p.estadisticasServidor ? (
              <p className="m-0 text-sm text-tenue">
                No disponible: el servidor es de una versión anterior.
              </p>
            ) : p.servidor === null ? (
              <p className="m-0 text-sm text-tenue">Esperando la primera medición…</p>
            ) : (
              <dl className={claseDatos}>
                <dt>Frames enviados</dt>
                <dd>{p.servidor.fps.toFixed(1)} fps</dd>
                <dt>Video enviado</dt>
                <dd>{(p.servidor.kbps / 1000).toFixed(2)} Mbps</dd>
                <dt>Conversión</dt>
                <dd>{p.servidor.conversion_ms.toFixed(1)} ms</dd>
                <dt>Codificación</dt>
                <dd>
                  {p.servidor.codificacion_ms.toFixed(1)} ms · {p.servidor.codificador}
                </dd>
                <dt>Calidad</dt>
                <dd>{textoCalidadServidor(p.servidor)}</dd>
              </dl>
            )}
            <div className="flex items-center gap-2">
              <Boton compacto onClick={() => void copiar()}>
                Copiar estadísticas
              </Boton>
              {copiado === "si" && <span className="text-xs text-exito">Copiadas</span>}
              {copiado === "error" && (
                <span className="text-xs text-peligro">No se pudo copiar</span>
              )}
            </div>
            {p.info.cifrado ? (
              <>
                <div className={claseEtiqueta}>Huella TLS</div>
                <Huella>{p.info.huella}</Huella>
              </>
            ) : (
              <p className="text-sm text-advertencia">
                Conexión no cifrada: modo compatibilidad con un servidor VNC.
              </p>
            )}
          </VentanaMovil>
        )}
      </div>

      <div className={cn("flex gap-2", p.completa ? "ml-4" : "ml-auto")}>
        <Menu
          compacto
          titulo="Enviar combinaciones de teclas"
          disparador={
            <>
              <IconoTeclas {...ICONO} />
              Teclas
            </>
          }
          alCambiar={p.alOcupada}
          grupos={combinacionesPara(p.sistema).map((grupo, i) => ({
            titulo: i === 0 ? "Atajos" : "Consolas de Linux",
            opciones: grupo.map((c) => ({
              clave: c.clave,
              etiqueta: c.etiqueta,
              detalle: c.detalle,
              alElegir: () => p.alCombinacion(c),
            })),
          }))}
        />
        <Menu
          compacto
          titulo="Monitor del equipo remoto"
          disparador={
            <>
              <IconoMonitor {...ICONO} />
              {p.monitores && p.monitores.lista.length > 1
                ? `Monitor ${p.monitores.actual + 1}`
                : "Monitor"}
            </>
          }
          alCambiar={p.alOcupada}
          grupos={[
            {
              titulo: "Monitor",
              opciones:
                p.monitores && p.monitores.lista.length > 0
                  ? p.monitores.lista.map((m, i) => ({
                      clave: String(i),
                      etiqueta: `Monitor ${i + 1}${m.principal ? " (principal)" : ""}`,
                      detalle: `${m.nombre} · ${m.ancho}×${m.alto}`,
                      marcada: p.monitores?.actual === i,
                      alElegir: () => p.alMonitor(i),
                    }))
                  : [
                      {
                        clave: "no-disponible",
                        etiqueta: "No disponible",
                        detalle: "este servidor muestra una sola pantalla",
                        deshabilitada: true,
                        alElegir: () => undefined,
                      },
                    ],
            },
          ]}
        />
        <Menu
          compacto
          titulo="Calidad y escala"
          disparador={
            <>
              <IconoCalidad {...ICONO} />
              Calidad
            </>
          }
          alCambiar={p.alOcupada}
          grupos={[
            {
              titulo: p.calidadDisponible ? "Calidad" : "Calidad · No disponible en este servidor",
              opciones: OPCIONES_CALIDAD.map((o) => ({
                clave: o.nivel,
                etiqueta: o.texto,
                detalle:
                  o.nivel === "Automatica" && p.calidadAdaptativa
                    ? "se adapta a la red"
                    : o.detalle,
                marcada: p.calidad === o.nivel,
                deshabilitada: !p.calidadDisponible,
                alElegir: () => p.alCalidad(o.nivel),
              })),
            },
            {
              titulo: "Escala",
              opciones: [
                {
                  clave: "ajustar",
                  etiqueta: "Ajustar a la ventana",
                  marcada: p.escala === "ajustar",
                  alElegir: () => p.alEscala("ajustar"),
                },
                {
                  clave: "real",
                  etiqueta: "Tamaño real (100 %)",
                  marcada: p.escala === "real",
                  alElegir: () => p.alEscala("real"),
                },
              ],
            },
          ]}
        />
        <Menu
          compacto
          titulo="Archivos"
          disparador={
            <>
              <IconoEnviarArchivo {...ICONO} />
              Archivos
            </>
          }
          alCambiar={p.alOcupada}
          grupos={[
            {
              opciones: [
                {
                  clave: "enviar",
                  etiqueta: "Enviar archivos…",
                  detalle: p.archivosDisponible
                    ? "a Descargas\\FastVNC del equipo remoto; también puedes soltarlos sobre la ventana"
                    : "No disponible en este equipo",
                  deshabilitada: !p.archivosDisponible,
                  alElegir: p.alEnviarArchivos,
                },
                {
                  clave: "traer",
                  etiqueta: "Traer del equipo remoto…",
                  detalle: p.explorarDisponible
                    ? "a Descargas\\FastVNC de este PC"
                    : "No disponible en este equipo",
                  deshabilitada: !p.explorarDisponible,
                  alElegir: p.alTraerArchivos,
                },
              ],
            },
          ]}
        />
        <Boton compacto onClick={p.alCompleta} title="Ctrl+Alt+Enter">
          {p.completa ? <IconoSalirCompleta {...ICONO} /> : <IconoCompleta {...ICONO} />}
          {p.completa ? "Salir de pantalla completa" : "Pantalla completa"}
        </Boton>
        <Boton compacto variante="peligro" cargando={p.saliendo} onClick={p.alDesconectar}>
          {!p.saliendo && <IconoDesconectar {...ICONO} />}
          Desconectar
        </Boton>
      </div>
    </div>
  );
}
