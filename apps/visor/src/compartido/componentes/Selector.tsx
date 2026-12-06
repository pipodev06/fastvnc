import { useId } from "react";
import { claseEtiqueta } from "./Campo";

interface Props<T extends string> {
  etiqueta: string;
  valor: T;
  opciones: { valor: T; texto: string }[];
  ayuda?: string;
  alCambiar: (valor: T) => void;
}

/** Grupo de opciones excluyentes en forma de botones segmentados. */
export function Selector<T extends string>({
  etiqueta,
  valor,
  opciones,
  ayuda,
  alCambiar,
}: Props<T>) {
  const id = useId();
  return (
    <div className="flex flex-col gap-1.5" role="radiogroup" aria-labelledby={id}>
      <span id={id} className={claseEtiqueta}>
        {etiqueta}
      </span>
      <div className="inline-flex w-fit gap-0.5 rounded-sm border border-borde bg-fondo p-0.5">
        {opciones.map((o) => (
          <button
            key={o.valor}
            type="button"
            role="radio"
            aria-checked={o.valor === valor}
            className="h-7 cursor-pointer rounded-xs px-3 text-sm text-tenue hover:text-texto aria-checked:bg-superficie-2 aria-checked:font-medium aria-checked:text-texto aria-checked:shadow-[inset_0_0_0_1px_var(--border-fuerte)]"
            onClick={() => alCambiar(o.valor)}
          >
            {o.texto}
          </button>
        ))}
      </div>
      {ayuda && <span className="text-xs text-tenue">{ayuda}</span>}
    </div>
  );
}
