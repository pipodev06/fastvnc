import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

/** Une clases condicionales; ante utilidades en conflicto gana la última. */
export function cn(...clases: ClassValue[]) {
  return twMerge(clsx(clases));
}
