import { useState, type MouseEvent } from "react";

interface Props {
  titulo: string;
  /** Una muestra por segundo, la más reciente al final. null: sin dato en ese segundo. */
  valores: (number | null)[];
  unidad: string;
  decimales?: number;
  /** Muestras que caben en el ancho (las más viejas salen por la izquierda). */
  capacidad: number;
}

const ALTO = 36;
const ANCHO = 120;

/**
 * Línea de evolución de una sola métrica. Sin leyenda (el título la nombra), eje cero
 * abajo y valor actual a la derecha; al pasar el mouse muestra el valor de ese segundo.
 */
export function MiniGrafica({ titulo, valores, unidad, decimales = 0, capacidad }: Props) {
  const [indice, setIndice] = useState<number | null>(null);
  const datos = valores.slice(-capacidad);
  const validos = datos.filter((v): v is number => v !== null);
  const maximo = Math.max(1e-9, ...validos) * 1.15;
  const paso = ANCHO / Math.max(1, capacidad - 1);
  const desde = capacidad - datos.length;
  const x = (i: number) => (desde + i) * paso;
  const y = (v: number) => ALTO - 1 - (v / maximo) * (ALTO - 2);

  // Tramos continuos: un segundo sin dato corta la línea en vez de inventar un valor.
  const tramos: string[] = [];
  let actual: string[] = [];
  datos.forEach((v, i) => {
    if (v === null) {
      if (actual.length) tramos.push(actual.join(" "));
      actual = [];
    } else actual.push(`${x(i).toFixed(1)},${y(v).toFixed(1)}`);
  });
  if (actual.length) tramos.push(actual.join(" "));

  const elegido = indice !== null ? datos[indice] : undefined;
  const ultimo = datos.length ? datos[datos.length - 1] : null;
  const mostrado = indice !== null ? elegido : ultimo;
  const texto =
    mostrado === null || mostrado === undefined ? "—" : `${mostrado.toFixed(decimales)} ${unidad}`;
  const hace = indice !== null ? datos.length - 1 - indice : 0;

  function mover(e: MouseEvent<SVGSVGElement>) {
    const caja = e.currentTarget.getBoundingClientRect();
    const posicion = ((e.clientX - caja.left) / caja.width) * ANCHO;
    const i = Math.round(posicion / paso) - desde;
    setIndice(i >= 0 && i < datos.length ? i : null);
  }

  return (
    <figure className="m-0 flex flex-col gap-1">
      <figcaption className="flex items-baseline justify-between gap-2 text-xs whitespace-nowrap">
        <span className="truncate text-tenue">{titulo}</span>
        <span className="cifra shrink-0 text-texto">
          {texto}
          {indice !== null && hace > 0 && <span className="text-tenue"> · hace {hace} s</span>}
        </span>
      </figcaption>
      <svg
        viewBox={`0 0 ${ANCHO} ${ALTO}`}
        preserveAspectRatio="none"
        className="h-9 w-full overflow-visible"
        role="img"
        aria-label={`${titulo}: ${texto}`}
        onMouseMove={mover}
        onMouseLeave={() => setIndice(null)}
      >
        <line
          x1={0}
          x2={ANCHO}
          y1={ALTO - 0.5}
          y2={ALTO - 0.5}
          className="stroke-borde"
          strokeWidth={1}
          vectorEffect="non-scaling-stroke"
        />
        {tramos.map((puntos, i) => (
          <polyline
            key={i}
            points={puntos}
            fill="none"
            className="stroke-primario"
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        ))}
        {indice !== null && elegido !== null && elegido !== undefined && (
          <line
            x1={x(indice)}
            x2={x(indice)}
            y1={0}
            y2={ALTO}
            className="stroke-tenue"
            strokeWidth={1}
            vectorEffect="non-scaling-stroke"
          />
        )}
      </svg>
    </figure>
  );
}
