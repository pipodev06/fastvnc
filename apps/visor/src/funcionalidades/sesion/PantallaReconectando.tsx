import { Boton } from "../../compartido/componentes/Boton";
import { Giro } from "../../compartido/componentes/Giro";
import { Tarjeta } from "../../compartido/componentes/Superficies";

interface Props {
  destino: string;
  motivo: string;
  intento: number;
  total: number;
  alCancelar: () => void;
}

export function PantallaReconectando({ destino, motivo, intento, total, alCancelar }: Props) {
  return (
    <main className="grid h-full place-items-center p-4">
      <Tarjeta
        className="flex w-[min(440px,92vw)] flex-col items-center gap-3 text-center"
        role="status"
      >
        <Giro className="size-7 border-3 text-primario" />
        <h1 className="text-lg">Reconectando a {destino}</h1>
        <p className="text-tenue">{motivo}</p>
        <p className="text-tenue">
          Intento {intento} de {total}
        </p>
        <Boton onClick={alCancelar}>Cancelar</Boton>
      </Tarjeta>
    </main>
  );
}
