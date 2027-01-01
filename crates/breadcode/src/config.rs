//! Settings for the window and what breadcode connects to. Everything in the
//! file is optional, and a mistake leaves the defaults in use.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub window: Window,
    pub appearance: Appearance,
    pub breadd: Breadd,
    pub breadbin: Breadbin,
    pub breadpad: Breadpad,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Window {
    /// The sessions and projects panel.
    pub sidebar: bool,
    /// The details panel on the right.
    pub details: bool,
    pub width: u32,
    pub height: u32,
    /// `grouped`, `steps` or `open`.
    pub detail: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    /// A font family; empty keeps Knead's.
    pub font: String,
    pub mono: String,
    pub reduced_motion: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Breadd {
    /// Tell breadd when a session starts, finishes or needs an answer.
    pub events: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Breadbin {
    /// Ask breadbin to choose files before falling back to typing a path.
    pub picker: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Breadpad {
    /// Keep replies as notes.
    pub notes: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            sidebar: true,
            details: true,
            width: 1280,
            height: 800,
            detail: "grouped".into(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            window: Window::default(),
            appearance: Appearance::default(),
            breadd: Breadd { events: true },
            breadbin: Breadbin { picker: true },
            breadpad: Breadpad { notes: true },
        }
    }
}

impl Default for Breadd {
    fn default() -> Self {
        Self { events: true }
    }
}

impl Default for Breadbin {
    fn default() -> Self {
        Self { picker: true }
    }
}

impl Default for Breadpad {
    fn default() -> Self {
        Self { notes: true }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let home = env::var_os("HOME").map(PathBuf::from)?;
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        Some(config.join("breadcode/config.toml"))
    }

    pub fn load() -> (Self, Option<String>) {
        let Some(path) = Self::path() else {
            return (Self::default(), None);
        };
        Self::load_from(&path)
    }

    /// A missing file is fine. A mistake in it is reported and the defaults
    /// stay in use.
    pub fn load_from(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<Self>(&text) {
                Ok(config)
                    if !matches!(
                        config.window.detail.as_str(),
                        "grouped" | "steps" | "every" | "open" | "opened"
                    ) =>
                {
                    (
                        Self::default(),
                        Some("Invalid window.detail; kept defaults".into()),
                    )
                }
                Ok(mut config) => {
                    let w = &mut config.window;
                    w.width = w.width.clamp(480, 16384);
                    w.height = w.height.clamp(320, 16384);
                    (config, None)
                }
                Err(e) => (
                    Self::default(),
                    Some(format!("Config kept its defaults: {e}")),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(format!("Config could not be read: {e}")),
            ),
        }
    }

    /// 0 folds steps together, 1 shows each, 2 opens each.
    pub fn detail(&self) -> u8 {
        match self.window.detail.as_str() {
            "steps" | "every" => 1,
            "open" | "opened" => 2,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_complete() {
        let c = Config::default();
        assert!(c.window.sidebar && c.window.details);
        assert_eq!((c.window.width, c.window.height), (1280, 800));
        assert_eq!(c.detail(), 0);
        assert!(c.breadd.events && c.breadbin.picker && c.breadpad.notes);
    }

    #[test]
    fn a_partial_file_keeps_the_rest() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = temporary.path();
        let path = dir.join("config.toml");
        fs::write(
            &path,
            "[window]\nsidebar = false\nwidth = 900\ndetail = \"open\"\n[appearance]\nfont = \"Inter\"\n[breadd]\nevents = false\n",
        )
        .unwrap();
        let (c, err) = Config::load_from(&path);
        assert!(err.is_none());
        assert!(!c.window.sidebar);
        assert!(c.window.details);
        assert_eq!((c.window.width, c.window.height), (900, 800));
        assert_eq!(c.detail(), 2);
        assert_eq!(c.appearance.font, "Inter");
        assert!(!c.breadd.events);
        assert!(c.breadbin.picker);
    }

    #[test]
    fn a_mistake_is_reported_and_defaults_stay() {
        let temporary = tempfile::tempdir().unwrap();
        let dir = temporary.path();
        let path = dir.join("config.toml");
        fs::write(&path, "[window]\nwidth = \"wide\"\n").unwrap();
        let (c, err) = Config::load_from(&path);
        assert!(err.unwrap().contains("defaults"));
        assert_eq!(c.window.width, 1280);
        for bad in ["unknown = true", "[window]\ndetail='invalid'"] {
            fs::write(&path, bad).unwrap();
            assert!(Config::load_from(&path).1.is_some());
        }
        fs::write(&path, "[window]\nwidth=0\nheight=9999999").unwrap();
        let w = Config::load_from(&path).0.window;
        assert_eq!((w.width, w.height), (480, 16384));
        let (_, gone) = Config::load_from(&dir.join("absent.toml"));
        assert!(gone.is_none());
    }
}
