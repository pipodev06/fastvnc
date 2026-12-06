import type { ReactNode } from "react";
import { cn } from "../cn";

export type EstadoInsignia = "neutro" | "exito" | "advertencia" | "peligro";

const ESTADOS: Record<EstadoInsignia, string> = {
  neutro: "",
  exito: "text-exito",
  advertencia: "text-advertencia",
  peligro: "text-peligro",
};

interface Props {
  estado?: EstadoInsignia;
  /** Muestra un punto de color además del texto (el estado no depende solo del color). */
  punto?: boolean;
  titulo?: string;
  className?: string;
  children: ReactNode;
}

export function Insignia({ estado = "neutro", punto = false, titulo, className, children }: Props) {
  return (
    <span
      className={cn(
        "inline-flex h-5.5 items-center gap-1.5 rounded-xs border border-borde bg-superficie-2 px-1.5 font-mono text-2xs whitespace-nowrap text-tenue tabular-nums [&_svg]:shrink-0",
        ESTADOS[estado],
        className,
      )}
      title={titulo}
    >
      {punto && <span className="size-1.5 rounded-full bg-current" aria-hidden />}
      {children}
    </span>
  );
}
