use crate::{notify, state};
use std::time::{Duration, Instant};

pub fn on_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    unsafe { GetSystemPowerStatus(&mut s) != 0 && s.ACLineStatus == 0 }
}

pub fn vpn_adapter(words: &str) -> Option<String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH};
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
    let words: Vec<String> = words.split(',').map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut len: u32 = 32 * 1024;
    let mut buf: Vec<u64> = vec![0; len as usize / 8];
    let mut rc = unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut len) };
    if rc == windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW {
        buf = vec![0; len as usize / 8 + 1];
        rc = unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut len) };
    }
    if rc != 0 {
        return None;
    }
    let text = |p: *const u16| -> String {
        if p.is_null() {
            return String::new();
        }
        let n = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
    };
    let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !a.is_null() {
        let ad = unsafe { &*a };
        let (name, desc) = (text(ad.FriendlyName), text(ad.Description));
        let hay = format!("{name} {desc}").to_lowercase();
        if ad.OperStatus == IfOperStatusUp && words.iter().any(|w| hay.contains(w.as_str())) {
            return Some(name);
        }
        a = ad.Next;
    }
    None
}

/// Windows holds notifications back during full-screen games, so each warning also plays the
/// system alert sound, which isn't held.
fn alert(title: &str, text: &str) {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONEXCLAMATION;
    unsafe { MessageBeep(MB_ICONEXCLAMATION) };
    notify::toast(title, text, "settings");
    state::log("GAME", format!("{title}: {text}"));
}

/// Alt-tabbing out of a game and back counts as a new start, hence the cooldown.
const COOLDOWN: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub struct Watch {
    was_busy: bool,
    battery_warned: Option<Instant>,
    vpn_warned: Option<Instant>,
}

impl Watch {
    pub fn update(&mut self, busy: bool, settings: &state::Settings) {
        for (title, text) in self.warnings(busy, settings, Instant::now(), on_battery, || vpn_adapter(&settings.vpn_words)) {
            alert(title, &text);
        }
    }

    /// The warnings due at a game start. The battery and VPN checks run only when a warning could follow.
    fn warnings(&mut self, busy: bool, settings: &state::Settings, now: Instant, battery: impl FnOnce() -> bool, vpn: impl FnOnce() -> Option<String>) -> Vec<(&'static str, String)> {
        let started = busy && !self.was_busy;
        self.was_busy = busy;
        let mut out = vec![];
        if !started || !settings.game_warnings {
            return out;
        }
        let due = |t: Option<Instant>| t.is_none_or(|t| now.duration_since(t) > COOLDOWN);
        if battery() && due(self.battery_warned) {
            self.battery_warned = Some(now);
            out.push(("Game started on battery", "Plug in the charger for full performance.".to_string()));
        }
        if due(self.vpn_warned) {
            if let Some(name) = vpn() {
                self.vpn_warned = Some(now);
                out.push(("Game started with a VPN on", format!("{name} is connected. Disconnect it if online play stutters.")));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(w: Vec<(&'static str, String)>) -> Vec<&'static str> {
        w.into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn warns_once_when_a_game_starts() {
        let (s, t0) = (state::Settings::default(), Instant::now());
        let mut w = Watch::default();
        assert_eq!(titles(w.warnings(true, &s, t0, || true, || Some("WireGuard".into()))), ["Game started on battery", "Game started with a VPN on"]);
        assert!(w.warnings(true, &s, t0 + Duration::from_secs(60), || panic!("checked mid-game"), || panic!("checked mid-game")).is_empty());
    }

    #[test]
    fn vpn_warning_names_the_adapter() {
        let mut w = Watch::default();
        let out = w.warnings(true, &state::Settings::default(), Instant::now(), || false, || Some("Proton VPN".into()));
        assert_eq!(out, [("Game started with a VPN on", "Proton VPN is connected. Disconnect it if online play stutters.".to_string())]);
    }

    #[test]
    fn nothing_when_turned_off_or_nothing_to_say() {
        let mut s = state::Settings::default();
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert!(w.warnings(true, &s, t0, || false, || None).is_empty());
        s.game_warnings = false;
        let mut w = Watch::default();
        assert!(w.warnings(true, &s, t0, || panic!("checked while off"), || panic!("checked while off")).is_empty());
        // Turning warnings on during a game doesn't count as the game starting.
        s.game_warnings = true;
        assert!(w.warnings(true, &s, t0, || true, || None).is_empty());
    }

    #[test]
    fn a_restart_within_half_an_hour_is_not_warned_again() {
        let (s, t0) = (state::Settings::default(), Instant::now());
        let mut w = Watch::default();
        assert_eq!(w.warnings(true, &s, t0, || true, || None).len(), 1);
        w.warnings(false, &s, t0, || true, || None);
        // The VPN came on after the first start, so it hasn't been warned about yet.
        assert_eq!(titles(w.warnings(true, &s, t0 + Duration::from_secs(10 * 60), || true, || Some("vpn".into()))), ["Game started with a VPN on"]);
        w.warnings(false, &s, t0, || true, || None);
        assert!(w.warnings(true, &s, t0 + COOLDOWN, || true, || Some("vpn".into())).is_empty(), "exactly 30 minutes is still too soon");
        w.warnings(false, &s, t0, || true, || None);
        assert_eq!(titles(w.warnings(true, &s, t0 + COOLDOWN + Duration::from_secs(1), || true, || Some("vpn".into()))), ["Game started on battery"]);
    }

    #[test]
    fn no_vpn_words_means_no_vpn_check() {
        assert_eq!(vpn_adapter(""), None);
        assert_eq!(vpn_adapter(" , ,"), None);
        assert_eq!(vpn_adapter("argus-no-such-adapter-name"), None);
    }
}
