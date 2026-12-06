// Notificaciones breves (toasts) abajo a la derecha, visibles en cualquier pantalla.
import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Boton } from "./componentes/Boton";
import { cn } from "./cn";
import { ICONO, IconoAdvertencia, IconoCerrar, IconoError, IconoExito, IconoInfo } from "./iconos";

export type TipoNotificacion = "exito" | "info" | "advertencia" | "error";

export interface Notificacion {
  tipo: TipoNotificacion;
  titulo: string;
  texto?: string;
}

interface NotificacionVisible extends Notificacion {
  id: number;
}

/** Los errores se quedan más tiempo: suelen explicar por qué terminó algo. */
const DURACION_MS: Record<TipoNotificacion, number> = {
  exito: 3500,
  info: 5000,
  advertencia: 7000,
  error: 9000,
};
const MAXIMO = 4;

/** Franja de estado: más corta que el recuadro, centrada, separada del borde y redondeada. */
export const INDICADOR =
  "relative before:absolute before:top-1/2 before:left-1.5 before:h-1/2 before:w-[3px] before:-translate-y-1/2 before:rounded-full";

const ESTILOS = {
  exito: { Icono: IconoExito, borde: "before:bg-exito", color: "text-exito" },
  info: { Icono: IconoInfo, borde: "before:bg-primario", color: "text-primario" },
  advertencia: {
    Icono: IconoAdvertencia,
    borde: "before:bg-advertencia",
    color: "text-advertencia",
  },
  error: { Icono: IconoError, borde: "before:bg-peligro", color: "text-peligro" },
};

const Contexto = createContext<(n: Notificacion) => void>(() => undefined);

export function useNotificar() {
  return useContext(Contexto);
}

export function ProveedorNotificaciones({ children }: { children: ReactNode }) {
  const [lista, setLista] = useState<NotificacionVisible[]>([]);
  const siguiente = useRef(1);

  const cerrar = useCallback((id: number) => {
    setLista((l) => l.filter((n) => n.id !== id));
  }, []);

  const notificar = useCallback(
    (n: Notificacion) => {
      const id = siguiente.current++;
      setLista((l) => [...l, { ...n, id }].slice(-MAXIMO));
      window.setTimeout(() => cerrar(id), DURACION_MS[n.tipo]);
    },
    [cerrar],
  );

  const valor = useMemo(() => notificar, [notificar]);

  return (
    <Contexto.Provider value={valor}>
      {children}
      <div
        className="pointer-events-none fixed right-4 bottom-4 z-50 flex w-[min(380px,calc(100vw-2rem))] flex-col gap-2"
        aria-live="polite"
      >
        {lista.map((n) => {
          const { Icono, borde, color } = ESTILOS[n.tipo];
          return (
            <div
              key={n.id}
              className={cn(
                "pointer-events-auto flex animate-entrar items-start gap-3 rounded-md border border-borde-fuerte bg-superficie py-3 pr-3 pl-4 shadow-md motion-reduce:animate-none",
                INDICADOR,
                borde,
              )}
              role={n.tipo === "error" ? "alert" : "status"}
            >
              <Icono {...ICONO} size={18} className={cn("mt-px shrink-0", color)} />
              <div className="min-w-0 flex-1 text-sm">
                <div className="font-semibold">{n.titulo}</div>
                {n.texto && <div className="mt-0.5 text-tenue">{n.texto}</div>}
              </div>
              <Boton
                compacto
                variante="fantasma"
                className="size-6 shrink-0 px-0"
                aria-label="Cerrar notificación"
                onClick={() => cerrar(n.id)}
              >
                <IconoCerrar {...ICONO} size={14} />
              </Boton>
            </div>
          );
        })}
      </div>
    </Contexto.Provider>
  );
}
