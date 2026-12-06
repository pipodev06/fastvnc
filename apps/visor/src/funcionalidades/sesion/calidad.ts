import type { NivelCalidad } from "../../compartido/ipc";

export const OPCIONES_CALIDAD: { nivel: NivelCalidad; texto: string; detalle: string }[] = [
  { nivel: "Automatica", texto: "Automática", detalle: "la del servidor" },
  { nivel: "Alta", texto: "Alta", detalle: "más nitidez" },
  { nivel: "Equilibrada", texto: "Equilibrada", detalle: "hasta 30 fps" },
  { nivel: "Baja", texto: "Baja", detalle: "red lenta, 15 fps" },
];

export type Escala = "ajustar" | "real";
