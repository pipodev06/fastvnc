import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Channel } from "@tauri-apps/api/core";
import type { SesionEnCurso } from "../../App";
import { Aviso } from "../../compartido/componentes/Aviso";
import { Boton } from "../../compartido/componentes/Boton";
import { claseEntrada } from "../../compartido/componentes/Campo";
import { Giro } from "../../compartido/componentes/Giro";
import { EstadoCentrado, TituloSeccion } from "../../compartido/componentes/Superficies";
import logo from "../../compartido/marca/logo.svg";
import { cn } from "../../compartido/cn";
import { ICONO, IconoAgregar, IconoAjustes, IconoConectar } from "../../compartido/iconos";
import {
  buscarVnc,
  confirmarHuella,
  conectar,
  detenerBusqueda,
  equiposEnRed,
  esErrorVisor,
  listarEquipos,
  mensajeDeError,
  olvidarEquipo,
  renombrarEquipo,
  encenderEquipo,
  fijarMac,
  sondear,
  type EquipoEnRed,
  type EquipoGuardado,
  type EventoSesion,
  type VncEnRed,
} from "../../compartido/ipc";
import { leerPreferencias } from "../../compartido/preferencias";
import { textoDestino } from "../../compartido/destino";
import { useNotificar } from "../../compartido/notificaciones";
import { ModalAjustes } from "../ajustes/ModalAjustes";
import { ModalConectar, PUERTO_PREDETERMINADO, type DatosConexion } from "./ModalConectar";
import { ModalCompatibilidad } from "./ModalCompatibilidad";
import { ModalEliminar } from "./ModalEliminar";
import { ModalHuella, type ErrorHuella } from "./ModalesHuella";
import { ModalEditarEquipo } from "./ModalEditarEquipo";
import { SeccionEnRed } from "./SeccionEnRed";
import { COLUMNAS, FilaEquipo, claseLista, nombreDe, type Disponibilidad } from "./FilaEquipo";

/**
 * Último barrido de VNC. Vive fuera del componente: la pantalla de inicio se desmonta al
 * abrir una sesión y, al volver, la lista sigue ahí sin barrer la red otra vez.
 */
let ultimoBarridoVnc: VncEnRed[] | null = null;

/**
 * Últimos servidores FastVNC anunciados, por el mismo motivo. Al volver de una sesión la
 * búsqueda mDNS arranca de cero y tarda unos segundos en oírlos de nuevo.
 */
let ultimosEnRed: EquipoEnRed[] | null = null;
/** Mientras la búsqueda recién empieza, una lista vacía no borra la anterior. */
const GRACIA_BUSQUEDA_MS = 8000;

/** Cada cuánto se comprueba si los equipos responden (conexión TCP al puerto). */
const INTERVALO_SONDEO_MS = 15000;
/** Tras enviar Wake-on-LAN: cada cuánto se comprueba y cuánto se espera como máximo. */
const INTERVALO_ENCENDIDO_MS = 4000;
const ESPERA_ENCENDIDO_MS = 120_000;
/** Cada cuánto se leen los servidores anunciados en la LAN (la búsqueda mDNS es continua). */
const INTERVALO_RED_MS = 3000;

interface Props {
  /** La pantalla de Inicio está a la vista (no hay una sesión en primer plano). */
  activa: boolean;
  /** Destinos ("host:puerto") con una sesión abierta o reconectándose. */
  abiertos: string[];
  alConectar: (sesion: SesionEnCurso) => void;
}

/** Destino al que se va a conectar y lo que hace falta pedir en el modal. */
interface Destino {
  host: string;
  puerto: number;
  /** Nombre si el equipo ya está guardado; null si es nuevo. */
  nombre: string | null;
  tieneGuardada: boolean;
  /** Modo compatibilidad (servidor VNC sin fastvnc-servidor). */
  vnc: boolean;
}

const clave = (host: string, puerto: number) => `${host.toLowerCase()}:${puerto}`;

