import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { cn } from "../cn";
import { ICONO, IconoDesplegar, IconoMarca } from "../iconos";
import { clasesBoton } from "./Boton";
import { useCerrarFuera } from "../useCerrarFuera";

export interface OpcionMenu {
  clave: string;
  etiqueta: ReactNode;
  /** Ícono a la izquierda; en opciones marcables ocupa el lugar de la marca. */
  icono?: ReactNode;
  /** Texto secundario a la derecha (atajo, descripción corta). */
  detalle?: string;
  marcada?: boolean;
  deshabilitada?: boolean;
  peligro?: boolean;
  alElegir: () => void;
}

export interface GrupoMenu {
  titulo?: string;
  opciones: OpcionMenu[];
}

interface Props {
  /** Contenido del botón que abre el menú. */
  disparador: ReactNode;
  /** Sin flecha (por ejemplo, un botón de solo ícono). */
  sinFlecha?: boolean;
  titulo?: string;
  grupos: GrupoMenu[];
  alineacion?: "inicio" | "fin";
  compacto?: boolean;
  /** Avisa al abrir o cerrar (por ejemplo, para mantener visible una barra flotante). */
  alCambiar?: (abierto: boolean) => void;
}

/** Menú desplegable accesible: se cierra con Esc, con clic fuera o al elegir. */
export function Menu({
  disparador,
  titulo,
  grupos,
  alineacion = "fin",
  compacto,
  sinFlecha,
  alCambiar,
}: Props) {
  const [abierto, setAbierto] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const id = useId();

  const cerrar = useCallback(() => setAbierto(false), []);
  useCerrarFuera(ref, abierto, cerrar);

  useEffect(() => {
    alCambiar?.(abierto);
    if (abierto)
      ref.current?.querySelector<HTMLElement>("[role^='menuitem']:not(:disabled)")?.focus();
  }, [abierto, alCambiar]);

  return (
    <div className="relative inline-flex" ref={ref}>
      <button
        type="button"
        className={clasesBoton({ compacto, activo: abierto })}
        aria-haspopup="menu"
        aria-expanded={abierto}
        aria-controls={id}
        title={titulo}
        onClick={() => setAbierto((v) => !v)}
      >
        {disparador}
        {!sinFlecha && <IconoDesplegar {...ICONO} size={14} className="text-tenue" />}
      </button>
      {abierto && (
        <div
          id={id}
          role="menu"
          className={cn(
            "absolute top-[calc(100%+4px)] z-20 max-h-[70vh] min-w-60 animate-entrar overflow-y-auto rounded-md border border-borde-fuerte bg-superficie p-1 shadow-md",
            alineacion === "fin" ? "right-0" : "left-0",
          )}
        >
          {grupos.map((g, i) => (
            <div
              key={g.titulo ?? i}
              className="not-first:mt-1 not-first:border-t not-first:border-borde not-first:pt-1"
              role="group"
              aria-label={g.titulo}
            >
              {g.titulo && (
                <div className="px-2 py-1 text-2xs font-semibold tracking-[0.04em] text-tenue uppercase">
                  {g.titulo}
                </div>
              )}
              {g.opciones.map((o) => (
                <button
                  key={o.clave}
                  type="button"
                  role={o.marcada === undefined ? "menuitem" : "menuitemradio"}
                  aria-checked={o.marcada}
                  className={cn(
                    "flex h-7.5 w-full cursor-pointer items-center gap-2 rounded-xs px-2 text-left text-sm text-texto focus-visible:bg-superficie-2 focus-visible:outline-none enabled:hover:bg-superficie-2 disabled:cursor-not-allowed disabled:opacity-50",
                    o.peligro && "text-peligro",
                  )}
                  disabled={o.deshabilitada}
                  onClick={() => {
                    setAbierto(false);
                    o.alElegir();
                  }}
                >
                  <span
                    className={cn(
                      "inline-grid w-3.5 shrink-0 place-items-center",
                      o.marcada ? "text-primario" : "text-tenue",
                    )}
                    aria-hidden
                  >
                    {o.marcada ? <IconoMarca {...ICONO} size={14} /> : o.icono}
                  </span>
                  <span className="flex-1 whitespace-nowrap">{o.etiqueta}</span>
                  {o.detalle && (
                    <span className="text-xs whitespace-nowrap text-tenue">{o.detalle}</span>
                  )}
                </button>
              ))}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
