import type { ReactNode } from "react";
import { cn } from "../cn";
import { INDICADOR } from "../notificaciones";

const TIPOS = {
  error: "before:bg-peligro",
  info: "before:bg-info",
  advertencia: "before:bg-advertencia",
} as const;

interface Props {
  tipo: keyof typeof TIPOS;
  titulo?: string;
  children: ReactNode;
}

/** Mensaje fijo dentro de una pantalla o modal (los pasajeros van como notificación). */
export function Aviso({ tipo, titulo, children }: Props) {
  return (
    <div
      className={cn(
        INDICADOR,
        "flex gap-2 rounded-sm border border-borde bg-superficie-2 py-2.5 pr-3.5 pl-4 text-sm",
        TIPOS[tipo],
      )}
      role={tipo === "error" ? "alert" : "status"}
    >
      <p>
        {titulo && <span className="font-semibold">{titulo}. </span>}
        {children}
      </p>
    </div>
  );
}
