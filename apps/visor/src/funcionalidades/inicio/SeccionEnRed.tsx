import type { ReactNode } from "react";
import { Boton } from "../../compartido/componentes/Boton";
import { Giro } from "../../compartido/componentes/Giro";
import { Pastilla } from "../../compartido/componentes/Pastilla";
import { TituloSeccion } from "../../compartido/componentes/Superficies";
import { cn } from "../../compartido/cn";
import { ICONO, IconoConectar, IconoRed } from "../../compartido/iconos";
import type { EquipoEnRed, VncEnRed } from "../../compartido/ipc";
import { textoDestino } from "../../compartido/destino";
import { claseFila, claseLista } from "./FilaEquipo";

/** Columnas de la lista «En la red»: ícono, nombre, destino, tipo, contraseña, seguridad y acción. */
const COLUMNAS_EN_RED =
  "grid grid-cols-[1.75rem_minmax(8rem,1.4fr)_minmax(9rem,1.1fr)_minmax(8rem,1.1fr)_minmax(6rem,0.8fr)_minmax(0,1.1fr)_15rem] items-center gap-x-4";

const FUENTES: Record<string, string> = {
  windows: "Escritorio Windows",
  x11: "Escritorio Linux",
  vnc: "Máquina virtual / VNC",
};

interface Props {
  /** null: buscando por primera vez. */
  equipos: EquipoEnRed[] | null;
  error: string | null;
  ocupado: boolean;
  /** Ya hay una sesión abierta con ese destino. */
  abierto: (host: string, puerto: number) => boolean;
  alConectar: (e: EquipoEnRed) => void;
  /** null: aún no se barrió la red. */
  vnc: VncEnRed[] | null;
  buscandoVnc: boolean;
  errorVnc: string | null;
  alBuscarVnc: () => void;
  alConectarVnc: (v: VncEnRed) => void;
}

/**
 * Servidores FastVNC anunciados en la LAN (mDNS, continuo) y servidores VNC sin FastVNC
 * (barrido de puertos, a pedido) que aún no están en la lista de equipos.
 */
export function SeccionEnRed(p: Props) {
  const hayFastvnc = (p.equipos?.length ?? 0) > 0;
  const hayVnc = (p.vnc?.length ?? 0) > 0;
  return (
    <section className="flex flex-col gap-2.5" aria-label="Equipos en la red">
      <TituloSeccion
        titulo={
          <>
            <IconoRed {...ICONO} size={13} />
            En la red
            {p.equipos === null && !p.error && <Giro className="size-3" />}
          </>
        }
        detalle={
          hayFastvnc || hayVnc
            ? `${(p.equipos?.length ?? 0) + (p.vnc?.length ?? 0)} sin guardar`
            : undefined
        }
      >
        <Boton compacto disabled={p.buscandoVnc} onClick={p.alBuscarVnc} title="Buscar VNC">
          {p.buscandoVnc && <Giro className="size-3" />}
          {p.buscandoVnc ? "Buscando VNC…" : "Buscar VNC"}
        </Boton>
      </TituloSeccion>

      {p.error && <p className="text-sm text-tenue">Búsqueda no disponible: {p.error}</p>}
      {p.errorVnc && (
        <p className="text-sm text-tenue">Barrido de VNC no disponible: {p.errorVnc}</p>
      )}

      {(hayFastvnc || hayVnc) && (
        <div className={cn(claseLista, "border-dashed")}>
          <div
            className={cn(
              COLUMNAS_EN_RED,
              "border-b border-borde bg-fondo/50 px-4 py-1.5 text-2xs font-medium tracking-wider text-tenue uppercase",
            )}
            aria-hidden
          >
            <span />
            <span className="text-center">Nombre</span>
            <span className="text-center">Destino</span>
            <span className="text-center">Tipo</span>
            <span className="text-center">Contraseña</span>
            <span className="text-center">Seguridad</span>
            <span className="text-center">Acciones</span>
          </div>
          <ul>
            {p.equipos?.map((e) => (
              <Fila
                key={`f-${e.host}:${e.puerto}`}
                titulo={e.nombre}
                tipo={FUENTES[e.fuente] ?? "Tipo desconocido"}
                contrasena="Requerida"
                destino={textoDestino(e.host, e.puerto)}
                etiquetas={
                  <Pastilla className="bg-primario-suave text-primario">FastVNC · cifrado</Pastilla>
                }
                accion={
                  <BotonConectar
                    disabled={p.ocupado || p.abierto(e.host, e.puerto)}
                    title={
                      p.abierto(e.host, e.puerto)
                        ? "Ya hay una sesión abierta con este equipo"
                        : undefined
                    }
                    onClick={() => p.alConectar(e)}
                  />
                }
              />
            ))}
            {p.vnc?.map((v) => (
              <Fila
                key={`v-${v.host}:${v.puerto}`}
                titulo={v.host}
                tipo="Servidor VNC"
                contrasena={ACCESO[v.seguridad]}
                destino={textoDestino(v.host, v.puerto)}
                etiquetas={<PastillaVnc v={v} />}
                accion={
                  <BotonConectar
                    disabled={
                      p.ocupado || v.seguridad === "no_soportada" || p.abierto(v.host, v.puerto)
                    }
                    title={
                      p.abierto(v.host, v.puerto)
                        ? "Ya hay una sesión abierta con este equipo"
                        : v.seguridad === "no_soportada"
                          ? explicarNoSoportado(v)
                          : "Modo compatibilidad: sin cifrar"
                    }
                    onClick={() => p.alConectarVnc(v)}
                  />
                }
              />
            ))}
          </ul>
        </div>
      )}

      {p.equipos !== null && !hayFastvnc && !hayVnc && !p.error && (
        <p className="flex items-center gap-2 text-sm text-tenue" role="status">
          <Giro className="size-3.5" />
          Buscando equipos…
        </p>
      )}
      {p.vnc !== null && !hayVnc && !p.buscandoVnc && (
        <p className="text-sm text-tenue">
          No se encontraron servidores VNC nuevos en las redes y puertos buscados.
        </p>
      )}
    </section>
  );
}

