import { useState } from "react";
import { Boton } from "../../compartido/componentes/Boton";
import { Modal } from "../../compartido/componentes/Modal";

interface Props {
  nombre: string;
  alConfirmar: () => Promise<void>;
  alCerrar: () => void;
}

export function ModalEliminar({ nombre, alConfirmar, alCerrar }: Props) {
  const [eliminando, setEliminando] = useState(false);
  // Mientras se elimina no se puede cerrar ni confirmar otra vez.
  const cerrar = () => !eliminando && alCerrar();

  async function confirmar() {
    if (eliminando) return;
    setEliminando(true);
    try {
      await alConfirmar();
    } finally {
      setEliminando(false);
    }
  }

  return (
    <Modal
      titulo={`¿Eliminar ${nombre}?`}
      alCerrar={cerrar}
      acciones={
        <>
          <Boton onClick={cerrar} disabled={eliminando}>
            Cancelar
          </Boton>
          <Boton variante="peligro" cargando={eliminando} onClick={() => void confirmar()}>
            Eliminar
          </Boton>
        </>
      }
    >
      <p className="text-tenue">
        Se quita de la lista y se borra su contraseña guardada. El servidor no cambia: puedes volver
        a agregarlo con su IP.
      </p>
    </Modal>
  );
}
