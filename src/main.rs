//! argus.exe            tray icon, runs checks on a timer
//! argus.exe --window [tab]   the window, optionally on checks/findings/apps/system/activity/tweaks/log/settings
//! argus.exe --check    one check run, then exit
//! argus.exe --keytest  log key events for 20 s to keytest.log

// Tests stay console programs, so their output shows in a terminal.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod activity;
mod apps;
mod autoruns;
mod awake;
mod checks;
mod config;
mod cpu;
mod fix;
mod game;
mod gpu;
mod keys;
mod leftovers;
mod maint;
mod notify;
mod optimize;
mod portable;
mod programs;
mod setup;
mod startup;
mod state;
mod temp;
mod time;
mod traces;
mod tray;
mod ui;
mod update;
mod winget;

fn main() {
    update::clean_old();
    config::move_old_data();
    let _ = std::fs::create_dir_all(config::data_dir());
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--window" => ui::run(std::env::args().nth(2).as_deref()),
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
        "--keytest" => keys::keytest(20),
        _ => tray::run(),
    }
}
