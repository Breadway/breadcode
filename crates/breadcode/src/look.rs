//! Colours and motion: Knead's when it is there, then the wallpaper.

use serde_json::Value;
use slint::ComponentHandle;

use crate::{Main, Theme};

pub fn from_knead(window: &Main, all: &Value, use_font: bool) {
    let font = window.global::<Theme>().get_font();
    bread_ui::apply_knead!(window.global::<Theme>(), all);
    if !use_font {
        window.global::<Theme>().set_font(font);
    }
}

pub fn from_wallpaper(window: &Main) {
    let Some(all) =
        bread_ui::look::palette_path().and_then(|path| bread_ui::look::read_palette(&path))
    else {
        return;
    };
    bread_ui::apply_wallpaper!(window.global::<Theme>(), all);
}

pub fn follow(tell: impl Fn(Value) + Send + 'static) -> bool {
    bread_ui::look::listen_knead(tell)
}