/** Misma rejilla que los equipos guardados, con la latencia y el último uso vacíos. */
function Fila({
  titulo,
  tipo,
  contrasena,
  destino,
  etiquetas,
  accion,
}: {
  titulo: ReactNode;
  tipo: string;
  contrasena: string;
  destino: string;
  etiquetas: ReactNode;
  accion: ReactNode;
}) {
  return (
    <li className={cn(COLUMNAS_EN_RED, claseFila)}>
      <span className="inline-grid size-7 place-items-center text-tenue">
        <IconoRed {...ICONO} size={16} />
      </span>
      <span className="truncate text-center font-medium">{titulo}</span>
      <span className="cifra truncate text-center text-sm text-tenue">{destino}</span>
      <span className="truncate text-center text-sm text-tenue">{tipo}</span>
      <span className="truncate text-center text-sm text-tenue">{contrasena}</span>
      <div className="flex min-w-0 justify-center gap-1.5 overflow-hidden">{etiquetas}</div>
      <div className="flex justify-end">{accion}</div>
    </li>
  );
}

function BotonConectar(props: { disabled: boolean; title?: string; onClick: () => void }) {
  return (
    <Boton compacto variante="primario" className="min-w-24" {...props}>
      Conectar
      <IconoConectar {...ICONO} size={14} />
    </Boton>
  );
}

/** Texto de la columna Contraseña. */
const ACCESO: Record<VncEnRed["seguridad"], string> = {
  sin_contrasena: "No tiene",
  con_contrasena: "Requerida",
  no_soportada: "—",
};

/** Nombres de los métodos de seguridad RFB más comunes. */
const METODOS: Record<number, string> = {
  2: "contraseña VNC",
  5: "RealVNC RA2",
  6: "RealVNC RA2ne",
  13: "RealVNC",
  16: "Tight",
  18: "TLS",
  19: "VeNCrypt (TLS/x509)",
  30: "Apple ARD",
};

/** Por qué no se puede entrar: el motivo del servidor o los métodos que pide. */
function explicarNoSoportado(v: VncEnRed): string {
  if (v.motivo) return `El servidor rechaza la conexión: ${v.motivo}`;
  if (v.metodos.length === 0) return "El servidor rechaza la conexión sin dar motivo";
  const nombres = v.metodos.map((m) => METODOS[m] ?? `método ${m}`);
  return `Pide ${nombres.join(", ")}; el modo compatibilidad solo admite sin contraseña o contraseña VNC`;
}

function PastillaVnc({ v }: { v: VncEnRed }) {
  if (v.seguridad === "no_soportada")
    return (
      <Pastilla className="bg-peligro/12 text-peligro" title={explicarNoSoportado(v)}>
        No compatible
      </Pastilla>
    );
  return (
    <Pastilla
      className="bg-advertencia/12 text-advertencia"
      title="Servidor VNC sin FastVNC: la conexión no va cifrada"
    >
      Sin cifrar
    </Pastilla>
  );
}
