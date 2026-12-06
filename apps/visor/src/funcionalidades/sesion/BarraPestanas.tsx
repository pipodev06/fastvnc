import { cn } from "../../compartido/cn";
import { Giro } from "../../compartido/componentes/Giro";
import { ICONO, IconoCerrar, IconoEquipo } from "../../compartido/iconos";

export interface Pestana {
  id: number;
  nombre: string;
  destino: string;
  /** Se está reabriendo tras una caída de red. */
  reconectando: boolean;
}

interface Props {
  pestanas: Pestana[];
  /** "inicio" o el identificador de la sesión a la vista. */
  vista: "inicio" | number;
  alElegir: (vista: "inicio" | number) => void;
  alCerrar: (id: number) => void;
}

const claseBase =
  "group flex h-full min-w-0 items-center gap-2 border-b-2 px-3 text-sm transition-colors";

/** Pestañas de la ventana: el inicio y una por cada sesión abierta. */
export function BarraPestanas({ pestanas, vista, alElegir, alCerrar }: Props) {
  return (
    <div
      className="flex h-9 shrink-0 items-stretch gap-0.5 overflow-x-auto border-b border-borde bg-superficie px-2"
      role="tablist"
      aria-label="Sesiones abiertas"
    >
      <button
        type="button"
        role="tab"
        aria-selected={vista === "inicio"}
        className={cn(
          claseBase,
          "shrink-0",
          vista === "inicio"
            ? "border-primario text-texto"
            : "border-transparent text-tenue hover:text-texto",
        )}
        onClick={() => alElegir("inicio")}
      >
        <IconoEquipo {...ICONO} size={15} />
        Inicio
      </button>
      {pestanas.map((p) => {
        const elegida = vista === p.id;
        return (
          <div
            key={p.id}
            className={cn(
              claseBase,
              "max-w-56 min-w-32 shrink",
              elegida
                ? "border-primario text-texto"
                : "border-transparent text-tenue hover:text-texto",
            )}
          >
            <button
              type="button"
              role="tab"
              aria-selected={elegida}
              className="flex min-w-0 flex-1 items-center gap-2 text-left"
              onClick={() => alElegir(p.id)}
              title={`${p.nombre} · ${p.destino}`}
            >
              {p.reconectando ? (
                <Giro className="size-3 shrink-0" />
              ) : (
                <span className="size-2 shrink-0 rounded-full bg-exito" aria-hidden />
              )}
              <span className="truncate">{p.nombre}</span>
            </button>
            <button
              type="button"
              className="grid size-5 shrink-0 place-items-center rounded-xs text-tenue hover:bg-superficie-2 hover:text-texto"
              onClick={() => alCerrar(p.id)}
              title={`Cerrar ${p.nombre}`}
              aria-label={`Cerrar ${p.nombre}`}
            >
              <IconoCerrar {...ICONO} size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
