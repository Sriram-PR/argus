use crate::state::Settings;
use crate::time::Time;
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Want {
    Off,
    System,
    SystemAndDisplay,
}

pub fn wanted(s: &Settings, now: Time) -> Want {
    let on = s.awake && s.awake_until.is_none_or(|u| u > now);
    match (on, s.awake_screen) {
        (false, _) => Want::Off,
        (true, false) => Want::System,
        (true, true) => Want::SystemAndDisplay,
    }
}

/// The request belongs to the calling thread, so only the tray's main thread calls this.
pub fn apply(w: Want) {
    let flags = match w {
        Want::Off => ES_CONTINUOUS,
        Want::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
        Want::SystemAndDisplay => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
    };
    unsafe { SetThreadExecutionState(flags) };
}

pub fn describe(s: &Settings, now: Time) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Dur;

    fn on(until: Option<Time>, screen: bool) -> Settings {
        Settings { awake: true, awake_until: until, awake_screen: screen, ..Default::default() }
    }

    #[test]
    fn off_unless_turned_on() {
        let now = Time::now();
        assert_eq!(wanted(&Settings { awake: false, awake_screen: true, awake_until: Some(now + Dur::hours(1)), ..Default::default() }, now), Want::Off);
        assert_eq!(wanted(&on(None, false), now), Want::System);
        assert_eq!(wanted(&on(None, true), now), Want::SystemAndDisplay);
    }

    #[test]
    fn ends_at_the_time_set() {
        let now = Time::now();
        assert_eq!(wanted(&on(Some(now + Dur::seconds(1)), true), now), Want::SystemAndDisplay);
        assert_eq!(wanted(&on(Some(now), true), now), Want::Off, "over at the moment it ends");
        assert_eq!(wanted(&on(Some(now - Dur::hours(1)), false), now), Want::Off);
    }

    #[test]
    fn describes_what_is_kept_awake() {
        let now = Time::now();
        let until = now + Dur::minutes(90);
        assert_eq!(describe(&on(None, false), now), "keeping the PC awake");
        assert_eq!(describe(&on(Some(until), true), now), format!("keeping the PC and screen awake until {}", until.format("%H:%M")));
        assert_eq!(describe(&on(Some(now - Dur::minutes(1)), true), now), "off");
    }
}
