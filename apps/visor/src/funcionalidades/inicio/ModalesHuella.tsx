import { useState } from "react";
import { Aviso } from "../../compartido/componentes/Aviso";
import { Boton } from "../../compartido/componentes/Boton";
import { claseEtiqueta } from "../../compartido/componentes/Campo";
import { Huella } from "../../compartido/componentes/Superficies";
import { Modal } from "../../compartido/componentes/Modal";
import type { ErrorVisor } from "../../compartido/ipc";

export type ErrorHuella = Extract<ErrorVisor, { tipo: "huella_desconocida" | "huella_cambiada" }>;

interface Props {
  error: ErrorHuella;
  destino: string;
  alAceptar: (huella: string) => void;
  alCerrar: () => void;
}

/** Confirmar un servidor nuevo o avisar que su huella cambió. */
export function ModalHuella({ error, destino, alAceptar, alCerrar }: Props) {
  const [verificada, setVerificada] = useState(false);
  if (error.tipo === "huella_desconocida") {
    return (
      <Modal
        titulo="Confirmar servidor nuevo"
        alCerrar={alCerrar}
        acciones={
          <>
            <Boton onClick={alCerrar}>Cancelar</Boton>
            <Boton variante="primario" onClick={() => alAceptar(error.huella)}>
              Confirmar y conectar
            </Boton>
          </>
        }
      >
        <p className="text-tenue">
          Es la primera vez que te conectas a <strong>{destino}</strong>. Verifica que esta huella
          coincida con la que muestra <code>fastvnc-servidor huella</code> en el equipo. Aún no se
          envió la contraseña.
        </p>
        <Huella>{error.huella}</Huella>
      </Modal>
    );
  }
  return (
    <Modal
      titulo="La huella del servidor cambió"
      alCerrar={alCerrar}
      acciones={
        <>
          <Boton onClick={alCerrar}>Cancelar</Boton>
          <Boton
            variante="peligro"
            disabled={!verificada}
            onClick={() => alAceptar(error.recibida)}
          >
            Reemplazar huella y conectar
          </Boton>
        </>
      }
    >
      <Aviso tipo="error" titulo="Huella distinta">
        Otro equipo podría estar suplantando al servidor. No se envió la contraseña.
      </Aviso>
      <div>
        <div className={claseEtiqueta}>Guardada</div>
        <Huella>{error.esperada}</Huella>
      </div>
      <div>
        <div className={claseEtiqueta}>Recibida</div>
        <Huella>{error.recibida}</Huella>
      </div>
      <p className="text-tenue">
        Si reinstalaste el servidor o regeneraste su certificado, ejecuta{" "}
        <code>fastvnc-servidor huella</code> en el equipo y comprueba que coincida con la huella
        recibida antes de reemplazarla.
      </p>
      <label className="flex items-center gap-2">
        <input
          type="checkbox"
          className="size-4 accent-primario"
          checked={verificada}
          onChange={(e) => setVerificada(e.target.checked)}
        />
        Verifiqué en el equipo que la huella recibida es la correcta
      </label>
    </Modal>
  );
}
