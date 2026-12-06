// Preferencias de la UI (no son secretos): se guardan en localStorage.
import { useCallback, useEffect, useState } from "react";
import { compartirPortapapeles, type NivelCalidad } from "./ipc";

export type Tema = "sistema" | "claro" | "oscuro";

/** Colores de acento; los valores viven en estilos/tokens.css y estilos/acentos.css. */
export const ACENTOS = [
  { valor: "verde-azulado", texto: "Verde azulado" },
  { valor: "azul", texto: "Azul" },
  { valor: "violeta", texto: "Violeta" },
  { valor: "dorado", texto: "Dorado" },
  { valor: "naranja", texto: "Naranja" },
  { valor: "rosa", texto: "Rosa" },
  { valor: "coral", texto: "Coral" },
  { valor: "grafito", texto: "Grafito" },
] as const;
export type Acento = (typeof ACENTOS)[number]["valor"];

/** Tipografías de la interfaz; las cifras siguen en Geist Mono. */
export const FUENTES = [
  { valor: "geist", texto: "Geist" },
  { valor: "google-sans", texto: "Google Sans Flex" },
  { valor: "ubuntu-sans", texto: "Ubuntu Sans" },
  { valor: "inter", texto: "Inter" },
  { valor: "sistema", texto: "Del sistema" },
] as const;
export type Fuente = (typeof FUENTES)[number]["valor"];

/** Tamaño de la interfaz: texto base de 13, 14 o 15 px; todo escala en proporción. */
export const TAMANOS = [
  { valor: "compacto", texto: "Compacto" },
  { valor: "normal", texto: "Normal" },
  { valor: "grande", texto: "Grande" },
] as const;
export type Tamano = (typeof TAMANOS)[number]["valor"];
/** Cuándo la tecla Windows, Alt+Tab, etc. van al equipo remoto. */
export type CapturaTeclas = "completa" | "siempre";

export interface Preferencias {
  tema: Tema;
  acento: Acento;
  fuente: Fuente;
  tamano: Tamano;
  captura: CapturaTeclas;
  /** Nivel que se pide al empezar cada sesión. */
  calidad: NivelCalidad;
  /** Copiar y pegar texto entre este Windows y el equipo remoto. */
  portapapeles: boolean;
  /** Redes que barre «Buscar VNC» (`192.168.100.0/24, 10.0.0.5`); vacío: las redes locales. */
  redesVnc: string;
  /** Puertos que barre «Buscar VNC» (`5900-5920`); vacío: 5900–5920. */
  puertosVnc: string;
}

const CLAVE = "fastvnc.preferencias";
const PREDETERMINADAS: Preferencias = {
  tema: "oscuro",
  acento: "verde-azulado",
  fuente: "geist",
  tamano: "normal",
  captura: "completa",
  calidad: "Automatica",
  portapapeles: true,
  redesVnc: "",
  puertosVnc: "",
};
const EVENTO = "fastvnc:preferencias";

export function leerPreferencias(): Preferencias {
  try {
    const guardadas = JSON.parse(localStorage.getItem(CLAVE) ?? "{}") as Partial<Preferencias>;
    const p = { ...PREDETERMINADAS, ...guardadas };
    // «ambar» se reemplazó por «dorado» para no confundirse con los avisos.
    if ((p.acento as string) === "ambar") p.acento = "dorado";
    // Un valor que ya no existe (por ejemplo, un acento de una versión anterior) vuelve al predeterminado.
    if (!ACENTOS.some((a) => a.valor === p.acento)) p.acento = PREDETERMINADAS.acento;
    if (!FUENTES.some((f) => f.valor === p.fuente)) p.fuente = PREDETERMINADAS.fuente;
    if (!TAMANOS.some((t) => t.valor === p.tamano)) p.tamano = PREDETERMINADAS.tamano;
    return p;
  } catch {
    return PREDETERMINADAS;
  }
}

export function aplicarApariencia(p: Pick<Preferencias, "tema" | "acento" | "fuente" | "tamano">) {
  const raiz = document.documentElement;
  if (p.tema === "sistema") delete raiz.dataset.theme;
  else raiz.dataset.theme = p.tema === "claro" ? "light" : "dark";
  // Los predeterminados no llevan atributo: los valores base están en tokens.css y app.css.
  const fijar = (clave: string, valor: string, base: string) => {
    if (valor === base) delete raiz.dataset[clave];
    else raiz.dataset[clave] = valor;
  };
  fijar("acento", p.acento, PREDETERMINADAS.acento);
  fijar("fuente", p.fuente, PREDETERMINADAS.fuente);
  fijar("tamano", p.tamano, PREDETERMINADAS.tamano);
}

/** Preferencias compartidas por todas las pantallas; cambiar una avisa a las demás. */
export function usePreferencias(): [Preferencias, (cambio: Partial<Preferencias>) => void] {
  const [prefs, setPrefs] = useState(leerPreferencias);

  useEffect(() => {
    const recargar = () => setPrefs(leerPreferencias());
    window.addEventListener(EVENTO, recargar);
    return () => window.removeEventListener(EVENTO, recargar);
  }, []);

  const cambiar = useCallback((cambio: Partial<Preferencias>) => {
    const nuevas = { ...leerPreferencias(), ...cambio };
    localStorage.setItem(CLAVE, JSON.stringify(nuevas));
    aplicarApariencia(nuevas);
    if (cambio.portapapeles !== undefined) {
      void compartirPortapapeles(cambio.portapapeles).catch(() => undefined);
    }
    window.dispatchEvent(new Event(EVENTO));
  }, []);

  return [prefs, cambiar];
}
