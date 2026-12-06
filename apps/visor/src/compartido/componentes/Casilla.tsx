import { useId, type InputHTMLAttributes } from "react";
import { cn } from "../cn";

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, "type"> {
  etiqueta: string;
}

export function Casilla({ etiqueta, className, ...resto }: Props) {
  const id = useId();
  return (
    <label
      className={cn(
        "inline-flex cursor-pointer items-center gap-2 select-none has-disabled:cursor-not-allowed has-disabled:opacity-60",
        className,
      )}
      htmlFor={id}
    >
      <input
        id={id}
        type="checkbox"
        className="m-0 size-4 cursor-pointer accent-primario"
        {...resto}
      />
      <span>{etiqueta}</span>
    </label>
  );
}
