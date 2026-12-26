//! A small socket so other bread apps, such as Knead's search, can ask the
//! open window to show a session.

use std::{
    env, fs, io,
    io::{BufRead, BufReader},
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
pub fn listen(handle: impl Fn(&Value) + Send + 'static) {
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
    let _ = fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = serve(stream, &handle);
        }
    });
}

fn serve(stream: UnixStream, handle: &impl Fn(&Value)) -> io::Result<()> {
    let mut lines = BufReader::new(stream);
    let mut line = String::new();
    if lines.read_line(&mut line)? == 0 {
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
