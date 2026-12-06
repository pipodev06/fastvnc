// Decodifica el canal binario del backend con WebCodecs y dibuja en un canvas.
import { PAQUETE_CURSOR, PAQUETE_VIDEO } from "../../compartido/ipc";

const CODEC = "avc1.42E028"; // Constrained Baseline 4.0, Annex B (sin `description`).
const COLA_MAXIMA = 3; // Si el decoder se atrasa, se descartan frames hasta el próximo keyframe.

export interface Metricas {
  fps: number;
  mbps: number;
  decodificacionMs: number;
  descartados: number;
  hardware: boolean | null;
}

export interface Cursor {
  url: string;
  puntoX: number;
  puntoY: number;
}

export class Decodificador {
  private decoder: VideoDecoder | null = null;
  private esperandoClave = true;
  private inicioDecodificacion = new Map<number, number>();
  private frames = 0;
  private bytes = 0;
  private tiemposDecodificacion: number[] = [];
  private descartados = 0;
  private ventanaInicio = performance.now();
  private hardware: boolean | null = null;
  /** Pestaña oculta: no se decodifica ni se dibuja hasta volver a verla. */
  private pausado = false;
  private cursorPendiente: ArrayBuffer | null = null;

  constructor(
    private readonly lienzo: HTMLCanvasElement,
    private readonly alCursor: (c: Cursor) => void,
    private readonly alPedirKeyframe: () => void,
    private readonly alError: (mensaje: string) => void,
  ) {}

  static soportado(): boolean {
    return typeof VideoDecoder !== "undefined";
  }

  private crear() {
    this.decoder?.close();
    const ctx = this.lienzo.getContext("2d", { alpha: false, desynchronized: true });
    if (!ctx) {
      this.alError("No se pudo crear el lienzo.");
      return;
    }
    this.decoder = new VideoDecoder({
      output: (frame) => {
        const t0 = this.inicioDecodificacion.get(frame.timestamp);
        if (t0 !== undefined) {
          this.tiemposDecodificacion.push(performance.now() - t0);
          this.inicioDecodificacion.delete(frame.timestamp);
        }
        if (
          this.lienzo.width !== frame.displayWidth ||
          this.lienzo.height !== frame.displayHeight
        ) {
          this.lienzo.width = frame.displayWidth;
          this.lienzo.height = frame.displayHeight;
        }
        ctx.drawImage(frame, 0, 0);
        frame.close();
        this.frames++;
      },
      error: (e) => {
        // El decoder queda cerrado: se recrea en el próximo keyframe.
        this.decoder = null;
        this.esperandoClave = true;
        this.alPedirKeyframe();
        console.warn("[FastVNC] error del decoder:", e.message);
      },
    });
    const config: VideoDecoderConfig = {
      codec: CODEC,
      optimizeForLatency: true,
      hardwareAcceleration: "prefer-hardware",
    };
    this.decoder.configure(config);
    void VideoDecoder.isConfigSupported(config).then((r) => {
      this.hardware = r.supported ?? null;
    });
  }

  /**
   * Deja de decodificar y de dibujar (pestaña oculta). Los datos que llegan se descartan,
   * salvo el último cursor, que se aplica al reanudar.
   */
  pausar() {
    this.pausado = true;
    this.esperandoClave = true;
  }

  /** Vuelve a decodificar: pide un keyframe y la imagen reaparece con él. */
  reanudar() {
    if (!this.pausado) return;
    this.pausado = false;
    this.esperandoClave = true;
    this.alPedirKeyframe();
    const cursor = this.cursorPendiente;
    this.cursorPendiente = null;
    if (cursor) this.recibir(cursor);
  }

  recibir(datos: ArrayBuffer) {
    const vista = new DataView(datos);
    if (vista.byteLength < 1) return;
    const tipo = vista.getUint8(0);
    if (this.pausado) {
      if (tipo === PAQUETE_CURSOR) this.cursorPendiente = datos;
      return;
    }
    if (tipo === PAQUETE_VIDEO && vista.byteLength >= 18) {
      this.video(vista, datos);
    } else if (tipo === PAQUETE_CURSOR && vista.byteLength >= 9) {
      this.cursor(vista, datos);
    }
  }

  private video(vista: DataView, datos: ArrayBuffer) {
    const clave = vista.getUint8(1) === 1;
    const numero = Number(vista.getBigUint64(2, true));
    const cuerpo = new Uint8Array(datos, 18);
    this.bytes += cuerpo.byteLength;

    if (clave && (this.decoder === null || this.esperandoClave)) {
      if (this.decoder === null) this.crear();
      this.esperandoClave = false;
    }
    if (this.esperandoClave || this.decoder === null) {
      this.descartados++;
      return;
    }
    if (!clave && this.decoder.decodeQueueSize > COLA_MAXIMA) {
      this.esperandoClave = true;
      this.descartados++;
      this.alPedirKeyframe();
      return;
    }
    // El timestamp sirve de identificador del frame para medir la decodificación.
    this.inicioDecodificacion.set(numero, performance.now());
    try {
      this.decoder.decode(
        new EncodedVideoChunk({ type: clave ? "key" : "delta", timestamp: numero, data: cuerpo }),
      );
    } catch {
      this.esperandoClave = true;
      this.alPedirKeyframe();
    }
  }

  private cursor(vista: DataView, datos: ArrayBuffer) {
    const ancho = vista.getUint16(1, true);
    const alto = vista.getUint16(3, true);
    const puntoX = vista.getUint16(5, true);
    const puntoY = vista.getUint16(7, true);
    if (ancho === 0 || alto === 0 || datos.byteLength - 9 !== ancho * alto * 4) return;
    const lienzo = document.createElement("canvas");
    lienzo.width = ancho;
    lienzo.height = alto;
    const ctx = lienzo.getContext("2d");
    if (!ctx) return;
    ctx.putImageData(
      new ImageData(new Uint8ClampedArray(datos, 9, ancho * alto * 4), ancho, alto),
      0,
      0,
    );
    this.alCursor({ url: lienzo.toDataURL("image/png"), puntoX, puntoY });
  }

  /** Métricas desde la última llamada. */
  medir(): Metricas {
    const ahora = performance.now();
    const segundos = Math.max((ahora - this.ventanaInicio) / 1000, 0.001);
    const ordenados = [...this.tiemposDecodificacion].sort((a, b) => a - b);
    const m: Metricas = {
      fps: this.frames / segundos,
      mbps: (this.bytes * 8) / segundos / 1_000_000,
      decodificacionMs: ordenados[Math.floor(ordenados.length / 2)] ?? 0,
      descartados: this.descartados,
      hardware: this.hardware,
    };
    this.frames = 0;
    this.bytes = 0;
    this.tiemposDecodificacion = [];
    this.ventanaInicio = ahora;
    return m;
  }

  cerrar() {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
  }
}
