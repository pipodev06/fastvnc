import { useEffect, type RefObject } from "react";

/** Mientras `abierto`, cierra con un clic fuera de `ref` o con Esc. */
export function useCerrarFuera(
  ref: RefObject<HTMLElement | null>,
  abierto: boolean,
  cerrar: () => void,
) {
  useEffect(() => {
    if (!abierto) return;
    const fuera = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) cerrar();
    };
    const tecla = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        cerrar();
      }
    };
    document.addEventListener("mousedown", fuera);
    window.addEventListener("keydown", tecla, true);
    return () => {
      document.removeEventListener("mousedown", fuera);
      window.removeEventListener("keydown", tecla, true);
    };
  }, [ref, abierto, cerrar]);
}
