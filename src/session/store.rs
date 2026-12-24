//! Windows, macOS and Linux: session files, unsaved-text backups, file watching and single instance.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};

use super::Job;
use crate::fileio::{self, Stamp};

pub fn data_dir() -> PathBuf {
    std::env::var_os("HEXATYPES_DATA")
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|d| d.join("HexaTypes")))
        .unwrap_or_else(|| std::env::temp_dir().join("HexaTypes"))
}

/// Missing files give the default. Unreadable ones are kept aside, never overwritten.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = fs::read(path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("broken.json"));
        T::default()
    })
}

pub fn save_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    fileio::write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

pub fn backup_path(dir: &Path, uid: u64) -> PathBuf {
    dir.join("backups").join(format!("{uid}.txt"))
}

fn write_job(dir: &Path, job: &Job) -> std::io::Result<()> {
    fs::create_dir_all(dir.join("backups"))?;
    for (uid, rope) in &job.texts {
        fileio::write_atomic(&backup_path(dir, *uid), rope.to_string().as_bytes())?;
    }
    save_json(&dir.join("session.json"), &job.session)?;
    // Backups the session no longer refers to are obsolete.
    for e in fs::read_dir(dir.join("backups"))?.flatten() {
        let uid = e.path().file_stem().and_then(|s| s.to_str()?.parse::<u64>().ok());
        if uid.is_some_and(|u| !job.session.docs.iter().any(|d| d.backup && d.uid == u)) {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(())
}

/// Writes snapshots on its own thread. Errors come back through the receiver.
pub fn start_writer(dir: PathBuf) -> (Sender<Job>, Receiver<String>) {
    let (tx, rx) = channel::<Job>();
    let (etx, erx) = channel();
    std::thread::spawn(move || {
        for job in rx {
            let r = write_job(&dir, &job).map_err(|e| e.to_string());
            if let Some(done) = &job.done {
                let _ = done.send(r);
            } else if let Err(e) = r {
                let _ = etx.send(e);
            }
        }
    });
    (tx, erx)
}

pub enum Instance {
    /// We hold the lock for as long as the file stays open.
    First(#[allow(dead_code)] Option<File>),
    /// Another window took over the files.
    Forwarded,
}

pub fn single_instance(dir: &Path, files: &[PathBuf]) -> std::io::Result<Instance> {
    fs::create_dir_all(dir.join("inbox"))?;
    // Unsaved text is nobody else's business.
    #[cfg(unix)]
    fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    match lock(&dir.join("lock"))? {
        Some(f) => {
            for e in fs::read_dir(dir.join("inbox"))?.flatten() {
                let _ = fs::remove_file(e.path());
            }
            Ok(Instance::First(Some(f)))
        }
        None => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let name = dir.join("inbox").join(format!("{}-{nanos}", std::process::id()));
            fs::write(name.with_extension("tmp"), serde_json::to_vec(files)?)?;
            // Let the running window come to the front.
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
            }
            fs::rename(name.with_extension("tmp"), name.with_extension("json"))?;
            Ok(Instance::Forwarded)
        }
    }
}

/// The locked file, or `None` if another process has it. The system frees it when we end.
#[cfg(windows)]
fn lock(path: &Path) -> std::io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARING_VIOLATION: i32 = 32;
    match OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path) {
        Ok(f) => Ok(Some(f)),
        Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn lock(path: &Path) -> std::io::Result<Option<File>> {
    let f = OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

pub enum Event {
    /// Another launch asked us to open files (possibly none) and show up.
    Open(Vec<PathBuf>),
    /// This file may have changed on disk.
    Disk(PathBuf),
}

/// Watches open files and the inbox on a background thread.
pub fn start_watcher(
    dir: PathBuf,
    paths: Arc<Mutex<Vec<PathBuf>>>,
    wake: impl Fn() + Send + 'static,
) -> Receiver<Event> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut seen: HashMap<PathBuf, (Option<Stamp>, bool)> = HashMap::new();
        for tick in 0u64.. {
            std::thread::sleep(Duration::from_millis(250));
            let mut events = vec![];
            for e in fs::read_dir(dir.join("inbox")).into_iter().flatten().flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "json") {
                    if let Ok(b) = fs::read(&p) {
                        events.push(Event::Open(serde_json::from_slice(&b).unwrap_or_default()));
                        let _ = fs::remove_file(&p);
                    }
                }
            }
            if tick % 4 == 0 {
                let list = paths.lock().unwrap().clone();
                seen.retain(|p, _| list.contains(p));
                for p in list {
                    let now = fileio::stamp(&p);
                    match seen.get_mut(&p) {
                        // Report a change once it has been stable for one round, so
                        // files being replaced don't look deleted or half written.
                        Some(s) if s.0 != now => *s = (now, true),
                        Some(s) if s.1 => {
                            s.1 = false;
                            events.push(Event::Disk(p));
                        }
                        Some(_) => {}
                        None => {
                            seen.insert(p, (now, true));
                        }
                    }
                }
            }
            if !events.is_empty() {
                for e in events {
                    if tx.send(e).is_err() {
                        return;
                    }
                }
                wake();
            }
        }
    });
    rx
}
