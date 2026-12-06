import { useCallback, useEffect, useState } from "react";
import { Channel } from "@tauri-apps/api/core";
import type { EventoSesion, InfoSesion } from "./compartido/ipc";
import {
  activarSesion,
  desconectar,
  esErrorVisor,
  mensajeDeError,
  reconectar,
} from "./compartido/ipc";
import { useNotificar } from "./compartido/notificaciones";
import { PantallaInicio } from "./funcionalidades/inicio/PantallaInicio";
import { BarraPestanas } from "./funcionalidades/sesion/BarraPestanas";
import { PantallaReconectando } from "./funcionalidades/sesion/PantallaReconectando";
import { PantallaSesion } from "./funcionalidades/sesion/PantallaSesion";

export interface SesionEnCurso {
  info: InfoSesion;
  destino: string;
  canalVideo: Channel<ArrayBuffer>;
  canalEventos: Channel<EventoSesion>;
}

/**
 * Esperas antes de cada reintento tras una caída (~21 s en total): cubre un corte breve de
 * Wi-Fi o un reinicio del servidor.
 */
const ESPERAS_REINTENTO_MS = [1000, 2000, 3000, 5000, 5000, 5000];

interface Reconexion {
  /** Sesión que se reabre con el mismo identificador. */
  id: number;
  nombre: string;
  destino: string;
  motivo: string;
  intento: number;
}

/** Sesión abierta; `generacion` cambia al reconectar para montar la pantalla de nuevo. */
interface SesionAbierta extends SesionEnCurso {
  generacion: number;
}

type Vista = "inicio" | number;

export function App() {
  const [sesiones, setSesiones] = useState<SesionAbierta[]>([]);
  const [reconexiones, setReconexiones] = useState<Reconexion[]>([]);
  const [vista, setVista] = useState<Vista>("inicio");
  const [completa, setCompleta] = useState(false);
  const notificar = useNotificar();

  // Solo la sesión a la vista recibe las teclas del sistema.
  useEffect(() => {
    void activarSesion(typeof vista === "number" ? vista : null).catch(() => undefined);
  }, [vista]);
  useEffect(() => {
    if (vista === "inicio") setCompleta(false);
  }, [vista]);

  const quitarSesion = useCallback((id: number) => {
    setSesiones((l) => l.filter((s) => s.info.id !== id));
    setReconexiones((l) => l.filter((r) => r.id !== id));
    setVista((v) => (v === id ? "inicio" : v));
  }, []);

  /** Agrega la sesión (o la reemplaza si se reabrió). Una nueva pasa a la vista. */
  const agregar = useCallback((s: SesionEnCurso, reabierta = false) => {
    setSesiones((l) => [
      ...l.filter((x) => x.info.id !== s.info.id),
      { ...s, generacion: Date.now() },
    ]);
    if (!reabierta) setVista(s.info.id);
  }, []);

  function cerrar(id: number) {
    void desconectar(id).catch(() => undefined);
    quitarSesion(id);
  }

  const pestanas = [
    ...sesiones.map((s) => ({
      id: s.info.id,
      nombre: s.info.nombre_pantalla,
      destino: s.destino,
      reconectando: false,
    })),
    ...reconexiones.map((r) => ({
      id: r.id,
      nombre: r.nombre,
      destino: r.destino,
      reconectando: true,
    })),
  ].sort((a, b) => a.id - b.id);

  return (
    <div className="flex h-full flex-col">
      {pestanas.length > 0 && !completa && (
        <BarraPestanas pestanas={pestanas} vista={vista} alElegir={setVista} alCerrar={cerrar} />
      )}
      <div className="relative min-h-0 flex-1">
        <div className={vista === "inicio" ? "h-full overflow-auto" : "hidden"}>
          <PantallaInicio
            activa={vista === "inicio"}
            abiertos={[...sesiones.map((s) => s.destino), ...reconexiones.map((r) => r.destino)]}
            alConectar={(s) => agregar(s)}
          />
        </div>
        {sesiones.map((s) => (
          <div
            key={`${s.info.id}-${s.generacion}`}
            className={vista === s.info.id ? "absolute inset-0" : "hidden"}
          >
            <PantallaSesion
              sesion={s}
              activa={vista === s.info.id}
              alCompleta={setCompleta}
              alTerminar={(motivo, inesperada) => {
                if (inesperada) {
                  setSesiones((l) => l.filter((x) => x.info.id !== s.info.id));
                  setReconexiones((l) => [
                    ...l,
                    {
                      id: s.info.id,
                      nombre: s.info.nombre_pantalla,
                      destino: s.destino,
                      motivo,
                      intento: 1,
                    },
                  ]);
                } else {
                  // Libera el identificador (si el usuario ya salió, no hace nada).
                  void desconectar(s.info.id).catch(() => undefined);
                  quitarSesion(s.info.id);
                  notificar({ tipo: "info", titulo: motivo.replace(/\.$/, "") });
                }
              }}
            />
          </div>
        ))}
        {reconexiones.map((r) => (
          <Reintento
            key={r.id}
            reconexion={r}
            visible={vista === r.id}
            alAvanzar={(intento) =>
              setReconexiones((l) => l.map((x) => (x.id === r.id ? { ...x, intento } : x)))
            }
            alReabrir={(info, canalVideo, canalEventos) => {
              setReconexiones((l) => l.filter((x) => x.id !== r.id));
              agregar({ info, destino: r.destino, canalVideo, canalEventos }, true);
            }}
            alAbandonar={(tipo, titulo, texto) => {
              void desconectar(r.id).catch(() => undefined);
              quitarSesion(r.id);
              notificar({ tipo, titulo, texto });
            }}
          />
        ))}
      </div>
    </div>
  );
}

