// Explorador de solo lectura del equipo remoto: elegir archivos para traerlos a este PC.
import { useCallback, useEffect, useState } from "react";
import { Boton } from "../../compartido/componentes/Boton";
import { Giro } from "../../compartido/componentes/Giro";
import { Modal } from "../../compartido/componentes/Modal";
import { EstadoCentrado } from "../../compartido/componentes/Superficies";
import { cn } from "../../compartido/cn";
import { ICONO, IconoCarpeta, IconoSubir, IconoTraer } from "../../compartido/iconos";
import {
  listarCarpeta,
  mensajeDeError,
  type ContenidoCarpeta,
  type EntradaCarpeta,
} from "../../compartido/ipc";
import { tamanoLegible } from "./PanelArchivos";

interface Props {
  /** Sesión a la que pertenece el explorador. */
  sesion: number;
  destino: string;
  alTraer: (rutas: string[]) => void;
  alCerrar: () => void;
}

/** Une carpeta y nombre con el separador del equipo remoto (Windows o Linux). */
export function unirRuta(carpeta: string, nombre: string): string {
  const separador = /^[A-Za-z]:/.test(carpeta) || carpeta.includes("\\") ? "\\" : "/";
  return carpeta.endsWith(separador) ? carpeta + nombre : carpeta + separador + nombre;
}

const FECHA = new Intl.DateTimeFormat("es-PE", { dateStyle: "short", timeStyle: "short" });

function fecha(segundos: number): string {
  return segundos > 0 ? FECHA.format(new Date(segundos * 1000)) : "";
}

export function ModalExplorador({ sesion, destino, alTraer, alCerrar }: Props) {
  const [inicio, setInicio] = useState<EntradaCarpeta[]>([]);
  const [contenido, setContenido] = useState<ContenidoCarpeta | null>(null);
  const [cargando, setCargando] = useState(true);
  const [error, setError] = useState("");
  const [elegidos, setElegidos] = useState<Set<string>>(new Set());

  const abrir = useCallback(
    (ruta: string) => {
      setCargando(true);
      setError("");
      listarCarpeta(sesion, ruta).then(
        (c) => {
          if (ruta === "") setInicio(c.entradas);
          setContenido(c);
          setElegidos(new Set());
          setError(c.error);
          setCargando(false);
        },
        (e) => {
          setError(mensajeDeError(e));
          setCargando(false);
        },
      );
    },
    [sesion],
  );

  useEffect(() => abrir(""), [abrir]);

  const ruta = contenido?.ruta ?? "";
  const entradas = contenido?.entradas ?? [];
  const alternar = (nombre: string) =>
    setElegidos((s) => {
      const n = new Set(s);
      if (n.has(nombre)) n.delete(nombre);
      else n.add(nombre);
      return n;
    });
  const entrar = (e: EntradaCarpeta) => abrir(e.destino || unirRuta(ruta, e.nombre));

  return (
    <Modal
      titulo={`Traer archivos de ${destino}`}
      ancho="amplio"
      alCerrar={alCerrar}
      acciones={
        <>
          <Boton onClick={alCerrar}>Cancelar</Boton>
          <Boton
            variante="primario"
            disabled={elegidos.size === 0}
            onClick={() => alTraer([...elegidos].map((n) => unirRuta(ruta, n)))}
          >
            <IconoTraer {...ICONO} />
            {elegidos.size > 1 ? `Traer ${elegidos.size} archivos` : "Traer"}
          </Boton>
        </>
      }
    >
      <div className="flex flex-wrap gap-1.5" aria-label="Carpetas de inicio">
        {inicio.map((r) => (
          <Boton
            key={r.destino}
            compacto
            className={cn(ruta === r.destino && "border-primario")}
            onClick={() => abrir(r.destino)}
          >
            <IconoCarpeta {...ICONO} />
            {r.nombre}
          </Boton>
        ))}
      </div>

      <div className="flex items-center gap-2">
        <Boton
          compacto
          disabled={cargando || contenido?.padre == null}
          onClick={() => contenido?.padre != null && abrir(contenido.padre)}
          title="Carpeta superior"
          aria-label="Carpeta superior"
        >
          <IconoSubir {...ICONO} />
        </Boton>
        <code
          className="min-w-0 flex-1 truncate rounded-sm bg-fondo px-2 py-1 font-mono text-xs"
          title={ruta}
        >
          {ruta || "Carpetas de inicio"}
        </code>
        {cargando && <Giro />}
      </div>

      <div className="h-[min(52vh,480px)] overflow-y-auto rounded-sm border border-borde">
        {error ? (
          <EstadoCentrado className="text-peligro">{error}</EstadoCentrado>
        ) : !cargando && entradas.length === 0 ? (
          <EstadoCentrado>Carpeta vacía</EstadoCentrado>
        ) : (
          <ul className="divide-y divide-borde text-sm">
            {entradas.map((e) => {
              const marcado = elegidos.has(e.nombre);
              return (
                <li key={e.nombre}>
                  <button
                    type="button"
                    className={cn(
                      "grid w-full grid-cols-[auto_1fr_auto_auto] items-center gap-3 px-3 py-2 text-left hover:bg-superficie-2 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primario",
                      marcado && "bg-primario-suave",
                    )}
                    aria-pressed={e.carpeta ? undefined : marcado}
                    onClick={() => (e.carpeta ? entrar(e) : alternar(e.nombre))}
                  >
                    {e.carpeta ? (
                      <IconoCarpeta {...ICONO} className="text-primario" />
                    ) : (
                      <input
                        type="checkbox"
                        readOnly
                        tabIndex={-1}
                        checked={marcado}
                        className="pointer-events-none m-0 size-4 accent-primario"
                        aria-hidden
                      />
                    )}
                    <span className="truncate" title={e.nombre}>
                      {e.nombre}
                    </span>
                    <span className="text-xs text-tenue tabular-nums">
                      {e.carpeta ? "Carpeta" : tamanoLegible(e.tamano)}
                    </span>
                    <span className="w-32 text-right text-xs text-tenue tabular-nums">
                      {fecha(e.modificado)}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
      <p className="text-xs text-tenue">
        {contenido?.recortada
          ? "La carpeta tiene más de 2000 elementos: se muestran los primeros. "
          : ""}
        Solo lectura. Las carpetas no se traen: comprímelas antes en el equipo remoto. Los archivos
        llegan a Descargas\FastVNC de este PC.
      </p>
    </Modal>
  );
}
