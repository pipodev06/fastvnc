// Fila de un equipo guardado en la lista del inicio (estilo tabla compacta).
import { Boton } from "../../compartido/componentes/Boton";
import { Pastilla } from "../../compartido/componentes/Pastilla";
import { cn } from "../../compartido/cn";
import {
  ICONO,
  IconoConectar,
  IconoEncender,
  IconoEquipo,
  IconoLinux,
  IconoOlvidar,
  IconoRenombrar,
  IconoWindows,
} from "../../compartido/iconos";
import type { EquipoGuardado } from "../../compartido/ipc";
import { textoDestino } from "../../compartido/destino";

/** undefined: comprobando; null: sin respuesta; número: ms en aceptar la conexión TCP. */
export type Disponibilidad = number | null | undefined;

/**
 * Columnas compartidas por la cabecera y las filas: estado e ícono, nombre, destino, tipo,
 * latencia, etiquetas, último uso y acciones. «Último uso» se oculta en ventanas angostas.
 */
export const COLUMNAS =
  "grid grid-cols-[1.75rem_minmax(9rem,1.5fr)_minmax(10rem,1.1fr)_minmax(7rem,0.8fr)_5.5rem_minmax(0,1.1fr)_15rem] items-center gap-x-4 lg:grid-cols-[1.75rem_minmax(9rem,1.5fr)_minmax(10rem,1.1fr)_minmax(7rem,0.8fr)_5.5rem_minmax(0,1.1fr)_7rem_15rem]";

/** Contenedor de una lista de filas (equipos guardados o encontrados en la red). */
export const claseLista = "overflow-hidden rounded-md border border-borde bg-superficie";

/** Fila de la lista: separador fino y resalte al pasar el mouse. */
export const claseFila =
  "min-h-13 border-b border-borde px-4 py-2 transition-colors last:border-b-0 hover:bg-superficie-2/60";

interface Props {
  equipo: EquipoGuardado;
  disponibilidad: Disponibilidad;
  /** El servidor se está anunciando en la LAN. */
  enRed: boolean;
  ocupado: boolean;
  /** Ya hay una sesión abierta con este equipo. */
  abierta: boolean;
  conectando: boolean;
  /** Se envió el paquete de encendido y se espera a que responda. */
  encendiendo: boolean;
  alConectar: () => void;
  alEncender: () => void;
  alRenombrar: () => void;
  alEliminar: () => void;
}

const formato = new Intl.RelativeTimeFormat("es", { numeric: "auto" });

export function haceCuanto(segundos: number, ahora = Date.now() / 1000): string {
  const d = Math.max(0, ahora - segundos);
  if (d < 60) return "ahora";
  if (d < 3600) return formato.format(-Math.floor(d / 60), "minute");
  if (d < 86400) return formato.format(-Math.floor(d / 3600), "hour");
  return formato.format(-Math.floor(d / 86400), "day");
}

export function nombreDe(e: EquipoGuardado): string {
  return e.alias || e.nombre || e.host;
}

const ICONOS_SISTEMA = { linux: IconoLinux, windows: IconoWindows } as const;
const SISTEMAS = { linux: "Linux", windows: "Windows" } as const;

/** Latencia del sondeo, o «sin respuesta» / «…» (el estado no depende solo del color). */
function Latencia({ disponibilidad }: { disponibilidad: Disponibilidad }) {
  if (disponibilidad === undefined)
    return (
      <span
        className="cifra text-center text-xs text-tenue"
        title="Comprobando si el puerto responde"
      >
        …
      </span>
    );
  if (disponibilidad === null)
    return (
      <span className="text-center text-xs text-peligro" title="El puerto no aceptó la conexión">
        Sin respuesta
      </span>
    );
  return (
    <span
      className="cifra text-center text-xs text-texto"
      title="Tiempo en aceptar la conexión TCP"
    >
      {disponibilidad < 1 ? "<1" : disponibilidad.toFixed(0)} ms
    </span>
  );
}

export function FilaEquipo({
  equipo,
  disponibilidad,
  enRed,
  ocupado,
  conectando,
  abierta,
  encendiendo,
  alConectar,
  alEncender,
  alRenombrar,
  alEliminar,
}: Props) {
  const Icono = equipo.sistema ? ICONOS_SISTEMA[equipo.sistema] : IconoEquipo;
  const nombre = nombreDe(equipo);
  const estado =
    disponibilidad === undefined
      ? "text-tenue"
      : disponibilidad === null
        ? "text-peligro"
        : "text-exito";
  return (
    <li className={cn(COLUMNAS, claseFila)}>
      <span className={cn("relative inline-grid size-7 place-items-center", estado)}>
        <Icono {...ICONO} size={18} className="text-tenue" />
        <span
          className="absolute -right-0.5 -bottom-0.5 size-2 rounded-full bg-current ring-2 ring-superficie"
          aria-hidden
        />
      </span>
      <div className="flex min-w-0 flex-col text-center">
        <span className="truncate font-medium" title={nombre}>
          {nombre}
        </span>
      </div>
      <span className="cifra truncate text-center text-sm text-tenue">
        {textoDestino(equipo.host, equipo.puerto)}
      </span>
      <span className="truncate text-center text-sm text-tenue">
        {equipo.sistema ? SISTEMAS[equipo.sistema] : "Equipo"}
        {equipo.vnc && " · VNC"}
      </span>
      <Latencia disponibilidad={disponibilidad} />
      <div className="flex min-w-0 flex-wrap justify-center gap-1.5">
        {enRed && (
          <Pastilla
            className="bg-primario-suave text-primario"
            title="Este servidor se anuncia en la red local"
          >
            En la red
          </Pastilla>
        )}
        {equipo.vnc && (
          <Pastilla
            className="bg-advertencia/12 text-advertencia"
            title="Servidor VNC sin FastVNC: la conexión no va cifrada"
          >
            Sin cifrar
          </Pastilla>
        )}
      </div>
      <span className="hidden text-center text-xs text-tenue lg:block">
        {haceCuanto(equipo.ultimo_uso)}
      </span>
      <div className="flex items-center justify-end gap-1">
        {equipo.mac && (disponibilidad === null || encendiendo) && (
          <Boton
            compacto
            disabled={ocupado || encendiendo}
            cargando={encendiendo}
            onClick={alEncender}
            title={`Wake-on-LAN a ${equipo.mac}`}
          >
            {!encendiendo && <IconoEncender {...ICONO} size={14} />}
            {encendiendo ? "Encendiendo…" : "Encender"}
          </Boton>
        )}
        <Boton
          compacto
          variante="fantasma"
          className="w-7 px-0"
          disabled={ocupado}
          onClick={alRenombrar}
          title={`Editar nombre y MAC de ${nombre}`}
          aria-label={`Editar ${nombre}`}
        >
          <IconoRenombrar {...ICONO} size={15} />
        </Boton>
        <Boton
          compacto
          variante="fantasma"
          className="w-7 px-0 enabled:hover:text-peligro"
          disabled={ocupado}
          onClick={alEliminar}
          title={`Eliminar ${nombre}`}
          aria-label={`Eliminar ${nombre}`}
        >
          <IconoOlvidar {...ICONO} size={15} />
        </Boton>
        <Boton
          compacto
          variante="primario"
          className="ml-1 min-w-24"
          disabled={ocupado || abierta}
          title={abierta ? "Ya hay una sesión abierta con este equipo" : undefined}
          cargando={conectando}
          onClick={alConectar}
        >
          Conectar
          {!conectando && <IconoConectar {...ICONO} size={14} />}
        </Boton>
      </div>
    </li>
  );
}
