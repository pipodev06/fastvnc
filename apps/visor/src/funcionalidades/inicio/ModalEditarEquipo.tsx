import { useState, type FormEvent } from "react";
import { Aviso } from "../../compartido/componentes/Aviso";
import { Boton } from "../../compartido/componentes/Boton";
import { Campo } from "../../compartido/componentes/Campo";
import { Modal } from "../../compartido/componentes/Modal";

interface Props {
  alias: string;
  sugerido: string;
  mac: string;
  alGuardar: (alias: string, mac: string) => Promise<void>;
  alCerrar: () => void;
}

/** Nombre y MAC de Wake-on-LAN de un equipo guardado. */
export function ModalEditarEquipo({
  alias: aliasInicial,
  sugerido,
  mac: macInicial,
  alGuardar,
  alCerrar,
}: Props) {
  const [alias, setAlias] = useState(aliasInicial);
  const [mac, setMac] = useState(macInicial);
  const [guardando, setGuardando] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function enviar(e: FormEvent) {
    e.preventDefault();
    setGuardando(true);
    try {
      await alGuardar(alias, mac);
    } catch (err) {
      setError(String(err));
      setGuardando(false);
    }
  }

  return (
    <Modal
      titulo="Editar equipo"
      alCerrar={alCerrar}
      acciones={
        <>
          <Boton onClick={alCerrar}>Cancelar</Boton>
          <Boton
            type="submit"
            form="formulario-editar-equipo"
            variante="primario"
            cargando={guardando}
          >
            Guardar
          </Boton>
        </>
      }
    >
      <form id="formulario-editar-equipo" className="flex flex-col gap-4" onSubmit={enviar}>
        {error && <Aviso tipo="error">{error}</Aviso>}
        <div className="flex flex-col gap-1">
          <Campo
            etiqueta="Nombre"
            value={alias}
            onChange={(e) => setAlias(e.target.value)}
            maxLength={60}
            autoFocus
          />
          <span className="text-sm text-tenue">Si lo dejas vacío se utiliza “{sugerido}”.</span>
        </div>
        <div className="flex flex-col gap-1">
          <Campo
            etiqueta="MAC para encender"
            mono
            value={mac}
            onChange={(e) => setMac(e.target.value)}
            maxLength={17}
            spellCheck={false}
          />
          <span className="text-sm text-tenue">
            Se detecta sola al conectarte a un escritorio Windows o Linux de tu red. El equipo debe
            tener Wake-on-LAN activo en la BIOS y en su tarjeta de red. No sirve para una VM.
          </span>
        </div>
      </form>
    </Modal>
  );
}