export function PantallaInicio({ activa, abiertos, alConectar }: Props) {
  const notificar = useNotificar();
  const abiertosClave = abiertos.map((d) => d.toLowerCase()).join("|");
  const estaAbierto = (h: string, p: number) =>
    abiertosClave.split("|").includes(textoDestino(h, p).toLowerCase());
  const [equipos, setEquipos] = useState<EquipoGuardado[] | null>(null);
  const [errorLista, setErrorLista] = useState<string | null>(null);
  const [disponibles, setDisponibles] = useState<Record<string, Disponibilidad>>({});
  const [host, setHost] = useState("");
  const [puerto, setPuerto] = useState(String(PUERTO_PREDETERMINADO));
  const [modal, setModal] = useState<Destino | null>(null);
  // Clave del equipo que se está conectando (para el indicador de su tarjeta).
  const [conectando, setConectando] = useState<string | null>(null);
  const [errorConexion, setErrorConexion] = useState<string | null>(null);
  const [huella, setHuella] = useState<{ error: ErrorHuella; datos: DatosConexion } | null>(null);
  const [renombrando, setRenombrando] = useState<EquipoGuardado | null>(null);
  // Equipos a los que se envió Wake-on-LAN: clave → momento límite de espera.
  const [encendiendo, setEncendiendo] = useState<Record<string, number>>({});
  const [eliminando, setEliminando] = useState<EquipoGuardado | null>(null);
  const [ajustes, setAjustes] = useState(false);
  // Puerto que respondió como VNC: se ofrece el modo compatibilidad.
  const [ofrecerVnc, setOfrecerVnc] = useState<Destino | null>(null);
  const [enRed, setEnRed] = useState<EquipoEnRed[] | null>(ultimosEnRed);
  const [errorRed, setErrorRed] = useState<string | null>(null);
  // Barrido de VNC sin FastVNC: solo al pulsar "Buscar VNC". null: aún no se buscó.
  const [vncEnRed, setVncEnRed] = useState<VncEnRed[] | null>(ultimoBarridoVnc);
  const [buscandoVnc, setBuscandoVnc] = useState(false);
  const [errorVnc, setErrorVnc] = useState<string | null>(null);

  const cargar = useCallback(async () => {
    try {
      setEquipos(await listarEquipos());
      setErrorLista(null);
    } catch (e) {
      setEquipos([]);
      setErrorLista(mensajeDeError(e));
    }
  }, []);

  // Inicio sigue montada con las sesiones abiertas: la lista se vuelve a leer al volver a
  // ella y cuando se abre o cierra una sesión (el visor guarda el equipo al conectar).
  useEffect(() => {
    if (activa) void cargar();
  }, [cargar, activa, abiertosClave]);

  // Disponibilidad real: conexión TCP al puerto de cada equipo, sin TLS ni contraseña.
  useEffect(() => {
    if (!equipos?.length) return;
    let vigente = true;
    const comprobar = () => {
      for (const e of equipos) {
        void sondear(e.host, e.puerto).then((ms) => {
          if (vigente) setDisponibles((d) => ({ ...d, [clave(e.host, e.puerto)]: ms }));
        });
      }
    };
    comprobar();
    const t = window.setInterval(comprobar, INTERVALO_SONDEO_MS);
    return () => {
      vigente = false;
      window.clearInterval(t);
    };
  }, [equipos]);

  // Wake-on-LAN: mientras se espera, se comprueba más seguido; avisa al responder o al rendirse.
  useEffect(() => {
    const claves = Object.keys(encendiendo);
    if (!claves.length) return;
    let vigente = true;
    const comprobar = () => {
      for (const k of claves) {
        const e = equipos?.find((x) => clave(x.host, x.puerto) === k);
        if (!e) continue;
        void sondear(e.host, e.puerto).then((ms) => {
          if (!vigente) return;
          setDisponibles((d) => ({ ...d, [k]: ms }));
          if (ms !== null) {
            setEncendiendo(({ [k]: _, ...resto }) => resto);
            notificar({ tipo: "exito", titulo: `${nombreDe(e)} está encendido` });
          } else if (Date.now() > (encendiendo[k] ?? 0)) {
            setEncendiendo(({ [k]: _, ...resto }) => resto);
            notificar({
              tipo: "advertencia",
              titulo: `${nombreDe(e)} no respondió`,
              texto:
                "Revisa que tenga Wake-on-LAN activo en la BIOS y en su tarjeta de red, y que esté en tu misma red.",
            });
          }
        });
      }
    };
    const t = window.setInterval(comprobar, INTERVALO_ENCENDIDO_MS);
    return () => {
      vigente = false;
      window.clearInterval(t);
    };
  }, [encendiendo, equipos, notificar]);

  async function encender(e: EquipoGuardado) {
    try {
      await encenderEquipo(e.host, e.puerto);
      setEncendiendo((m) => ({
        ...m,
        [clave(e.host, e.puerto)]: Date.now() + ESPERA_ENCENDIDO_MS,
      }));
      notificar({ tipo: "exito", titulo: `Paquete de encendido enviado a ${nombreDe(e)}` });
    } catch (err) {
      notificar({ tipo: "error", titulo: "No se pudo encender", texto: mensajeDeError(err) });
    }
  }

  // Servidores anunciados en la LAN; la búsqueda se detiene al salir de esta pantalla.
  useEffect(() => {
    let vigente = true;
    const inicio = Date.now();
    const leer = () =>
      equiposEnRed().then(
        (lista) => {
          if (!vigente) return;
          const recienEmpieza = Date.now() - inicio < GRACIA_BUSQUEDA_MS;
          if (lista.length === 0 && recienEmpieza && ultimosEnRed?.length) return;
          ultimosEnRed = lista;
          setEnRed(lista);
          setErrorRed(null);
        },
        (e) => {
          if (vigente) setErrorRed(mensajeDeError(e));
        },
      );
    void leer();
    const t = window.setInterval(() => void leer(), INTERVALO_RED_MS);
    return () => {
      vigente = false;
      window.clearInterval(t);
      void detenerBusqueda();
    };
  }, []);

  const clavesEnRed = new Set((enRed ?? []).map((e) => clave(e.host, e.puerto)));
  const clavesGuardadas = new Set((equipos ?? []).map((e) => clave(e.host, e.puerto)));
  const nuevosEnRed = enRed?.filter((e) => !clavesGuardadas.has(clave(e.host, e.puerto))) ?? null;
  const nuevosVnc =
    vncEnRed?.filter(
      (v) =>
        !clavesGuardadas.has(clave(v.host, v.puerto)) && !clavesEnRed.has(clave(v.host, v.puerto)),
    ) ?? null;

  async function barrerVnc() {
    setBuscandoVnc(true);
    setErrorVnc(null);
    try {
      const { redesVnc, puertosVnc } = leerPreferencias();
      const lista = await buscarVnc(redesVnc, puertosVnc);
      ultimoBarridoVnc = lista;
      setVncEnRed(lista);
    } catch (e) {
      setErrorVnc(mensajeDeError(e));
    } finally {
      setBuscandoVnc(false);
    }
  }

  /** Sin contraseña conecta directo; con contraseña la pide primero. */
  function conectarVnc(v: VncEnRed) {
    if (estaAbierto(v.host, v.puerto)) return;
    setErrorConexion(null);
    if (v.seguridad === "con_contrasena") {
      setModal({ ...destinoDe(v.host, v.puerto), vnc: true });
      return;
    }
    void intentar({
      host: v.host,
      puerto: v.puerto,
      contrasena: null,
      recordar: false,
      alias: "",
      vnc: true,
    });
  }

  const puertoNumero = Number(puerto);
  const puertoValido = Number.isInteger(puertoNumero) && puertoNumero > 0 && puertoNumero < 65536;
  const destinoValido = host.trim() !== "" && puertoValido;

  function destinoDe(h: string, p: number): Destino {
    const e = equipos?.find((x) => clave(x.host, x.puerto) === clave(h, p));
    return {
      host: e?.host ?? h,
      puerto: p,
      nombre: e ? nombreDe(e) : null,
      tieneGuardada: e?.contrasena_guardada ?? false,
      vnc: e?.vnc ?? false,
    };
  }

  async function intentar(d: DatosConexion) {
    setConectando(clave(d.host, d.puerto));
    setErrorConexion(null);
    // Los canales se crean antes de conectar: el primer frame puede llegar enseguida.
    const canalVideo = new Channel<ArrayBuffer>();
    const canalEventos = new Channel<EventoSesion>();
    try {
      const info = await conectar(
        d.host,
        d.puerto,
        d.contrasena,
        d.recordar,
        d.vnc,
        canalVideo,
        canalEventos,
      );
      if (d.alias) await renombrarEquipo(d.host, d.puerto, d.alias).catch(() => undefined);
      setModal(null);
      alConectar({ info, destino: textoDestino(d.host, d.puerto), canalVideo, canalEventos });
    } catch (e) {
      if (esErrorVisor(e) && (e.tipo === "huella_desconocida" || e.tipo === "huella_cambiada")) {
        setHuella({ error: e, datos: d });
        return;
      }
      if (esErrorVisor(e) && e.tipo === "es_vnc") {
        setModal(null);
        setOfrecerVnc(destinoDe(d.host, d.puerto));
        return;
      }
      setErrorConexion(mensajeDeError(e));
      if (esErrorVisor(e) && e.tipo === "contrasena_rechazada") {
        // El visor ya borró la contraseña guardada: el modal debe pedirla sí o sí.
        void cargar();
        setModal({ ...(modal ?? destinoDe(d.host, d.puerto)), tieneGuardada: false, vnc: d.vnc });
      } else {
        // Si se conectó con la contraseña guardada, se abre el modal para mostrar el error.
        setModal((m) => m ?? { ...destinoDe(d.host, d.puerto), vnc: d.vnc });
      }
    } finally {
      setConectando(null);
    }
  }

  /** Con contraseña guardada conecta directo; si no, la pide (y el nombre, si es nuevo). */
  function iniciarConexion(h: string, p: number) {
    if (estaAbierto(h, p)) return;
    setErrorConexion(null);
    const destino = destinoDe(h, p);
    // Un VNC puede no tener contraseña: se intenta directo y, si la pide, se abre el modal.
    if (destino.tieneGuardada || destino.vnc) {
      void intentar({
        host: destino.host,
        puerto: p,
        contrasena: null,
        recordar: true,
        alias: "",
        vnc: destino.vnc,
      });
    } else {
      setModal(destino);
    }
  }

  function enviarBarra(e: FormEvent) {
    e.preventDefault();
    if (destinoValido && conectando === null) iniciarConexion(host.trim(), puertoNumero);
  }

  async function aceptarHuella(valor: string, d: DatosConexion) {
    try {
      await confirmarHuella(d.host, d.puerto, valor);
      setHuella(null);
      await intentar(d);
    } catch (e) {
      setHuella(null);
      setErrorConexion(mensajeDeError(e));
      // Sin modal abierto (conexión desde una tarjeta) el error no se vería.
      setModal((m) => m ?? destinoDe(d.host, d.puerto));
    }
  }

  async function eliminar(e: EquipoGuardado) {
    try {
      await olvidarEquipo(e.host, e.puerto);
      notificar({ tipo: "exito", titulo: `${nombreDe(e)} eliminado` });
    } catch (err) {
      notificar({
        tipo: "error",
        titulo: "No se pudo eliminar el equipo",
        texto: mensajeDeError(err),
      });
    }
    setEliminando(null);
    await cargar();
  }

  const enLinea = equipos?.filter(
    (e) => typeof disponibles[clave(e.host, e.puerto)] === "number",
  ).length;

  return (
    <div className="flex min-h-full flex-col">
      <header className="sticky top-0 z-5 border-b border-borde bg-superficie">
        <div className="mx-auto flex w-[min(100%-2rem,96vw)] flex-wrap items-center gap-x-6 gap-y-2 py-2.5">
          <div className="flex items-center gap-2.5">
            <img src={logo} alt="" className="size-7" />
            <span className="text-md font-semibold tracking-tight">FastVNC</span>
          </div>
          <form
            className="ml-auto flex items-center gap-2"
            onSubmit={enviarBarra}
            aria-label="Conectar a un equipo"
          >
            <input
              className={cn(claseEntrada, "cifra w-56 placeholder:font-sans lg:w-72")}
              value={host}
              onChange={(e) => setHost(e.target.value)}
              placeholder="IP del equipo"
              aria-label="IP del equipo"
              spellCheck={false}
              autoFocus
            />
            <input
              className={cn(claseEntrada, "cifra w-20")}
              value={puerto}
              onChange={(e) => setPuerto(e.target.value.replace(/\D/g, ""))}
              aria-label="Puerto"
              title="Puerto"
              inputMode="numeric"
              maxLength={5}
            />
            <Boton
              type="submit"
              variante="primario"
              className="h-8.5"
              disabled={
                !destinoValido || conectando !== null || estaAbierto(host.trim(), puertoNumero)
              }
              title={
                destinoValido && estaAbierto(host.trim(), puertoNumero)
                  ? "Ya hay una sesión abierta con este equipo"
                  : undefined
              }
            >
              Conectar
              <IconoConectar {...ICONO} />
            </Boton>
            <Boton
              variante="fantasma"
              className="h-8.5 w-8.5 px-0"
              onClick={() => setAjustes(true)}
              title="Ajustes"
              aria-label="Ajustes"
            >
              <IconoAjustes {...ICONO} size={17} />
            </Boton>
          </form>
        </div>
      </header>

      <main className="mx-auto flex w-[min(100%-2rem,96vw)] flex-col gap-8 py-6">
        {errorLista && <Aviso tipo="error">{errorLista}</Aviso>}

        <section className="flex flex-col gap-2.5" aria-label="Equipos">
          <TituloSeccion
            titulo="Equipos"
            detalle={equipos?.length ? `${equipos.length} · ${enLinea} en línea` : undefined}
          />
          {equipos === null ? (
            <EstadoCentrado>
              <Giro />
              Cargando…
            </EstadoCentrado>
          ) : equipos.length === 0 ? (
            <div className={claseLista}>
              <EstadoCentrado className="py-12">
                <IconoAgregar {...ICONO} size={32} strokeWidth={1.25} />
                <h3 className="text-md font-semibold text-texto">Aún no hay equipos</h3>
                <p className="text-sm">
                  Escribe arriba la IP de un equipo con fastvnc-servidor y pulsa Conectar, o elige
                  uno de los que aparecen en la red.
                </p>
              </EstadoCentrado>
            </div>
          ) : (
            <div className={claseLista}>
              <div
                className={cn(
                  COLUMNAS,
                  "border-b border-borde bg-fondo/50 px-4 py-1.5 text-2xs font-medium tracking-wider text-tenue uppercase",
                )}
                aria-hidden
              >
                <span />
                <span className="text-center">Nombre</span>
                <span className="text-center">Destino</span>
                <span className="text-center">Tipo</span>
                <span className="text-center">Latencia</span>
                <span className="text-center">Etiquetas</span>
                <span className="hidden text-center lg:block">Último uso</span>
                <span className="text-center">Acciones</span>
              </div>
              <ul>
                {equipos.map((e) => {
                  const k = clave(e.host, e.puerto);
                  return (
                    <FilaEquipo
                      key={k}
                      equipo={e}
                      disponibilidad={disponibles[k]}
                      enRed={clavesEnRed.has(k)}
                      ocupado={conectando !== null}
                      abierta={estaAbierto(e.host, e.puerto)}
                      conectando={conectando === k && modal === null}
                      alConectar={() => iniciarConexion(e.host, e.puerto)}
                      encendiendo={k in encendiendo}
                      alEncender={() => void encender(e)}
                      alRenombrar={() => setRenombrando(e)}
                      alEliminar={() => setEliminando(e)}
                    />
                  );
                })}
              </ul>
            </div>
          )}
        </section>

        <SeccionEnRed
          equipos={nuevosEnRed}
          error={errorRed}
          ocupado={conectando !== null}
          abierto={estaAbierto}
          alConectar={(e: EquipoEnRed) => iniciarConexion(e.host, e.puerto)}
          vnc={nuevosVnc}
          buscandoVnc={buscandoVnc}
          errorVnc={errorVnc}
          alBuscarVnc={() => void barrerVnc()}
          alConectarVnc={conectarVnc}
        />
      </main>

      {modal !== null && huella === null && (
        <ModalConectar
          host={modal.host}
          puerto={modal.puerto}
          nombre={modal.nombre}
          tieneGuardada={modal.tieneGuardada}
          vnc={modal.vnc}
          conectando={conectando !== null}
          error={errorConexion}
          alEnviar={(d) => void intentar(d)}
          alCerrar={() => setModal(null)}
        />
      )}
      {ofrecerVnc && (
        <ModalCompatibilidad
          destino={textoDestino(ofrecerVnc.host, ofrecerVnc.puerto)}
          alAceptar={() => {
            const d = ofrecerVnc;
            setOfrecerVnc(null);
            // Primero sin contraseña; si el VNC la pide, se abre el modal con el aviso.
            void intentar({
              host: d.host,
              puerto: d.puerto,
              contrasena: null,
              recordar: false,
              alias: "",
              vnc: true,
            });
          }}
          alCerrar={() => setOfrecerVnc(null)}
        />
      )}
      {huella && (
        <ModalHuella
          error={huella.error}
          destino={textoDestino(huella.datos.host, huella.datos.puerto)}
          alAceptar={(v) => void aceptarHuella(v, huella.datos)}
          alCerrar={() => setHuella(null)}
        />
      )}
      {renombrando && (
        <ModalEditarEquipo
          alias={renombrando.alias ?? ""}
          sugerido={renombrando.nombre || renombrando.host}
          mac={renombrando.mac ?? ""}
          alGuardar={async (alias, mac) => {
            const { host: h, puerto: p } = renombrando;
            await renombrarEquipo(h, p, alias).catch((e) => {
              throw mensajeDeError(e);
            });
            await fijarMac(h, p, mac).catch((e) => {
              throw mensajeDeError(e);
            });
            setRenombrando(null);
            notificar({ tipo: "exito", titulo: "Equipo guardado" });
            await cargar();
          }}
          alCerrar={() => setRenombrando(null)}
        />
      )}
      {eliminando && (
        <ModalEliminar
          nombre={nombreDe(eliminando)}
          alConfirmar={() => eliminar(eliminando)}
          alCerrar={() => setEliminando(null)}
        />
      )}
      {ajustes && <ModalAjustes alCerrar={() => setAjustes(false)} />}
    </div>
  );
}
