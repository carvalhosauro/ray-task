use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

pub struct Paths {
    pub db: PathBuf,
    pub log_dir: PathBuf,
    pub lock: PathBuf,
}

impl Paths {
    /// Caminhos XDG: dados em ~/.local/share/ray-task, log em ~/.local/state/ray-task,
    /// lock em $XDG_RUNTIME_DIR (ou na pasta de dados).
    pub fn from_env() -> Self {
        if let Some(dir) = std::env::var_os("RAY_TASK_DATA_DIR").filter(|p| !p.is_empty()) {
            let data = PathBuf::from(dir);
            return Self { db: data.join("ray-task.db"), lock: data.join("ray-task.lock"), log_dir: data };
        }
        let profile = if cfg!(feature = "preview") { "ray-task-preview" } else { "ray-task" };
        let data = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join(profile);
        let log_dir = dirs::state_dir().map(|d| d.join(profile)).unwrap_or_else(|| data.clone());
        let lock = dirs::runtime_dir().map(|d| d.join(format!("{profile}.lock"))).unwrap_or_else(|| data.join("ray-task.lock"));
        Self { db: data.join("ray-task.db"), log_dir, lock }
    }
}

/// Serializa a abertura da janela com comandos que usam o banco sem a janela.
pub fn command_gate(db: &Path) -> io::Result<File> {
    if let Some(dir) = db.parent() {
        fs::create_dir_all(dir)?;
    }
    let gate = OpenOptions::new().create(true).truncate(false).write(true).open(db.with_extension("commands.lock"))?;
    gate.lock()?;
    Ok(gate)
}

#[derive(Debug)]
pub enum LockError {
    AlreadyRunning,
    Io(io::Error),
}

/// Mantém o lock enquanto existir.
pub struct InstanceLock {
    _file: File,
}

pub fn acquire_lock(path: &Path) -> Result<InstanceLock, LockError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(LockError::Io)?;
    }
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path).map_err(LockError::Io)?;
    match file.try_lock() {
        Ok(()) => Ok(InstanceLock { _file: file }),
        Err(TryLockError::WouldBlock) => Err(LockError::AlreadyRunning),
        Err(TryLockError::Error(e)) => Err(LockError::Io(e)),
    }
}
