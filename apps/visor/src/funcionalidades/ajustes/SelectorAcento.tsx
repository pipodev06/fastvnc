import { useId } from "react";
import { claseEtiqueta } from "../../compartido/componentes/Campo";
import { ICONO, IconoMarca } from "../../compartido/iconos";
import { ACENTOS, type Acento } from "../../compartido/preferencias";

interface Props {
  valor: Acento;
  alCambiar: (acento: Acento) => void;
}

/** Fila de muestras de color; cada una toma su tono del tema vigente (acentos.css). */
export function SelectorAcento({ valor, alCambiar }: Props) {
  const id = useId();
  const actual = ACENTOS.find((a) => a.valor === valor)?.texto ?? "";
  return (
    <div className="flex flex-col gap-1.5" role="radiogroup" aria-labelledby={id}>
      <span id={id} className={claseEtiqueta}>
        Acento <span className="ml-1 tracking-normal normal-case">· {actual}</span>
      </span>
      <div className="flex flex-wrap gap-2">
        {ACENTOS.map((a) => (
          <button
            key={a.valor}
            type="button"
            role="radio"
            aria-checked={a.valor === valor}
            aria-label={a.texto}
            title={a.texto}
            className="grid size-7 cursor-pointer place-items-center rounded-sm border border-borde text-fondo outline-offset-2 hover:border-borde-fuerte aria-checked:border-texto"
            style={{ background: `var(--muestra-${a.valor})` }}
            onClick={() => alCambiar(a.valor)}
          >
            {a.valor === valor && <IconoMarca {...ICONO} size={14} strokeWidth={2.5} />}
          </button>
        ))}
      </div>
    </div>
  );
}
