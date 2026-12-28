use crate::state::Settings;
use chrono::{DateTime, Local};
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Want {
    Off,
    System,
    SystemAndDisplay,
}

pub fn wanted(s: &Settings, now: DateTime<Local>) -> Want {
    let on = s.awake && s.awake_until.is_none_or(|u| u > now);
    match (on, s.awake_screen) {
        (false, _) => Want::Off,
        (true, false) => Want::System,
        (true, true) => Want::SystemAndDisplay,
    }
}

/// The request belongs to the calling thread and lasts until changed or the thread ends,
/// so this is only called from the tray's main thread.
pub fn apply(w: Want) {
    let flags = match w {
        Want::Off => ES_CONTINUOUS,
        Want::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
        Want::SystemAndDisplay => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
    };
    unsafe { SetThreadExecutionState(flags) };
}

pub fn describe(s: &Settings, now: DateTime<Local>) -> String {
    match wanted(s, now) {
        Want::Off => "off".into(),
        w => {
            let what = if w == Want::SystemAndDisplay { "PC and screen" } else { "PC" };
            match s.awake_until {
                Some(u) => format!("keeping the {what} awake until {}", u.format("%H:%M")),
                None => format!("keeping the {what} awake"),
            }
        }
    }
}
