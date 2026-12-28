use crate::{notify, state};
use std::time::{Duration, Instant};

pub fn on_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    unsafe { GetSystemPowerStatus(&mut s) != 0 && s.ACLineStatus == 0 }
}

/// Windows holds notifications back during full-screen games, so each warning also plays the
/// system alert sound, which isn't held.
fn alert(title: &str, text: &str) {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION;
    unsafe { MessageBeep(MB_ICONEXCLAMATION) };
    notify::toast(title, &[text.to_string()]);
    state::log("GAME", format!("{title}: {text}"));
}

/// Alt-tabbing out of a game and back counts as a new start, hence the cooldown.
const COOLDOWN: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub struct Watch {
    was_busy: bool,
    battery_warned: Option<Instant>,
}

impl Watch {
    pub fn update(&mut self, busy: bool, settings: &state::Settings) {
        let started = busy && !self.was_busy;
        self.was_busy = busy;
        if !started || !settings.game_warnings {
            return;
        }
        let due = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() > COOLDOWN);
        if on_battery() && due(self.battery_warned) {
            self.battery_warned = Some(Instant::now());
            alert("Game started on battery", "Plug in the charger for full performance.");
        }
    }
}
