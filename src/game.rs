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
        if due(self.vpn_warned) {
            if let Some(name) = vpn_adapter(&settings.vpn_words) {
                self.vpn_warned = Some(Instant::now());
                alert("Game started with a VPN on", &format!("{name} is connected. Disconnect it if online play stutters."));
            }
        }
    }
}
