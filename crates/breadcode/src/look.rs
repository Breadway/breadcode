//! Colours and motion: Knead's when it is there, else the wallpaper's.

use serde_json::Value;
use slint::ComponentHandle;

use crate::{Main, Theme};

/// Use what Knead says about itself.
pub fn from_knead(window: &Main, all: &Value) {
    bread_ui::apply_knead!(window.global::<Theme>(), all);
}

/// Use the wallpaper's colours when Knead is not running.
pub fn from_wallpaper(window: &Main) {
    let Some(all) = bread_ui::look::palette_path().and_then(|path| bread_ui::look::read_palette(&path))
    else {
        return;
    };
    bread_ui::apply_wallpaper!(window.global::<Theme>(), all);
}

/// Follow Knead for as long as it runs. Returns false if it is not there.
pub fn follow(tell: impl Fn(Value) + Send + 'static) -> bool {
    bread_ui::look::listen_knead(tell)
}
