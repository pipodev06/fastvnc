// Combinaciones del menú Teclas, en scancodes PC set 1 (0xE0xx = extendida).
import type { Sistema } from "../../compartido/ipc";

const CTRL = 0x1d;
const ALT = 0x38;
const SUPR = 0xe053;
const WIN = 0xe05b;
const TAB = 0x0f;
const D = 0x20;
const F = (n: number) => 0x3a + n; // F1 = 0x3b … F10 = 0x44

export interface Combinacion {
  clave: string;
  etiqueta: string;
  detalle?: string;
  scancodes: number[];
}

export const COMBINACIONES_GENERALES: Combinacion[] = [
  {
    clave: "cas",
    etiqueta: "Ctrl+Alt+Supr",
    detalle: "Windows no deja capturarla",
    scancodes: [CTRL, ALT, SUPR],
  },
  { clave: "win", etiqueta: "Tecla Windows", scancodes: [WIN] },
  { clave: "wind", etiqueta: "Win+D", detalle: "escritorio o lanzador", scancodes: [WIN, D] },
  { clave: "alttab", etiqueta: "Alt+Tab", scancodes: [ALT, TAB] },
  { clave: "altf4", etiqueta: "Alt+F4", detalle: "cierra la ventana", scancodes: [ALT, F(4)] },
  { clave: "impr", etiqueta: "Imprimir pantalla", scancodes: [0xe037] },
];

/** Consolas de texto de Linux (Ctrl+Alt+F1…F7). */
export const COMBINACIONES_LINUX: Combinacion[] = Array.from({ length: 7 }, (_, i) => ({
  clave: `tty${i + 1}`,
  etiqueta: `Ctrl+Alt+F${i + 1}`,
  detalle: i === 6 ? "escritorio" : `consola ${i + 1}`,
  scancodes: [CTRL, ALT, F(i + 1)],
}));

export function combinacionesPara(sistema: Sistema | null): Combinacion[][] {
  return sistema === "windows"
    ? [COMBINACIONES_GENERALES]
    : [COMBINACIONES_GENERALES, COMBINACIONES_LINUX];
}
