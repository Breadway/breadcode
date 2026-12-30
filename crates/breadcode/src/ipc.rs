//! A small socket so other bread apps, such as Knead's search, can ask the
//! open window to show a session.

use std::{
    env, fs, io,
    io::{BufRead, BufReader, Read},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
};

use serde_json::Value;

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("breadcode"))
}

pub fn socket_path() -> Option<PathBuf> {
    Some(folder()?.join("window.sock"))
}

/// Listen on this window's socket, and hand every request to the window.
pub fn listen(handle: impl Fn(&Value) + Sync + Send + 'static) {
    let Some(folder) = folder() else { return };
    let Some(path) = socket_path() else { return };
    if let Err(e) = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .and_then(|_| fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)))
    {
        eprintln!("breadcode: socket folder: {e}");
        return;
    }
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    let Ok(lock) = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(folder.join("window.lock"))
    else {
        return;
    };
    if lock.try_lock().is_err() {
        return;
    }
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        if !metadata.file_type().is_socket()
            || !matches!(UnixStream::connect(&path),Err(e) if e.kind()==io::ErrorKind::ConnectionRefused)
        {
            return;
        }
        if fs::remove_file(&path).is_err() {
            return;
        }
    }
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        let _lock = lock;
        let handle = std::sync::Arc::new(handle);
        for stream in listener.incoming().flatten() {
            if std::sync::Arc::strong_count(&handle) > 8 {
                continue;
            }
            let client = handle.clone();
            std::thread::spawn(move || {
                let _ = serve(stream, client.as_ref());
            });
        }
    });
}

fn serve(stream: UnixStream, handle: &impl Fn(&Value)) -> io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
    let mut lines = BufReader::new(stream.take(16385));
    let mut line = String::new();
    if lines.read_line(&mut line)? == 0 || line.len() > 16384 {
        return Ok(());
    }
    match serde_json::from_str::<Value>(&line) {
        Ok(request) => {
            handle(&request);
            Ok(())
        }
        Err(_) => Ok(()),
    }
}

/// Write the sessions Knead's search can find. Only titles, folders, ids and
/// times are in it.
pub fn write_sessions(list: &[Value]) {
    let Some(folder) = folder() else { return };
    let io = || -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)?;
        let rows: Vec<Value> = list
            .iter()
            .take(200)
            .map(|s| {
                serde_json::json!({
                    "id": s["id"],
                    "title": s["title"],
                    "folder": s["location"]["directory"],
                    "updated": s["time"]["updated"],
                })
            })
            .collect();
        let path = folder.join("sessions.json");
        let temporary = folder.join(format!("sessions-{}.tmp", std::process::id()));
        fs::write(
            &temporary,
            serde_json::to_string(&rows).unwrap_or_else(|_| "[]".into()),
        )?;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
        fs::rename(temporary, path)
    };
    let _ = io();
}
