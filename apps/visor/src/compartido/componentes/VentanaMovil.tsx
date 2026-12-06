import { useRef, useState, type PointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cn } from "../cn";
import { ICONO, IconoCerrar } from "../iconos";

interface Props {
  titulo: string;
  alCerrar: () => void;
  children: ReactNode;
  className?: string;
}

/** Última posición: al reabrir la ventana vuelve donde el usuario la dejó. */
let ultimaPosicion: { x: number; y: number } | null = null;

/**
 * Ventana flotante que se arrastra desde el título. No bloquea la pantalla ni se cierra
 * al hacer clic fuera: queda abierta mientras se usa la sesión.
 */
export function VentanaMovil({ titulo, alCerrar, children, className }: Props) {
  const [pos, setPos] = useState(ultimaPosicion ?? { x: 16, y: 56 });
  const ref = useRef<HTMLDivElement>(null);
  const agarre = useRef<{ dx: number; dy: number } | null>(null);

  function empezar(e: PointerEvent<HTMLDivElement>) {
    if ((e.target as HTMLElement).closest("button")) return;
    agarre.current = { dx: e.clientX - pos.x, dy: e.clientY - pos.y };
    e.currentTarget.setPointerCapture(e.pointerId);
  }

  function mover(e: PointerEvent<HTMLDivElement>) {
    const a = agarre.current;
    const caja = ref.current;
    if (!a || !caja) return;
    // Siempre queda a la vista un trozo del título para poder recuperarla.
    const x = Math.min(Math.max(e.clientX - a.dx, 0), window.innerWidth - caja.offsetWidth);
    const y = Math.min(Math.max(e.clientY - a.dy, 0), window.innerHeight - 40);
    ultimaPosicion = { x, y };
    setPos({ x, y });
  }

  return createPortal(
    <div
      ref={ref}
      className={cn(
        "fixed z-20 flex max-h-[calc(100vh-1rem)] w-[min(520px,94vw)] animate-entrar flex-col rounded-md border border-borde-fuerte bg-superficie shadow-md",
        className,
      )}
      style={{ left: pos.x, top: pos.y }}
      role="dialog"
      aria-label={titulo}
    >
      <div
        className="flex cursor-grab touch-none items-center justify-between rounded-t-md border-b border-borde bg-fondo/50 py-1.5 pr-1.5 pl-4 select-none active:cursor-grabbing"
        onPointerDown={empezar}
        onPointerMove={mover}
        onPointerUp={() => (agarre.current = null)}
      >
        <span className="text-2xs font-medium tracking-wider text-tenue uppercase">{titulo}</span>
        <button
          type="button"
          className="grid size-7 place-items-center rounded-sm text-tenue hover:bg-superficie-2 hover:text-texto"
          onClick={alCerrar}
          title="Cerrar"
          aria-label="Cerrar"
        >
          <IconoCerrar {...ICONO} size={14} />
        </button>
      </div>
      <div className="flex flex-col gap-3 overflow-y-auto p-4">{children}</div>
    </div>,
    document.body,
  );
}