interface PropsReintento {
  reconexion: Reconexion;
  visible: boolean;
  alAvanzar: (intento: number) => void;
  alReabrir: (
    info: InfoSesion,
    canalVideo: Channel<ArrayBuffer>,
    canalEventos: Channel<EventoSesion>,
  ) => void;
  alAbandonar: (tipo: "info" | "error", titulo: string, texto?: string) => void;
}

/** Reintentos de una sesión caída, con espera creciente; se detienen si el error no es de red. */
function Reintento({ reconexion, visible, alAvanzar, alReabrir, alAbandonar }: PropsReintento) {
  const { id, intento, motivo } = reconexion;
  const [cancelada, setCancelada] = useState(false);

  useEffect(() => {
    if (cancelada) return;
    const espera = ESPERAS_REINTENTO_MS[intento - 1];
    if (espera === undefined) {
      alAbandonar("error", "No se pudo reconectar", motivo);
      return;
    }
    let vigente = true;
    const t = window.setTimeout(async () => {
      const canalVideo = new Channel<ArrayBuffer>();
      const canalEventos = new Channel<EventoSesion>();
      try {
        const info = await reconectar(id, canalVideo, canalEventos);
        if (!vigente) {
          await desconectar(id);
          return;
        }
        alReabrir(info, canalVideo, canalEventos);
      } catch (e) {
        if (!vigente) return;
        if (esErrorVisor(e) && e.tipo === "error") alAvanzar(intento + 1);
        else alAbandonar("error", "Conexión perdida", mensajeDeError(e));
      }
    }, espera);
    return () => {
      vigente = false;
      window.clearTimeout(t);
    };
    // Los avisos al padre cambian en cada render: el efecto depende solo del intento.
  }, [id, intento, cancelada]);

  if (!visible) return null;
  return (
    <div className="absolute inset-0">
      <PantallaReconectando
        destino={reconexion.destino}
        motivo={motivo}
        intento={intento}
        total={ESPERAS_REINTENTO_MS.length}
        alCancelar={() => {
          setCancelada(true);
          alAbandonar("info", "Reconexión cancelada");
        }}
      />
    </div>
  );
}
