import { cn } from "../cn";

/** Indicador de carga circular; hereda el color del texto. */
export function Giro({ className }: { className?: string }) {
  return (
    <span
      aria-hidden
      className={cn(
        "inline-block size-3.5 animate-giro rounded-full border-2 border-current border-r-transparent",
        className,
      )}
    />
  );
}
