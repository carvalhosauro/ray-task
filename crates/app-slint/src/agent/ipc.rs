//! Uma caixa de entrada por banco. O lock de comandos serializa clientes curtos
//! (inclusive servidores MCP diferentes). Só o dono da janela altera o Store vivo.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ray_core::{db, writer::WriterHandle};
use serde_json::{json, Value};

use super::{execute, validate, Change, Result, MUTATIONS};
use crate::paths::{self, LockError, Paths};

const TIMEOUT: Duration = Duration::from_secs(4);

/// Encaminha o atalho à janela existente. Sem janela, o próprio chamador abre a paleta.
pub fn request_palette(db: &Path) -> Result<bool> {
    let _gate = paths::command_gate(db).map_err(err)?;
    match paths::acquire_lock(&db.with_extension("owner")) {
        Ok(_) => Ok(false),
        Err(LockError::AlreadyRunning) => Inbox::new(db).send("palette", json!({})).map(|_| true),
        Err(LockError::Io(e)) => Err(err(e)),
    }
}

pub(super) fn dispatch(op: &str, mut args: Value, default_agent: &str) -> Result<Value> {
    if MUTATIONS.contains(&op) && args.is_object() && args.get("agent").is_none() {
        args["agent"] = json!(std::env::var("RAY_TASK_AGENT").unwrap_or_else(|_| default_agent.into()));
    }
    validate(op, &args)?;
    if op == "log" {
        super::git::resolve(&mut args)?;
    }
    let paths = Paths::from_env();
    let _gate = paths::command_gate(&paths.db).map_err(err)?;
    match paths::acquire_lock(&paths.db.with_extension("owner")) {
        Ok(_owner) => {
            // Não migrar o banco sob uma versão anterior que não suporta comandos.
            let _lock = paths::acquire_lock(&paths.lock).map_err(|e| match e {
                LockError::Io(e) => err(e),
                LockError::AlreadyRunning => "Feche a versão anterior do ray-task antes de atualizar o banco.".to_string(),
            })?;
            let mut conn = db::open(&paths.db).map_err(err)?;
            execute(&mut conn, op, &args).map(|r| r.0)
        }
        Err(LockError::Io(e)) => Err(err(e)),
        Err(LockError::AlreadyRunning) if !MUTATIONS.contains(&op) => {
            // Uma só leitura consistente do WAL, sem ocupar a thread da interface.
            let mut reader = db::open_reader(&paths.db).map_err(err)?;
            execute(&mut reader, op, &args).map(|reply| reply.0)
        }
        Err(LockError::AlreadyRunning) => Inbox::new(&paths.db).send(op, args),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

// A troca de nome publica somente mensagens completas no mesmo sistema de arquivos.
fn publish(path: &Path, value: &Value) -> io::Result<()> {
    let temp = path.with_added_extension("tmp");
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.write(true).create(true).truncate(true).open(&temp)?;
    file.write_all(value.to_string().as_bytes())?;
    drop(file);
    fs::rename(temp, path)
}

pub(crate) struct Inbox {
    request: PathBuf,
    response: PathBuf,
}

impl Inbox {
    pub(crate) fn new(db: &Path) -> Self {
        Self { request: db.with_extension("request"), response: db.with_extension("response") }
    }

    fn send(&self, op: &str, args: Value) -> Result<Value> {
        let start = Instant::now();
        let token = format!("{}-{}", std::process::id(), now());
        let _ = fs::remove_file(&self.response);
        let _ = fs::remove_file(&self.request);
        publish(&self.request, &json!({"token":token,"deadline":now()+TIMEOUT.as_millis() as u64,"op":op,"args":args})).map_err(err)?;
        #[cfg(unix)]
        let _ = notify(&self.request.with_extension("notify"), 1);
        while start.elapsed() < TIMEOUT {
            if self.response.is_file() {
                let bytes = fs::read(&self.response).map_err(err)?;
                let _ = fs::remove_file(&self.response);
                let mut reply: Value = serde_json::from_slice(&bytes).map_err(err)?;
                if reply["token"] == token {
                    if let Some(message) = reply["error"].as_str() {
                        return Err(message.into());
                    }
                    return Ok(reply["result"].take());
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        let _ = fs::remove_file(&self.request);
        Err("Janela sem resposta. Confira o histórico antes de repetir o comando.".into())
    }

    pub(crate) fn poll(&self, writer: &WriterHandle, deleting: impl FnOnce(i64) -> bool) -> io::Result<Option<Change>> {
        if !self.request.is_file() {
            return Ok(None);
        }
        let pending = self.request.with_added_extension("pending");
        fs::rename(&self.request, &pending)?;
        let bytes = fs::read(&pending)?;
        fs::remove_file(pending)?;
        let mut msg: Value = serde_json::from_slice(&bytes)?;
        if msg["deadline"].as_u64().unwrap_or_default() < now() {
            return Ok(None);
        }
        let token = msg["token"].take();
        let result = if msg["op"] == "palette" {
            Ok((json!({}), Some(Change::Palette)))
        } else if msg["args"]["id"].as_i64().is_some_and(deleting) {
            Err("A tarefa está sendo excluída.".into())
        } else {
            writer.command(move |conn| execute(conn, msg["op"].as_str().unwrap_or_default(), &msg["args"]))
        };
        let (reply, changed) = match result {
            Ok((value, task)) => (json!({"token":token,"result":value}), task),
            Err(e) => (json!({"token":token,"error":e}), None),
        };
        // Mesmo se o cliente saiu, a mudança confirmada precisa chegar à janela.
        if let Err(e) = publish(&self.response, &reply) {
            tracing::warn!(%e,"responder ao agente");
        }
        Ok(changed)
    }
}

// O socket só sinaliza que há uma mensagem. O mesmo protocolo de arquivos
// funciona quando sockets locais não estão disponíveis ou o caminho é longo.
#[cfg(unix)]
fn notify(path: &Path, byte: u8) -> io::Result<usize> {
    let socket = std::os::unix::net::UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    socket.send_to(&[byte], path)
}

#[cfg(unix)]
pub struct Listener(PathBuf);

#[cfg(unix)]
impl Listener {
    pub fn start(db: &Path, wake: impl Fn() -> bool + Send + 'static) -> io::Result<Self> {
        let path = db.with_extension("notify");
        let _ = fs::remove_file(&path);
        let socket = std::os::unix::net::UnixDatagram::bind(&path)?;
        std::thread::Builder::new().name("ray-task-notify".into()).spawn(move || {
            let mut buf = [0];
            while let Ok(1) = socket.recv(&mut buf) {
                if buf[0] == 0 || !wake() {
                    break;
                }
            }
        })?;
        Ok(Self(path))
    }
}

#[cfg(unix)]
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = notify(&self.0, 0);
        let _ = fs::remove_file(&self.0);
    }
}
