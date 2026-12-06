import type { ButtonHTMLAttributes } from "react";
import { cn } from "../cn";
import { Giro } from "./Giro";

export type VarianteBoton = "normal" | "primario" | "peligro" | "fantasma";

const VARIANTES: Record<VarianteBoton, string> = {
  normal: "",
  primario:
    "border-primario bg-primario text-primario-contraste enabled:hover:border-primario-hover enabled:hover:bg-primario-hover",
  peligro: "text-peligro enabled:hover:border-peligro enabled:hover:bg-peligro/10",
  /** Sin borde ni fondo hasta pasar el mouse: barras de herramientas y acciones de fila. */
  fantasma:
    "border-transparent bg-transparent text-tenue enabled:hover:border-transparent enabled:hover:bg-superficie-2 enabled:hover:text-texto",
};

/** Clases del botón; también las usa el disparador del Menu. */
export function clasesBoton({
  variante = "normal",
  compacto = false,
  activo = false,
}: {
  variante?: VarianteBoton;
  compacto?: boolean;
  activo?: boolean;
}) {
  return cn(
    "inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-sm border border-borde bg-superficie px-3 text-sm font-medium whitespace-nowrap text-texto transition-colors enabled:hover:border-borde-fuerte enabled:hover:bg-superficie-2 disabled:cursor-not-allowed disabled:opacity-50 [&_svg]:shrink-0",
    VARIANTES[variante],
    compacto && "h-7 px-2.5 text-xs",
    activo && "border-primario bg-primario-suave text-texto",
  );
}

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variante?: VarianteBoton;
  compacto?: boolean;
  cargando?: boolean;
}

export function Boton({
  variante = "normal",
  compacto = false,
  cargando = false,
  disabled,
  className,
  children,
  ...resto
}: Props) {
  return (
    <button
      type="button"
      className={cn(clasesBoton({ variante, compacto }), className)}
      disabled={disabled || cargando}
      aria-busy={cargando}
      {...resto}
    >
      {cargando && <Giro />}
      {children}
    </button>
  );
}
