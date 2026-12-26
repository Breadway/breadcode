//! A native frontend for OpenCode, built for Knead and Bread OS.

mod app;
mod look;

use std::process::ExitCode;

use breadcode_core::api::Server as Api;
use slint::ComponentHandle;

slint::include_modules!();

const USAGE: &str = "Usage: breadcode
A window on the local OpenCode server, which is started if it is not running.
BREADCODE_URL and BREADCODE_PASSWORD use another server instead.";

fn run() -> Result<(), String> {
    let api = Api::find().map_err(|e| e.0)?;
    let ui = Main::new().map_err(|e| e.to_string())?;

    ui.global::<Do>()
        .on_run(|what, arg| app::with(|app| app.run(&what, &arg)));
    ui.global::<Do>().on_key(|key, control, alt, shift| {
        let mut used = false;
        app::with(|app| used = app.key(&key, control, alt, shift));
        used
    });

    look::from_wallpaper(&ui);
    let weak = ui.as_weak();
    look::follow(move |settings| {
        let _ = weak.upgrade_in_event_loop(move |ui| {
            look::from_knead(&ui, &settings);
            app::with(app::App::draw);
        });
    });

    app::App::start(&ui, api);
    ui.invoke_focus_prompt();
    ui.run().map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    if std::env::args().len() > 1 {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("breadcode: {e}");
            ExitCode::FAILURE
        }
    }
}
