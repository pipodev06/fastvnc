import type { HTMLAttributes } from "react";
import { cn } from "../cn";

/** Etiqueta pequeña de estado (el color lo pone quien la usa). */
export function Pastilla({ className, ...resto }: HTMLAttributes<HTMLSpanElement>) {
  return (
    <span
      className={cn(
        "inline-flex h-5.5 w-fit items-center gap-1.5 rounded-xs px-2 font-mono text-2xs font-medium tracking-wider uppercase",
        className,
      )}
      {...resto}
    />
  );
}
