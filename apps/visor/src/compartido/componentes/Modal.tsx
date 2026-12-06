import { useEffect, useId, useRef, type ReactNode } from "react";
import { cn } from "../cn";

interface Props {
  titulo: string;
  children: ReactNode;
  acciones: ReactNode;
  alCerrar: () => void;
  /** «amplio» para contenido con listas o tablas (explorador de archivos). */
  ancho?: "normal" | "amplio";
}

export function Modal({ titulo, children, acciones, alCerrar, ancho = "normal" }: Props) {
  const id = useId();
  const ref = useRef<HTMLDivElement>(null);
  // El padre suele pasar una función nueva en cada render: se guarda en una ref para que
  // el efecto de abajo corra solo al abrir y cerrar. Si dependiera de `alCerrar`, cada
  // tecla escrita en un campo lo reiniciaría y devolvería el foco al primer campo.
  const alCerrarRef = useRef(alCerrar);
  useEffect(() => {
    alCerrarRef.current = alCerrar;
  });

  useEffect(() => {
    // Elemento que tenía el foco antes de abrir (el que abrió el modal).
    const anterior =
      document.activeElement instanceof HTMLElement &&
      !ref.current?.contains(document.activeElement)
        ? document.activeElement
        : null;
    // Si un campo ya tomó el foco (autoFocus), se respeta; si no, el primer botón.
    if (!ref.current?.contains(document.activeElement)) {
      ref.current?.querySelector<HTMLElement>("button")?.focus();
    }
    const alTeclear = (e: KeyboardEvent) => {
      if (e.key === "Escape") alCerrarRef.current();
    };
    window.addEventListener("keydown", alTeclear);
    return () => {
      window.removeEventListener("keydown", alTeclear);
      anterior?.focus();
    };
  }, []);

  return (
    <div
      className="fixed inset-0 z-10 grid place-items-center bg-overlay"
      onMouseDown={(e) => e.target === e.currentTarget && alCerrar()}
    >
      <div
        ref={ref}
        className={cn(
          "flex max-h-[92vh] animate-entrar flex-col rounded-md border border-borde-fuerte bg-superficie shadow-md",
          ancho === "amplio" ? "w-[min(960px,92vw)]" : "w-[min(540px,92vw)]",
        )}
        role="dialog"
        aria-modal="true"
        aria-labelledby={id}
      >
        <h2 id={id} className="border-b border-borde px-5 py-3.5 text-md font-semibold">
          {titulo}
        </h2>
        <div className="flex flex-col gap-4 overflow-y-auto px-5 py-4">{children}</div>
        <div className="flex justify-end gap-2 rounded-b-md border-t border-borde bg-fondo/60 px-5 py-3">
          {acciones}
        </div>
      </div>
    </div>
  );
}
