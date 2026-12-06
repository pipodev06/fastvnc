// Lógica de entrada independiente del DOM (probada con Vitest).

export const SC_CONTROL_IZQ = 0x1d;
export const SC_ALT_DER = 0xe038;
/** Ventana en ms para reconocer el Ctrl fantasma que Windows antepone a AltGr. */
const VENTANA_ALTGR_MS = 50;

type Emitir = (scancode: number, presionada: boolean) => void;
type Programar = (fn: () => void, ms: number) => unknown;
type Cancelar = (id: unknown) => void;

/**
 * En Windows, AltGr llega como ControlLeft + AltRight con la misma marca de tiempo.
 * Se retiene ControlLeft unos milisegundos: si enseguida llega AltRight, se descarta
 * (y también su keyup), para que la VM reciba solo AltGr y salgan @, €, etc.
 */
export class FiltroAltGr {
  private pendiente: { tiempo: number; id: unknown } | null = null;
  private fantasma = false;

  constructor(
    private readonly emitir: Emitir,
    private readonly programar: Programar = (fn, ms) => setTimeout(fn, ms),
    private readonly cancelar: Cancelar = (id) => clearTimeout(id as number),
  ) {}

  private soltarPendiente() {
    if (!this.pendiente) return;
    this.cancelar(this.pendiente.id);
    this.pendiente = null;
    this.emitir(SC_CONTROL_IZQ, true);
  }

  bajar(scancode: number, tiempo: number) {
    if (scancode === SC_CONTROL_IZQ) {
      this.soltarPendiente();
      const id = this.programar(() => this.soltarPendiente(), VENTANA_ALTGR_MS * 2);
      this.pendiente = { tiempo, id };
      return;
    }
    if (
      scancode === SC_ALT_DER &&
      this.pendiente &&
      Math.abs(tiempo - this.pendiente.tiempo) <= VENTANA_ALTGR_MS
    ) {
      this.cancelar(this.pendiente.id);
      this.pendiente = null;
      this.fantasma = true;
    } else {
      this.soltarPendiente();
    }
    this.emitir(scancode, true);
  }

  subir(scancode: number) {
    if (scancode === SC_CONTROL_IZQ && this.fantasma) {
      this.fantasma = false;
      return;
    }
    this.soltarPendiente();
    this.emitir(scancode, false);
  }

  reiniciar() {
    if (this.pendiente) this.cancelar(this.pendiente.id);
    this.pendiente = null;
    this.fantasma = false;
  }
}

const PIXELES_POR_PASO = 100;
const PIXELES_POR_LINEA = 33;
const PASOS_MAXIMOS = 10;

/**
 * Convierte deltas de rueda en pasos enteros. Una muesca de rueda (≥ 50 px) da al menos
 * un paso; los deltas pequeños de un touchpad se acumulan hasta completar uno.
 */
export class AcumuladorRueda {
  private acumulado = 0;

  pasos(delta: number, modo: number): number {
    const px = modo === 1 ? delta * PIXELES_POR_LINEA : modo === 2 ? delta * 800 : delta;
    if (px === 0) return 0;
    if (Math.sign(px) !== Math.sign(this.acumulado)) this.acumulado = 0;
    this.acumulado += px;
    let pasos = Math.trunc(this.acumulado / PIXELES_POR_PASO);
    if (pasos === 0 && Math.abs(px) >= PIXELES_POR_PASO / 2) pasos = Math.sign(px);
    this.acumulado = pasos === 0 ? this.acumulado : 0;
    return Math.max(-PASOS_MAXIMOS, Math.min(PASOS_MAXIMOS, pasos));
  }
}
