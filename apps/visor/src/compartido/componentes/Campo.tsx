import { useId, type InputHTMLAttributes, type Ref } from "react";
import { cn } from "../cn";

/** Etiqueta de un campo; también la usan Selector y otros rótulos pequeños. */
export const claseEtiqueta = "text-2xs font-medium tracking-wider text-tenue uppercase";

/** Caja de texto; también la usa el buscador del inicio. */
export const claseEntrada =
  "h-8.5 rounded-sm border border-borde bg-fondo px-2.5 text-texto placeholder:text-tenue/70 enabled:hover:border-borde-fuerte focus-visible:border-primario focus-visible:ring-2 focus-visible:ring-primario/25 focus-visible:outline-none disabled:opacity-60";

interface Props extends InputHTMLAttributes<HTMLInputElement> {
  etiqueta: string;
  /** Valor técnico (MAC, IP, puerto): en monoespaciada. */
  mono?: boolean;
  ref?: Ref<HTMLInputElement>;
}

export function Campo({ etiqueta, mono = false, className, ref, ...resto }: Props) {
  const id = useId();
  return (
    <div className={cn("flex flex-col gap-1.5", className)}>
      <label className={claseEtiqueta} htmlFor={id}>
        {etiqueta}
      </label>
      <input
        ref={ref}
        id={id}
        className={cn(claseEntrada, mono && "cifra placeholder:font-sans")}
        {...resto}
      />
    </div>
  );
}
