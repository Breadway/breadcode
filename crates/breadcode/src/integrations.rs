//! The rest of Bread OS: breadd hears about sessions, breadbin chooses files,
//! breadpad keeps notes, and filenames move between them.

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{ffi::OsStringExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use serde_json::{Value, json};

fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn config_folder() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
}

fn data_folder() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"))
}

fn runtime_folder() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Where breadd listens. Its own config can move the socket.
fn breadd_socket() -> PathBuf {
    let set = || {
        let text = fs::read_to_string(config_folder().join("bread/breadd.toml")).ok()?;
        let all: Value = toml::from_str(&text).ok()?;
        let path = all["daemon"]["socket_path"].as_str()?;
        Some(match path.strip_prefix("~/") {
            Some(rest) => home().join(rest),
            None => PathBuf::from(path),
        })
    };
    set()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| runtime_folder().join("bread/breadd.sock"))
}

/// Tell breadd what happened. Never waits, and does nothing when it is not
/// there. The event names are `bread.code.*`.
pub fn tell(event: &str, data: Value) {
    let path = breadd_socket();
    let event = event.to_owned();
    std::thread::spawn(move || {
        let Ok(mut stream) = UnixStream::connect(path) else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        let params =
            json!({ "source": "code", "kind": format!("bread.code.{event}"), "data": data });
        let line = json!({ "id": "1", "method": "emit", "params": params });
        let _ = writeln!(stream, "{line}");
        let mut reply = String::new();
        let _ = BufReader::new(stream.take(65536)).read_line(&mut reply);
    });
}

/// A path from a file URL, percent escapes undone.
pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    // A URL can name its host before the path starts.
    let path = rest.find('/').map_or(rest, |at| &rest[at..]);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

/// A file URL for a local path.
pub fn uri_from_path(path: &Path) -> String {
    format!(
        "file://{}",
        breadcode_core::api::escape(&path.to_string_lossy())
    )
}

/// Paths in `text/uri-list`, or one path per line.
pub fn paths_in_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| match l.strip_prefix("file://") {
            Some(_) => path_from_uri(l),
            None => Some(PathBuf::from(l)),
        })
        .filter(|p| p.is_file() || p.is_dir())
        .collect()
}

/// Where breadpad keeps notes.
pub fn breadpad_path() -> PathBuf {
    data_folder().join("breadpad/notes.jsonl")
}

pub fn new_note(body: &str, kind: &str) -> Value {
    let mut id = String::new();
    let uuid = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mixed =
        uuid ^ ((std::process::id() as u128) << 13) ^ (&body as *const &str as usize as u128);
    let digits = format!("{mixed:032x}");
    id.push_str(&digits[..12]);
    json!({
        "id": id,
        "body": body,
        "type": kind,
        "time": null,
        "rrule": null,
        "done": false,
        "workspace": null,
        "created": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "snoozed_until": null,
        "completed": null,
        "tags": [],
        "caldav_uid": null,
    })
}

/// Keep a reply or a snippet as a breadpad note.
pub fn keep_note(body: &str, kind: &str) -> Result<PathBuf, String> {
    let body = body.trim();
    if body.is_empty() {
        return Err("There is nothing to keep".into());
    }
    let path = breadpad_path();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| format!("Could not reach breadpad's notes: {e}"))?;
    }
    let note = new_note(body, kind);
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = fs::OpenOptions::new()
        .create(true)
        .mode(0o600)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Could not write the note: {e}"))?;
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    file.write_all(format!("{note}\n").as_bytes())
        .map_err(|e| format!("Could not write the note: {e}"))?;
    Ok(path)
}

/// Ask breadbin to choose files. Returns the chosen paths, or None when
/// breadbin is missing or the user cancelled.
pub fn pick_files(folder: &Path, title: &str) -> Option<Vec<PathBuf>> {
    let program = env::var_os("BREADBIN").unwrap_or_else(|| "breadbin".into());
    let pick = json!({
        "kind": "Open",
        "title": title,
        "accept": "Open",
        "many": true,
        "folder": format!("file://{}", folder.display()),
        "name": "",
        "names": [],
        "filters": [],
        "filter": null,
        "extras": [],
    });
    let mut child = Command::new(program)
        .arg("--pick")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(pick.to_string().as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let picked: Value = serde_json::from_slice(&out.stdout).ok()?;
    let paths: Vec<PathBuf> = picked["uris"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|u| path_from_uri(u.as_str()?))
        .collect();
    Some(paths)
}

/// Save an image dropped from another app as a temporary file so the server
/// can read it by URL.
pub fn save_dropped_png(width: u32, height: u32, rgba: &[u8]) -> Option<PathBuf> {
    if width == 0 || height == 0 || rgba.len() != (width as usize * height as usize * 4) {
        return None;
    }
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec())?;
    let folder = runtime_folder().join("breadcode");
    fs::create_dir_all(&folder).ok()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    let path = folder.join(format!("dropped-{stamp}.png"));
    image.save(&path).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_keep_spaces_and_other_escapes() {
        let p = path_from_uri("file:///tmp/a%20b/%C3%A9.txt").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/a b/é.txt"));
        assert_eq!(
            path_from_uri("file://host/tmp/x"),
            Some(PathBuf::from("/tmp/x"))
        );
        assert_eq!(path_from_uri("https://x/y"), None);
    }

    #[test]
    fn lists_take_uris_and_plain_paths() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = temporary.path();
        let file = dir.join("one.txt");
        fs::write(&file, "x").unwrap();
        let listed = paths_in_list(&format!("file://{}\n{}\n", file.display(), file.display()));
        assert_eq!(listed, vec![file.clone(), file.clone()]);
    }

    #[test]
    fn a_note_has_the_shape_breadpad_reads() {
        let note = new_note("remember this", "note");
        assert_eq!(note["body"], "remember this");
        assert_eq!(note["type"], "note");
        assert_eq!(note["id"].as_str().unwrap().len(), 12);
        assert!(note["created"].as_str().unwrap().ends_with('Z'));
        assert_eq!(note["done"], false);
    }
}
