//! Knead owns the live theme. Bread's native palette is the standalone fallback.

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
    parse_colour(value.as_str()?)
}

fn parse_colour(text: &str) -> Option<Color> {
    if let Some(hex) = text.strip_prefix("rgba(").and_then(|t| t.strip_suffix(')')) {
        let [r, g, b, a] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        return Some(Color::from_argb_u8(a, r, g, b));
    }
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(Color::from_rgb_u8(r, g, b))
}

fn accent(theme: &Theme<'_>, value: Color) {
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        value.red(),
        value.green(),
        value.blue()
    );
    theme.set_accent(value);
    if let Some(ink) = parse_colour(bread_theme::ink_on(&hex)) {
        theme.set_on(ink);
    }
}

/// Use what Knead says about itself.
pub fn from_knead(window: &Main, all: &Value, use_font: bool) {
    let theme = window.global::<Theme>();
    macro_rules! take {
        ($read:expr; $($name:literal $set:ident,)*) => {
            $(if let Some(value) = $read(&all[$name]) { theme.$set(value); })*
        };
    }
    if let Some(value) = colour(&all["active_border"]) {
        accent(&theme, value);
    }
    take! { colour;
        "panel_colour" set_bg, "text_colour" set_fg, "on_accent" set_on,
        "raise" set_raise, "raise2" set_raise2, "mute" set_mute,
        "red" set_red, "amber" set_amber, "green" set_green,
        "shade" set_shade, "line_rest" set_line_rest,
    }
    take! { |v: &Value| v.as_f64().filter(|n| *n >= 0.0).map(|n| n as f32);
        "text_body" set_body, "text_body" set_reading, "text_label" set_label,
        "text_heading" set_heading, "text_note" set_note,
        "radius_control" set_control, "radius_control" set_input,
        "radius_card" set_card, "radius_panel" set_panel, "radius_row" set_row,
        "space_base" set_base, "space_tight" set_tight, "space_wider" set_wider,
        "space_section" set_section, "size_button" set_button,
        "size_button_small" set_small_button,
    }
    let motion = all["motion"].as_str().unwrap_or("usual");
    theme.set_pace(match motion {
        _ if all["spring"]["instant"] == true => 0.0,
        "none" => 0.0,
        "calm" => 1.6,
        "quick" => 0.6,
        _ => 1.0,
    });
    theme.set_bouncy(motion == "bouncy");
    if use_font && let Some(font) = all["font"].as_str() {
        theme.set_font(font.into());
    }
}

pub fn from_wallpaper(window: &Main) {
    let palette = bread_theme::load_palette();
    let theme = window.global::<Theme>();
    if let Some(bg) = parse_colour(&palette.background) {
        theme.set_bg(bg);
    }
    if let Some(fg) = parse_colour(&palette.foreground) {
        theme.set_fg(fg);
    }
    if let Some(surface) = parse_colour(&palette.color0) {
        theme.set_raise(surface);
    }
    if let Some(overlay) = parse_colour(&palette.color7) {
        theme.set_overlay(overlay);
    }
    if let Some(value) = parse_colour(&palette.color4) {
        accent(&theme, value);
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
