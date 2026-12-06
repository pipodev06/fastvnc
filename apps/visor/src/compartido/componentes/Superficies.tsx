// Piezas de presentación repetidas en varias pantallas.
import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "../cn";

/** Caja con borde, fondo de superficie y sombra suave. */
export function Tarjeta({ className, ...resto }: HTMLAttributes<HTMLElement>) {
  return (
    <section
      className={cn("rounded-md border border-borde bg-superficie p-5", className)}
      {...resto}
    />
  );
}

/** Título de sección en versalitas, con un dato al lado y acciones a la derecha. */
export function TituloSeccion({
  titulo,
  detalle,
  children,
}: {
  titulo: ReactNode;
  detalle?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex min-h-7 items-center gap-3">
      <h2 className="flex items-center gap-2 text-2xs font-semibold tracking-wider text-tenue uppercase">
        {titulo}
      </h2>
      {detalle && <span className="cifra text-2xs text-tenue">{detalle}</span>}
      {children && <div className="ml-auto flex items-center gap-2">{children}</div>}
    </div>
  );
}

/** Contenido centrado para estados vacío, cargando o sin resultados. */
export function EstadoCentrado({ className, ...resto }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center gap-3 px-4 py-8 text-center text-tenue",
        className,
      )}
      {...resto}
    />
  );
}

/** Huella TLS en monoespaciada, seleccionable con un clic. */
export function Huella({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-sm border border-borde bg-fondo p-3 font-mono text-xs leading-relaxed break-all text-primario select-all">
      {children}
    </div>
  );
}
