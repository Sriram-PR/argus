//! watchdog.exe            tray icon, runs checks on a timer
//! watchdog.exe --window   dashboard
//! watchdog.exe --check    one check run, then exit

#![windows_subsystem = "windows"]

mod checks;
mod config;
mod fix;
mod notify;
mod state;
mod tray;
mod ui;

fn main() {
    let _ = std::fs::create_dir_all(config::data_dir());
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--window" => ui::run(),
        "--check" => {
            let code = match config::load().and_then(|c| checks::run(&c)) {
                Ok(o) => {
                    if state::load().settings.notifications {
                        notify::for_outcome(&o);
                    }
                    0
                }
                Err(e) => {
                    state::log("ERROR", format!("Check run failed: {e}"));
                    1
                }
            };
            std::process::exit(code);
        }
        _ => tray::run(),
    }
}
