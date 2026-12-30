//! Colours: Knead's when it is there, or the wallpaper's.

use std::{
    env,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

use serde_json::Value;
use slint::{Color, ComponentHandle};

use crate::{Main, Theme};

fn colour(value: &Value) -> Option<Color> {
    let text = value.as_str()?;
    if let Some(hex) = text.strip_prefix("rgba(").and_then(|t| t.strip_suffix(')')) {
        let [r, g, b, a] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        return Some(Color::from_argb_u8(a, r, g, b));
    }
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(Color::from_rgb_u8(r, g, b))
}

fn is_light(c: Color) -> bool {
    0.3 * f32::from(c.red()) + 0.59 * f32::from(c.green()) + 0.11 * f32::from(c.blue()) > 115.0
}

/// Use what Knead says about itself.
pub fn from_knead(window: &Main, all: &Value, use_font: bool) {
    let theme = window.global::<Theme>();
    macro_rules! take {
        ($($name:literal $set:ident,)*) => {
            $(if let Some(value) = colour(&all[$name]) { theme.$set(value); })*
        };
    }
    take! {
        "panel_colour" set_bg, "text_colour" set_fg, "active_border" set_accent,
        "on_accent" set_on, "raise" set_raise, "raise2" set_raise2, "mute" set_mute,
        "red" set_red, "amber" set_amber, "shade" set_shade, "line_rest" set_line_rest,
    }
    if let Some(bg) = colour(&all["panel_colour"]) {
        theme.set_day(is_light(bg));
    }
    if use_font && let Some(font) = all["font"].as_str() {
        theme.set_font(font.into());
    }
}

pub fn from_wallpaper(window: &Main) {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let Some(cache) = absolute("XDG_CACHE_HOME").or_else(|| Some(absolute("HOME")?.join(".cache")))
    else {
        return;
    };
    let text = std::fs::read(cache.join("bread/palette.json")).ok();
    let Some(all) = text.and_then(|t| serde_json::from_slice::<Value>(&t).ok()) else {
        return;
    };
    let theme = window.global::<Theme>();
    if let (Some(bg), Some(fg)) = (
        colour(&all["special"]["background"]),
        colour(&all["special"]["foreground"]),
    ) {
        theme.set_bg(bg);
        theme.set_fg(fg);
        theme.set_day(is_light(bg));
    }
    if let Some(accent) = colour(&all["colors"]["color4"]) {
        theme.set_accent(accent);
        let ink = if is_light(accent) { 0x10 } else { 0xff };
        theme.set_on(Color::from_rgb_u8(ink, ink, ink));
    }
}

/// Reconnect after Knead restarts. False means there is no display to follow.
pub fn follow(tell: impl Fn(Value) + Send + 'static) -> bool {
    // Not every program is started by Knead, but all know its display.
    let guess = || {
        let folder = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
        let mut name = std::ffi::OsString::from("knead-");
        name.push(env::var_os("WAYLAND_DISPLAY")?);
        name.push(".sock");
        Some(folder.join(name))
    };
    let Some(path) = env::var_os("KNEAD_SOCKET")
        .map(PathBuf::from)
        .or_else(guess)
    else {
        return false;
    };
    std::thread::spawn(move || {
        use std::time::Duration;
        let mut delay = 1;
        loop {
            if let Ok(mut stream) = UnixStream::connect(&path) {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
                if stream
                    .write_all(b"{\"request\":\"settings\"}\n{\"request\":\"subscribe\"}\n")
                    .is_ok()
                {
                    for (n, line) in BufReader::new(stream).lines().enumerate() {
                        let Some(mut said) = line
                            .ok()
                            .and_then(|l| serde_json::from_str::<Value>(&l).ok())
                        else {
                            break;
                        };
                        delay = 1;
                        if n == 0 || said["event"] == "settings" {
                            tell(said["data"].take());
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(delay));
            delay = (delay * 2).min(30);
        }
    });
    true
}
