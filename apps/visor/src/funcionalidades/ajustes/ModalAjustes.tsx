import { Boton } from "../../compartido/componentes/Boton";
import { Campo } from "../../compartido/componentes/Campo";
import { Casilla } from "../../compartido/componentes/Casilla";
import { Modal } from "../../compartido/componentes/Modal";
import { Selector } from "../../compartido/componentes/Selector";
import { FUENTES, TAMANOS, usePreferencias } from "../../compartido/preferencias";
import { SelectorAcento } from "./SelectorAcento";
import { OPCIONES_CALIDAD } from "../sesion/calidad";

export function ModalAjustes({ alCerrar }: { alCerrar: () => void }) {
  const [prefs, cambiar] = usePreferencias();
  return (
    <Modal titulo="Ajustes" alCerrar={alCerrar} acciones={<Boton onClick={alCerrar}>Cerrar</Boton>}>
      <Selector
        etiqueta="Tema"
        valor={prefs.tema}
        opciones={[
          { valor: "sistema", texto: "Sistema" },
          { valor: "claro", texto: "Claro" },
          { valor: "oscuro", texto: "Oscuro" },
        ]}
        alCambiar={(tema) => cambiar({ tema })}
      />
      <SelectorAcento valor={prefs.acento} alCambiar={(acento) => cambiar({ acento })} />
      <Selector
        etiqueta="Tipografía"
        valor={prefs.fuente}
        opciones={FUENTES.map((f) => ({ valor: f.valor, texto: f.texto }))}
        alCambiar={(fuente) => cambiar({ fuente })}
      />
      <Selector
        etiqueta="Tamaño"
        valor={prefs.tamano}
        opciones={TAMANOS.map((t) => ({ valor: t.valor, texto: t.texto }))}
        alCambiar={(tamano) => cambiar({ tamano })}
      />
      <Selector
        etiqueta="Tecla Windows, Alt+Tab y Alt+F4"
        valor={prefs.captura}
        opciones={[
          { valor: "completa", texto: "Solo en pantalla completa" },
          { valor: "siempre", texto: "Siempre" },
        ]}
        ayuda="Cuando se capturan, esos atajos actúan en el equipo remoto y no en este Windows."
        alCambiar={(captura) => cambiar({ captura })}
      />
      <Selector
        etiqueta="Calidad al conectar"
        valor={prefs.calidad}
        opciones={OPCIONES_CALIDAD.map((o) => ({ valor: o.nivel, texto: o.texto }))}
        ayuda="Se puede cambiar durante la sesión desde el menú Calidad."
        alCambiar={(calidad) => cambiar({ calidad })}
      />
      <Casilla
        etiqueta="Compartir portapapeles"
        checked={prefs.portapapeles}
        onChange={(e) => cambiar({ portapapeles: e.target.checked })}
      />
      <Campo
        etiqueta="Redes para Buscar VNC"
        mono
        value={prefs.redesVnc}
        onChange={(e) => cambiar({ redesVnc: e.target.value })}
        placeholder="Automático: tus redes locales"
        spellCheck={false}
      />
      <Campo
        etiqueta="Puertos para Buscar VNC"
        mono
        value={prefs.puertosVnc}
        onChange={(e) => cambiar({ puertosVnc: e.target.value })}
        placeholder="5900-5920"
        spellCheck={false}
      />
    </Modal>
  );
}
