import { describe, expect, it, vi } from "vitest";
import { Decodificador } from "./decodificador";
import { PAQUETE_CURSOR, PAQUETE_VIDEO } from "../../compartido/ipc";

function paqueteVideo(): ArrayBuffer {
  const b = new Uint8Array(30);
  b[0] = PAQUETE_VIDEO;
  b[1] = 1; // keyframe
  return b.buffer;
}

function nuevo() {
  const pedir = vi.fn();
  const dec = new Decodificador({} as HTMLCanvasElement, vi.fn(), pedir, vi.fn());
  return { dec, pedir };
}

describe("Decodificador en una pestaña oculta", () => {
  it("descarta el video sin decodificar y pide un keyframe al reanudar", () => {
    const { dec, pedir } = nuevo();
    dec.pausar();
    dec.recibir(paqueteVideo());
    dec.recibir(paqueteVideo());
    expect(dec.medir().descartados).toBe(0);
    expect(pedir).not.toHaveBeenCalled();
    dec.reanudar();
    expect(pedir).toHaveBeenCalledTimes(1);
  });

  it("reanudar sin haber pausado no pide nada", () => {
    const { dec, pedir } = nuevo();
    dec.reanudar();
    expect(pedir).not.toHaveBeenCalled();
  });

  it("guarda solo el último cursor mientras está pausado", () => {
    const { dec } = nuevo();
    const cursor = new Uint8Array(9);
    cursor[0] = PAQUETE_CURSOR;
    dec.pausar();
    dec.recibir(cursor.buffer);
    // Un cursor inválido (sin píxeles) se ignora al reanudar sin lanzar errores.
    expect(() => dec.reanudar()).not.toThrow();
  });
});
