//! Explorar las carpetas del equipo remoto y traer archivos a este PC (ADR-030).
//!
//! Las descargas van en cola, de una en una, a `Descargas\FastVNC`. Solo se acepta un
//! archivo que el visor haya pedido: el servidor no puede dejar archivos por su cuenta.

use crate::sesion::{Comando, EstadoArchivo, EventoSesion, evento_archivo};
use fastvnc_cliente::archivos::{EventoRecepcion, Receptor, carpeta_destino};
use fastvnc_protocolo::{ArchivoCancelar, ContenidoCarpeta, ListarCarpeta, Mensaje, PedirArchivo};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tokio::sync::{mpsc, oneshot};

/// Ids de descarga: la mitad alta, para no chocar con los envíos (que empiezan en 1).
const ID_BASE: u32 = 0x8000_0000;
const ESPERA_LISTADO: Duration = Duration::from_secs(15);

pub fn es_descarga(id: u32) -> bool {
    id >= ID_BASE
}

struct Activa {
    id: u32,
    nombre: String,
    tamano: u64,
    ultimo_aviso: Instant,
    fin: Option<oneshot::Sender<()>>,
}

struct Compartido {
    receptor: Receptor,
    activa: Option<Activa>,
    cancelados: HashSet<u32>,
}

#[derive(Clone)]
pub struct Descargas {
    cola: mpsc::UnboundedSender<(u32, String)>,
    compartido: Arc<Mutex<Compartido>>,
    siguiente: Arc<AtomicU32>,
    listados: Arc<Mutex<HashMap<u32, oneshot::Sender<ContenidoCarpeta>>>>,
    comandos: mpsc::Sender<Comando>,
    eventos: Channel<EventoSesion>,
}

/// Nombre a mostrar de una ruta remota (Windows o Linux).
fn nombre_de(ruta: &str) -> String {
    ruta.rsplit(['/', '\\'])
        .find(|p| !p.is_empty())
        .unwrap_or(ruta)
        .to_string()
}

impl Descargas {
    /// Crea la cola y devuelve también su tarea, que la sesión aborta al cerrar.
    pub fn iniciar(
        comandos: mpsc::Sender<Comando>,
        eventos: Channel<EventoSesion>,
    ) -> (Self, tauri::async_runtime::JoinHandle<()>) {
        let (cola, rx_cola) = mpsc::unbounded_channel();
        let descargas = Self {
            cola,
            compartido: Arc::new(Mutex::new(Compartido {
                receptor: Receptor::nuevo(carpeta_destino(), u64::MAX).solo_pedidos(),
                activa: None,
                cancelados: HashSet::new(),
            })),
            siguiente: Arc::new(AtomicU32::new(ID_BASE)),
            listados: Arc::new(Mutex::new(HashMap::new())),
            comandos,
            eventos,
        };
        let tarea = tauri::async_runtime::spawn(descargas.clone().trabajar(rx_cola));
        (descargas, tarea)
    }

    fn avisar(
        &self,
        id: u32,
        nombre: &str,
        tamano: u64,
        confirmado: u64,
        estado: EstadoArchivo,
        detalle: String,
    ) {
        let _ = self.eventos.send(evento_archivo(
            id, nombre, tamano, confirmado, estado, detalle, true,
        ));
    }

