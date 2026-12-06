import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./compartido/estilos/app.css";
import { App } from "./App";
import { ProveedorNotificaciones } from "./compartido/notificaciones";
import { compartirPortapapeles } from "./compartido/ipc";
import { aplicarApariencia, leerPreferencias } from "./compartido/preferencias";

const preferencias = leerPreferencias();
aplicarApariencia(preferencias);
// El backend empieza con el portapapeles compartido: se alinea con la preferencia guardada.
void compartirPortapapeles(preferencias.portapapeles).catch(() => undefined);

const raiz = document.getElementById("raiz");
if (raiz) {
  createRoot(raiz).render(
    <StrictMode>
      <ProveedorNotificaciones>
        <App />
      </ProveedorNotificaciones>
    </StrictMode>,
  );
}
