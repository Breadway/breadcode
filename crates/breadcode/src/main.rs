//! A native frontend for OpenCode, built for Knead and Bread OS.

mod app;
mod config;
mod integrations;
mod ipc;
mod look;

use std::{path::PathBuf, process::ExitCode};

use breadcode_core::api::Server as Api;
use config::Config;
use slint::ComponentHandle;

slint::include_modules!();

const USAGE: &str = "Usage: breadcode [--session ID] [FOLDER]
A window on the local OpenCode server, which is started if it is not running.
BREADCODE_URL and BREADCODE_PASSWORD use another server instead.
Settings are read from ~/.config/breadcode/config.toml.";

/// The folder and session to start in. `--help` is handled first.
fn start_args(args: &[String]) -> Result<(Option<PathBuf>, Option<String>), String> {
    let mut folder = None;
    let mut session = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--session" => {
                i += 1;
                session = Some(args.get(i).ok_or("--session needs an ID")?.clone());
            }
            one if one.starts_with('-') => return Err(format!("Unknown option {one}")),
            one => {
                if folder.is_some() {
                    return Err("Only one folder can be given".into());
                }
                let path = std::fs::canonicalize(one).map_err(|e| format!("{one}: {e}"))?;
                if !path.is_dir() {
                    return Err(format!("{one}: not a folder"));
                }
                folder = Some(path);
            }
        }
        i += 1;
    }
    Ok((folder, session))
}

fn run(folder: Option<PathBuf>, session: Option<String>) -> Result<(), String> {
    if let Some(folder) = folder {
        std::env::set_current_dir(folder).map_err(|e| e.to_string())?;
    }
    let (config, config_trouble) = Config::load();
    let api = Api::find().map_err(|e| e.0)?;
    let ui = Main::new().map_err(|e| e.to_string())?;
    ui.window().set_size(slint::LogicalSize::new(
        config.window.width as f32,
        config.window.height as f32,
    ));

    ui.global::<Do>()
        .on_run(|what, arg| app::with(|app| app.run(&what, &arg)));
    ui.global::<Do>().on_key(|key, control, alt, shift| {
        let mut used = false;
        app::with(|app| used = app.key(&key, control, alt, shift));
        used
    });
    #[cfg(debug_assertions)]
    if std::env::var_os("BREADCODE_STATE").is_some() {
        ui.global::<Do>().set_testing(true);
        ui.global::<Do>().on_active_position(|id, x, y| {
            app::with(|app| app.active_position(id.to_string(), x, y))
        });
    }
    ui.on_accepts_transfer(|data| {
        data.has_file_paths() || data.has_image() || data.has_plain_text()
    });
    ui.on_takes_transfer(|data| app::with(|app| app.dropped(data)));

    look::from_wallpaper(&ui);
    {
        let theme = ui.global::<Theme>();
        theme.set_reduced_motion(config.appearance.reduced_motion);
        if !config.appearance.font.is_empty() {
            theme.set_font(config.appearance.font.as_str().into());
        }
        if !config.appearance.mono.is_empty() {
            theme.set_mono(config.appearance.mono.as_str().into());
        }
    }
    let weak = ui.as_weak();
    let use_font = config.appearance.font.is_empty();
    look::follow(move |settings| {
        let _ = weak.upgrade_in_event_loop(move |ui| {
            look::from_knead(&ui, &settings, use_font);
            app::with(app::App::draw);
        });
    });

    app::App::start(&ui, api, config, session);
    if let Some(trouble) = config_trouble {
        app::with(|app| app.say(&trouble));
    }
    ui.invoke_focus_prompt();
    ui.run().map_err(|e| e.to_string())
}

/// Let breadd know of a panic, so that the user can report it. The message stays
/// out of it, since it can quote what the user has open.
fn report_panics() {
    use bread_utils::bug::panic::{Config, configure};
    configure(Config {
        app: "code".into(),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        socket: bread_shared::resolve_socket_path(),
        include_message: false,
    });
}

fn main() -> ExitCode {
    report_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [one] if one == "--help" || one == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (folder, session) = match start_args(&args) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("breadcode: {e}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match run(folder, session) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("breadcode: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_folder_is_accepted_and_others_refused() {
        assert_eq!(start_args(&[]).unwrap(), (None, None));
        assert!(start_args(&["a".into(), "b".into()]).is_err());
        assert!(start_args(&["--nope".into()]).is_err());
        let here = std::env::current_dir().unwrap();
        assert_eq!(
            start_args(&[here.display().to_string()]).unwrap(),
            (Some(here.clone()), None)
        );
        assert_eq!(
            start_args(&["--session".into(), "ses_1".into()]).unwrap(),
            (None, Some("ses_1".into()))
        );
    }
}
