import { useState, type FormEvent } from "react";
import { Aviso } from "../../compartido/componentes/Aviso";
import { Boton } from "../../compartido/componentes/Boton";
import { Campo } from "../../compartido/componentes/Campo";
import { Casilla } from "../../compartido/componentes/Casilla";
import { Modal } from "../../compartido/componentes/Modal";
import { textoDestino } from "../../compartido/destino";
import { ICONO, IconoConectar } from "../../compartido/iconos";

export const PUERTO_PREDETERMINADO = 5950;

export interface DatosConexion {
  host: string;
  puerto: number;
  /** null: usar la contraseña guardada. */
  contrasena: string | null;
  recordar: boolean;
  /** Nombre para la tarjeta; solo se pide para un equipo nuevo. */
  alias: string;
  /** Modo compatibilidad: servidor VNC sin fastvnc-servidor. */
  vnc: boolean;
}

interface Props {
  host: string;
  puerto: number;
  /** Nombre del equipo si ya está guardado; null si es nuevo (entonces se pide uno). */
  nombre: string | null;
  tieneGuardada: boolean;
  /** Modo compatibilidad: la contraseña es la del VNC y puede estar vacía. */
  vnc: boolean;
  conectando: boolean;
  error: string | null;
  alEnviar: (datos: DatosConexion) => void;
  alCerrar: () => void;
}

/** Pide la contraseña (y el nombre, si el equipo es nuevo) justo antes de conectar. */
export function ModalConectar({
  host,
  puerto,
  nombre,
  tieneGuardada,
  vnc,
  conectando,
  error,
  alEnviar,
  alCerrar,
}: Props) {
  const [alias, setAlias] = useState("");
  const [contrasena, setContrasena] = useState("");
  const [recordar, setRecordar] = useState(tieneGuardada);
  // FastVNC siempre exige contraseña; un VNC en modo compatibilidad puede no tener.
  const falta = !vnc && !tieneGuardada && contrasena === "";
  const puedeConectar = !conectando && !falta;

  function enviar(e: FormEvent) {
    e.preventDefault();
    if (!puedeConectar) return;
    alEnviar({
      host,
      puerto,
      contrasena: contrasena === "" ? null : contrasena,
      recordar,
      alias: alias.trim(),
      vnc,
    });
  }

  return (
    <Modal
      titulo={`Conectar a ${nombre ?? textoDestino(host, puerto)}`}
      alCerrar={() => !conectando && alCerrar()}
      acciones={
        <>
          <Boton onClick={alCerrar} disabled={conectando}>
            Cancelar
          </Boton>
          <Boton
            type="submit"
            form="formulario-conectar"
            variante="primario"
            disabled={!puedeConectar}
            cargando={conectando}
          >
            {conectando ? "Conectando…" : "Conectar"}
            {!conectando && <IconoConectar {...ICONO} />}
          </Boton>
        </>
      }
    >
      <form id="formulario-conectar" className="flex flex-col gap-4" onSubmit={enviar}>
        {error && (
          <Aviso tipo="error" titulo="Sin conexión">
            {error}
          </Aviso>
        )}
        {nombre !== null && (
          <span className="font-mono text-sm text-tenue">{textoDestino(host, puerto)}</span>
        )}
        {vnc && (
          <Aviso tipo="advertencia" titulo="Conexión no cifrada">
            Otros equipos de la red podrían ver la imagen y lo que escribas.
          </Aviso>
        )}
        <Campo
          etiqueta={vnc ? "Contraseña VNC" : "Contraseña"}
          type="password"
          value={contrasena}
          onChange={(e) => setContrasena(e.target.value)}
          placeholder={tieneGuardada ? "Guardada en este equipo" : ""}
          autoFocus
          disabled={conectando}
          autoComplete="current-password"
        />
        {nombre === null && (
          <Campo
            etiqueta="Nombre"
            value={alias}
            onChange={(e) => setAlias(e.target.value)}
            maxLength={60}
            disabled={conectando}
          />
        )}
        <Casilla
          etiqueta="Recordar contraseña"
          checked={recordar}
          onChange={(e) => setRecordar(e.target.checked)}
          disabled={conectando}
        />
      </form>
    </Modal>
  );
}
