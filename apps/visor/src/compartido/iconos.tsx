// Íconos de la app (Lucide): un solo lugar para elegirlos y un tamaño común.
import type { LucideProps } from "lucide-react";

export {
  SlidersHorizontal as IconoCalidad,
  CircleAlert as IconoError,
  TriangleAlert as IconoAdvertencia,
  Check as IconoMarca,
  ChevronDown as IconoDesplegar,
  CircleCheck as IconoExito,
  Monitor as IconoEquipo,
  Plus as IconoAgregar,
  MonitorDot as IconoMonitor,
  Ellipsis as IconoMas,
  File as IconoArchivo,
  Folder as IconoCarpeta,
  CornerLeftUp as IconoSubir,
  Download as IconoTraer,
  Upload as IconoSubida,
  FileUp as IconoEnviarArchivo,
  Info as IconoInfo,
  Keyboard as IconoTeclas,
  Maximize as IconoCompleta,
  Minimize as IconoSalirCompleta,
  Pencil as IconoRenombrar,
  ArrowRight as IconoConectar,
  Unplug as IconoDesconectar,
  Power as IconoEncender,
  Search as IconoBuscar,
  Settings as IconoAjustes,
  SquareTerminal as IconoLinux,
  Trash2 as IconoOlvidar,
  Wifi as IconoRed,
  X as IconoCerrar,
} from "lucide-react";

/** Props comunes: 16 px y trazo fino, alineado con texto de 13–14 px. */
export const ICONO = { size: 16, strokeWidth: 1.5, "aria-hidden": true } as const;

/** Logo de Windows (Lucide no trae marcas): cuatro ventanas con el trazo de la app. */
export function IconoWindows({ size = 16, strokeWidth = 1.5, ...resto }: LucideProps) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinejoin="round"
      {...resto}
    >
      <path d="M4 5.5 11 4.5v7H4zM13 4.2 20 3v8.5h-7zM4 12.5h7v7L4 18.5zM13 12.5h7V21l-7-1.2z" />
    </svg>
  );
}
