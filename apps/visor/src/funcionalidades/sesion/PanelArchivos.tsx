// Archivos enviados al equipo remoto en esta sesión: progreso, velocidad y cancelar.
import type { EstadoArchivo } from "../../compartido/ipc";
import { Boton } from "../../compartido/componentes/Boton";
import { cn } from "../../compartido/cn";
import { ICONO, IconoCerrar, IconoSubida, IconoTraer } from "../../compartido/iconos";

export interface EnvioArchivo {
  id: number;
  nombre: string;
  tamano: number;
  confirmado: number;
  estado: EstadoArchivo;
  detalle: string;
  /** Del equipo remoto a este PC. */
  bajada: boolean;
  /** Momento (ms) en que empezó a enviarse, para la velocidad. */
  inicio: number | null;
}

interface Props {
  envios: EnvioArchivo[];
  destino: string;
  alCancelar: (id: number) => void;
  alLimpiar: () => void;
  alAbrirDescargas: () => void;
}

export function tamanoLegible(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
}

function textoEstado(e: EnvioArchivo, ahora: number): string {
  switch (e.estado) {
    case "en_cola":
      return e.bajada ? "En cola" : `En cola · ${tamanoLegible(e.tamano)}`;
    case "enviando": {
      if (e.tamano === 0) return "Preparando…";
      const segundos = e.inicio ? (ahora - e.inicio) / 1000 : 0;
      const velocidad = segundos > 0.5 ? ` · ${tamanoLegible(e.confirmado / segundos)}/s` : "";
      return `${tamanoLegible(e.confirmado)} de ${tamanoLegible(e.tamano)}${velocidad}`;
    }
    case "listo":
      return e.bajada
        ? `Guardado como «${e.detalle}» en Descargas\\FastVNC de este PC`
        : `Guardado como «${e.detalle}» en Descargas\\FastVNC del equipo remoto`;
    case "cancelado":
      return "Cancelado";
    case "error":
      return e.detalle || "No se pudo enviar";
  }
}

export function PanelArchivos({ envios, destino, alCancelar, alLimpiar, alAbrirDescargas }: Props) {
  if (envios.length === 0) return null;
  const ahora = Date.now();
  const terminados = envios.some((e) => !["en_cola", "enviando"].includes(e.estado));
  const hayTraidos = envios.some((e) => e.bajada && e.estado === "listo");
  return (
    <section
      className="absolute right-4 bottom-4 z-3 flex w-96 max-w-[calc(100%-2rem)] animate-entrar flex-col gap-2 rounded-md border border-borde-fuerte bg-superficie p-3 text-sm shadow-md"
      aria-label="Archivos enviados"
    >
      <header className="flex items-center justify-between gap-2">
        <h2 className="truncate text-2xs font-semibold tracking-wider text-tenue uppercase">
          Archivos · <span className="cifra normal-case">{destino}</span>
        </h2>
        <div className="flex shrink-0 gap-1">
          {hayTraidos && (
            <Boton compacto variante="fantasma" className="h-6 px-1.5" onClick={alAbrirDescargas}>
              Abrir carpeta
            </Boton>
          )}
          {terminados && (
            <Boton compacto variante="fantasma" className="h-6 px-1.5" onClick={alLimpiar}>
              Limpiar terminados
            </Boton>
          )}
        </div>
      </header>
      <ul className="flex max-h-64 flex-col gap-2 overflow-y-auto">
        {envios.map((e) => {
          const porcentaje = e.tamano > 0 ? Math.min(100, (e.confirmado / e.tamano) * 100) : 100;
          const activo = e.estado === "en_cola" || e.estado === "enviando";
          return (
            <li key={e.id} className="flex items-start gap-2">
              {e.bajada ? (
                <IconoTraer {...ICONO} className="mt-0.5 shrink-0 text-tenue" aria-label="Traído" />
              ) : (
                <IconoSubida
                  {...ICONO}
                  className="mt-0.5 shrink-0 text-tenue"
                  aria-label="Enviado"
                />
              )}
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline justify-between gap-2">
                  <span className="truncate" title={e.nombre}>
                    {e.nombre}
                  </span>
                  {e.estado === "enviando" && (
                    <span className="cifra shrink-0 text-2xs text-tenue">
                      {Math.floor(porcentaje)} %
                    </span>
                  )}
                </div>
                {e.estado === "enviando" && (
                  <div
                    className="mt-1 h-1 overflow-hidden rounded-xs bg-superficie-2"
                    role="progressbar"
                    aria-valuenow={Math.floor(porcentaje)}
                    aria-valuemin={0}
                    aria-valuemax={100}
                  >
                    <div className="h-full bg-primario" style={{ width: `${porcentaje}%` }} />
                  </div>
                )}
                <p
                  className={cn(
                    "mt-0.5 text-xs break-words",
                    e.estado === "listo" && "text-exito",
                    e.estado === "error" && "text-peligro",
                    (e.estado === "enviando" ||
                      e.estado === "en_cola" ||
                      e.estado === "cancelado") &&
                      "text-tenue",
                  )}
                >
                  {textoEstado(e, ahora)}
                </p>
              </div>
              {activo && (
                <Boton
                  compacto
                  variante="fantasma"
                  className="size-6 shrink-0 px-0"
                  title="Cancelar"
                  aria-label={`Cancelar ${e.nombre}`}
                  onClick={() => alCancelar(e.id)}
                >
                  <IconoCerrar {...ICONO} size={14} />
                </Boton>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