    /// Contenido de una carpeta remota (ruta vacía: carpetas de inicio).
    pub async fn listar(&self, ruta: String) -> Result<ContenidoCarpeta, String> {
        let id = self.siguiente.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut l) = self.listados.lock() {
            l.insert(id, tx);
        }
        self.comandos
            .send(Comando::Mensaje(Mensaje::ListarCarpeta(ListarCarpeta {
                id,
                ruta,
            })))
            .await
            .map_err(|_| "La sesión terminó.".to_string())?;
        let resultado = tokio::time::timeout(ESPERA_LISTADO, rx).await;
        if let Ok(mut l) = self.listados.lock() {
            l.remove(&id);
        }
        match resultado {
            Ok(Ok(c)) => Ok(c),
            _ => Err("El equipo remoto no respondió.".into()),
        }
    }

    pub fn traer(&self, rutas: Vec<String>) -> Result<(), String> {
        for ruta in rutas {
            let id = self.siguiente.fetch_add(1, Ordering::Relaxed);
            self.avisar(
                id,
                &nombre_de(&ruta),
                0,
                0,
                EstadoArchivo::EnCola,
                String::new(),
            );
            self.cola
                .send((id, ruta))
                .map_err(|_| "La sesión terminó.".to_string())?;
        }
        Ok(())
    }

    pub fn cancelar(&self, id: u32) {
        let Ok(mut c) = self.compartido.lock() else {
            return;
        };
        match c.activa.take() {
            Some(mut a) if a.id == id => {
                c.receptor.cancelar(id);
                if let Some(fin) = a.fin.take() {
                    let _ = fin.send(());
                }
                let _ = self
                    .comandos
                    .try_send(Comando::Mensaje(Mensaje::ArchivoCancelar(
                        ArchivoCancelar { id },
                    )));
                self.avisar(
                    id,
                    &a.nombre,
                    a.tamano,
                    0,
                    EstadoArchivo::Cancelado,
                    String::new(),
                );
            }
            otra => {
                c.activa = otra;
                c.cancelados.insert(id);
            }
        }
    }

    async fn trabajar(self, mut cola: mpsc::UnboundedReceiver<(u32, String)>) {
        while let Some((id, ruta)) = cola.recv().await {
            let nombre = nombre_de(&ruta);
            let (tx_fin, rx_fin) = oneshot::channel();
            {
                let Ok(mut c) = self.compartido.lock() else {
                    return;
                };
                if c.cancelados.remove(&id) {
                    drop(c);
                    self.avisar(id, &nombre, 0, 0, EstadoArchivo::Cancelado, String::new());
                    continue;
                }
                c.receptor.esperar(id);
                c.activa = Some(Activa {
                    id,
                    nombre: nombre.clone(),
                    tamano: 0,
                    ultimo_aviso: Instant::now(),
                    fin: Some(tx_fin),
                });
            }
            self.avisar(id, &nombre, 0, 0, EstadoArchivo::Enviando, String::new());
            if self
                .comandos
                .send(Comando::Mensaje(Mensaje::PedirArchivo(PedirArchivo {
                    id,
                    ruta,
                })))
                .await
                .is_err()
            {
                return;
            }
            // Termina al guardarse, fallar o cancelarse (lo avisa `atender` o `cancelar`).
            let _ = rx_fin.await;
        }
    }

    /// Mensajes del servidor sobre listados y descargas. Devuelve el mensaje si no era suyo.
    pub async fn atender(&self, m: Mensaje) -> Option<Mensaje> {
        match m {
            Mensaje::ContenidoCarpeta(c) => {
                if let Some(tx) = self.listados.lock().ok().and_then(|mut l| l.remove(&c.id)) {
                    let _ = tx.send(c);
                }
                None
            }
            // Error del servidor antes de empezar (no existe, es carpeta, muy grande…).
            Mensaje::ArchivoResultado(r) if es_descarga(r.id) => {
                if !r.correcto {
                    self.terminar(r.id, EstadoArchivo::Error, r.detalle, 0);
                }
                None
            }
            Mensaje::ArchivoInicio(ref a) if es_descarga(a.id) => self.recibir(m).await,
            Mensaje::ArchivoBloque(ref b) if es_descarga(b.id) => self.recibir(m).await,
            Mensaje::ArchivoFin(ref f) if es_descarga(f.id) => self.recibir(m).await,
            Mensaje::ArchivoCancelar(ref c) if es_descarga(c.id) => self.recibir(m).await,
            otro => Some(otro),
        }
    }

    async fn recibir(&self, m: Mensaje) -> Option<Mensaje> {
        let (respuesta, evento) = {
            let Ok(mut c) = self.compartido.lock() else {
                return None;
            };
            tokio::task::block_in_place(|| c.receptor.atender(&m))
        };
        if let Some(r) = respuesta {
            let _ = self.comandos.send(Comando::Mensaje(r)).await;
        }
        match evento {
            Some(EventoRecepcion::Iniciado { id, tamano, .. }) => {
                if let Ok(mut c) = self.compartido.lock()
                    && let Some(a) = c.activa.as_mut().filter(|a| a.id == id)
                {
                    a.tamano = tamano;
                    self.avisar(
                        id,
                        &a.nombre,
                        tamano,
                        0,
                        EstadoArchivo::Enviando,
                        String::new(),
                    );
                }
            }
            Some(EventoRecepcion::Avance {
                id,
                recibido,
                tamano,
            }) => {
                if let Ok(mut c) = self.compartido.lock()
                    && let Some(a) = c.activa.as_mut().filter(|a| a.id == id)
                    && a.ultimo_aviso.elapsed() >= Duration::from_millis(200)
                {
                    a.ultimo_aviso = Instant::now();
                    self.avisar(
                        id,
                        &a.nombre,
                        tamano,
                        recibido,
                        EstadoArchivo::Enviando,
                        String::new(),
                    );
                }
            }
            Some(EventoRecepcion::Guardado { id, nombre, bytes }) => {
                self.terminar(id, EstadoArchivo::Listo, nombre, bytes);
            }
            Some(EventoRecepcion::Fallido { id, motivo }) => {
                self.terminar(id, EstadoArchivo::Error, motivo, 0);
            }
            Some(EventoRecepcion::Cancelado { id }) => {
                self.terminar(id, EstadoArchivo::Cancelado, String::new(), 0);
            }
            None => {}
        }
        None
    }

    fn terminar(&self, id: u32, estado: EstadoArchivo, detalle: String, bytes: u64) {
        let activa = self.compartido.lock().ok().and_then(|mut c| {
            if c.activa.as_ref().is_some_and(|a| a.id == id) {
                c.receptor.cancelar(id);
                c.activa.take()
            } else {
                None
            }
        });
        let Some(mut a) = activa else { return };
        let tamano = if bytes > 0 { bytes } else { a.tamano };
        self.avisar(id, &a.nombre, tamano, bytes, estado, detalle);
        if let Some(fin) = a.fin.take() {
            let _ = fin.send(());
        }
    }
}
