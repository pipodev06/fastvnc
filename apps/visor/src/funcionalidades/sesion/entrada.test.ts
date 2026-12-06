import { describe, expect, it } from "vitest";
import { AcumuladorRueda, FiltroAltGr, SC_ALT_DER, SC_CONTROL_IZQ } from "./entrada";

function filtro() {
  const emitidos: [number, boolean][] = [];
  const tareas: (() => void)[] = [];
  const f = new FiltroAltGr(
    (sc, p) => emitidos.push([sc, p]),
    (fn) => tareas.push(fn) - 1,
    (id) => {
      tareas[id as number] = () => undefined;
    },
  );
  const vencer = () => tareas.splice(0).forEach((t) => t());
  return { f, emitidos, vencer };
}

describe("FiltroAltGr", () => {
  it("descarta el Ctrl fantasma de AltGr y su keyup", () => {
    const { f, emitidos } = filtro();
    f.bajar(SC_CONTROL_IZQ, 100);
    f.bajar(SC_ALT_DER, 100);
    f.bajar(0x10, 150); // Q → @ en teclado latinoamericano
    f.subir(0x10);
    f.subir(SC_CONTROL_IZQ);
    f.subir(SC_ALT_DER);
    expect(emitidos).toEqual([
      [SC_ALT_DER, true],
      [0x10, true],
      [0x10, false],
      [SC_ALT_DER, false],
    ]);
  });

  it("mantiene Ctrl real seguido de otra tecla", () => {
    const { f, emitidos } = filtro();
    f.bajar(SC_CONTROL_IZQ, 100);
    f.bajar(0x2e, 300); // C
    f.subir(0x2e);
    f.subir(SC_CONTROL_IZQ);
    expect(emitidos).toEqual([
      [SC_CONTROL_IZQ, true],
      [0x2e, true],
      [0x2e, false],
      [SC_CONTROL_IZQ, false],
    ]);
  });

  it("emite Ctrl solo al vencer el plazo", () => {
    const { f, emitidos, vencer } = filtro();
    f.bajar(SC_CONTROL_IZQ, 100);
    expect(emitidos).toEqual([]);
    vencer();
    expect(emitidos).toEqual([[SC_CONTROL_IZQ, true]]);
  });

  it("Ctrl real y luego AltGr tarde no se confunden", () => {
    const { f, emitidos, vencer } = filtro();
    f.bajar(SC_CONTROL_IZQ, 100);
    vencer();
    f.bajar(SC_ALT_DER, 400);
    expect(emitidos).toEqual([
      [SC_CONTROL_IZQ, true],
      [SC_ALT_DER, true],
    ]);
  });
});

describe("AcumuladorRueda", () => {
  it("una muesca de rueda da un paso con el signo correcto", () => {
    const r = new AcumuladorRueda();
    expect(r.pasos(100, 0)).toBe(1);
    expect(r.pasos(-100, 0)).toBe(-1);
    expect(r.pasos(-3, 1)).toBe(-1);
  });

  it("acumula deltas pequeños de touchpad", () => {
    const r = new AcumuladorRueda();
    const pasos = [10, 20, 30, 25, 20].map((d) => r.pasos(d, 0));
    expect(pasos).toEqual([0, 0, 0, 0, 1]);
  });

  it("limita los pasos por evento", () => {
    expect(new AcumuladorRueda().pasos(5000, 0)).toBe(10);
  });
});
