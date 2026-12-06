import { Boton } from "../../compartido/componentes/Boton";
import { Modal } from "../../compartido/componentes/Modal";

interface Props {
  destino: string;
  alAceptar: () => void;
  alCerrar: () => void;
}

/** El puerto respondió como servidor VNC: ofrece conectarse sin FastVNC del otro lado. */
export function ModalCompatibilidad({ destino, alAceptar, alCerrar }: Props) {
  return (
    <Modal
      titulo="Es un servidor VNC"
      alCerrar={alCerrar}
      acciones={
        <>
          <Boton onClick={alCerrar}>Cancelar</Boton>
          <Boton variante="primario" onClick={alAceptar}>
            Conectar sin cifrar
          </Boton>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-sm">
        <p>
          <span className="font-mono">{destino}</span> no tiene fastvnc-servidor: es un servidor
          VNC. El visor puede conectarse en <strong>modo compatibilidad</strong>.
        </p>
        <ul className="list-disc pl-5 text-tenue">
          <li>Sin cifrar: la imagen y lo que escribas viajan en claro por la red.</li>
          <li>Más lento y sin portapapeles compartido.</li>
          <li>Recomendado solo en tu red local.</li>
        </ul>
        <p className="text-tenue">
          Si puedes, instala fastvnc-servidor en ese equipo y conéctate a su puerto (5950).
        </p>
      </div>
    </Modal>
  );
}
