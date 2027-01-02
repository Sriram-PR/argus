use crate::time::{Dur, Time};
use crate::{awake, checks, config, keys, notify, state};
use std::sync::mpsc;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub const TRAY_MUTEX: &str = "Local\\argus-tray";

#[derive(Clone, Copy, PartialEq)]
pub enum Light {
    Grey,
    Green,
    Amber,
    Red,
}

pub fn light_for(s: &state::AppState) -> Light {
    if s.last_run.is_none() {
        return Light::Grey;
    }
    match s.counts() {
        (ch, _, _) if ch > 0 => Light::Red,
        (_, cc, nf) if cc + nf > 0 => Light::Amber,
        _ => Light::Green,
    }
}

/// A square, like the mark in the window: grey before the first check, white when all is fine,
/// red when something changed back, couldn't be checked, or is new.
pub fn icon_rgba(light: Light, size: u32) -> Vec<u8> {
    icon_rgba_inset(light, size, 1.0)
}

/// The square with `margin` transparent pixels on each side; the window's title bar uses a wide margin.
pub fn icon_rgba_inset(light: Light, size: u32, margin: f32) -> Vec<u8> {
    let (r, g, b) = match light {
        Light::Grey => (110, 110, 112),
        Light::Green => (238, 238, 236),
        Light::Amber | Light::Red => (255, 69, 46),
    };
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    // A one-pixel margin and a dark edge keep the square visible on light taskbars.
    let (lo, hi) = (margin, size as f32 - margin);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let inside = fx > lo && fx < hi && fy > lo && fy < hi;
            let edge = inside && (fx < lo + 1.5 || fx > hi - 1.5 || fy < lo + 1.5 || fy > hi - 1.5);
            let (pr, pg, pb, a) = if !inside {
                (0, 0, 0, 0)
            } else if edge {
                (18, 18, 18, 255)
            } else {
                (r, g, b, 255)
            };
            px.extend_from_slice(&[pr, pg, pb, a]);
        }
    }
    px
}

fn tray_icon(light: Light) -> tray_icon::Icon {
    tray_icon::Icon::from_rgba(icon_rgba(light, 32), 32, 32).expect("icon")
}

fn tooltip(s: &state::AppState) -> String {
    let when = s.last_run.map(|t| t.format("%d %b %H:%M").to_string()).unwrap_or_else(|| "not yet".into());
    let (ch, cc, nf) = s.counts();
    let what = if s.last_run.is_none() {
        "waiting for first check".to_string()
    } else if ch + cc + nf == 0 {
        "all good".to_string()
    } else {
        let mut parts = vec![];
        if ch > 0 {
            parts.push(format!("{ch} changed"))
        }
        if cc > 0 {
            parts.push(format!("{cc} can't check"))
        }
        if nf > 0 {
            parts.push(format!("{nf} new finding(s)"))
        }
        parts.join(", ")
    };
    format!("argus: {what}\nLast check: {when}")
}

pub fn open_window() {
    open_window_at("overview")
}

pub fn open_window_at(tab: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(["--window", tab]).spawn();
    }
}

/// A minimal PNG (stored, uncompressed deflate blocks) of the tray icon, for the notification icon.
pub fn icon_png(light: Light, size: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    let rgba = icon_rgba(light, size);
    let mut raw = Vec::with_capacity(rgba.len() + size as usize);
    for row in rgba.chunks(size as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push((i + 1 == blocks.len()) as u8);
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// Checks are postponed in these states so a PowerShell spawn never causes a hitch mid-game.
fn user_busy() -> bool {
    use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
    let mut st = 0;
    unsafe {
        if SHQueryUserNotificationState(&mut st) != 0 {
            return false;
        }
    }
    // 2 = busy (full-screen app), 3 = full-screen Direct3D game, 4 = presentation mode
    matches!(st, 2..=4)
}

pub fn run() {
    let Some(_instance) = state::SingleInstance::try_new(TRAY_MUTEX) else {
        open_window();
        return;
    };

    let menu = Menu::new();
    let open = MenuItem::new("Open argus", true, None);
    let check = MenuItem::new("Check now", true, None);
    let folder = MenuItem::new("Open data folder", true, None);
    let quit = MenuItem::new("Quit (stop watching)", true, None);
    let aw = AwakeMenu::new();
    let copilot = CheckMenuItem::new("Copilot key as Right Ctrl", true, false, None);
    let _ = menu.append_items(&[&open, &check, &folder, &PredefinedMenuItem::separator(), &aw.menu, &copilot, &PredefinedMenuItem::separator(), &quit]);

    let mut st = state::load();
    let mut applied = awake::Want::Off;
    sync_extras(&st, &aw, &copilot, &mut applied);
    let mut light = light_for(&st);
    let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip(tooltip(&st)).with_icon(tray_icon(light)).build().expect("could not create the tray icon");

    state::log("INFO", "argus started (tray)");
    notify::register_identity();
    if !st.setup_done {
        open_window();
    }
    let (tx, rx) = mpsc::channel::<Result<checks::Outcome, String>>();
    let mut running = false;
    let first_delay = Dur::seconds(st.settings.first_check_delay_seconds as i64);
    let soonest = Time::now() + first_delay;
    let mut next_run = first_run(st.last_run, st.settings.interval_minutes, soonest);
    let _ = state::update(|s| s.next_run = Some(next_run));
    let mut seen_mtime = state::modified_time();
    let mut seen_schedule = (st.last_run, st.settings.interval_minutes);
    let mut last_poll = std::time::Instant::now();
    let mut game = crate::game::Watch::default();
    let mut last_game_poll = std::time::Instant::now();
    let mut last_release = std::time::Instant::now();
    let mut gpu_power: Option<bool> = None;
    let mut gpu_checked = std::time::Instant::now();
    crate::gpu::watch_power_source();

    let start_run = |tx: mpsc::Sender<Result<checks::Outcome, String>>| {
        std::thread::spawn(move || {
            let r = config::load().and_then(|cfg| checks::run(&cfg));
            let _ = tx.send(r);
        });
    };

    loop {
        pump_messages();

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == open.id() {
                open_window();
            } else if ev.id == check.id() && !running {
                running = true;
                start_run(tx.clone());
            } else if ev.id == folder.id() {
                let _ = std::process::Command::new("explorer.exe").arg(config::data_dir()).spawn();
            } else if ev.id == quit.id() {
                state::log("INFO", "argus stopped from the tray menu");
                awake::apply(awake::Want::Off);
                return;
            } else if ev.id == copilot.id() {
                let on = copilot.is_checked();
                let _ = state::update(|s| s.settings.remap_copilot = on);
                state::log("INFO", if on { "Copilot key remap to Right Ctrl turned on" } else { "Copilot key remap turned off" });
                st = state::load();
                sync_extras(&st, &aw, &copilot, &mut applied);
            } else if let Some(change) = aw.change_for(ev.id()) {
                let _ = state::update(|s| change(&mut s.settings));
                st = state::load();
                state::log("INFO", format!("Keep awake: {}", awake::describe(&st.settings, Time::now())));
                sync_extras(&st, &aw, &copilot, &mut applied);
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                open_window();
            }
        }

        if last_game_poll.elapsed().as_secs() >= 5 {
            last_game_poll = std::time::Instant::now();
            game.update(user_busy(), &st.settings);
        }

        // Windows signals a plugged-in/battery switch at once; the minute-by-minute pass covers new app versions
        // (Discord updates often) and any signal that was missed.
        let power_event = crate::gpu::POWER_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed);
        if !st.settings.gpu_by_power.is_empty() && (power_event || gpu_power.is_none() || gpu_checked.elapsed().as_secs() >= 60) {
            let plugged = !crate::game::on_battery();
            let power_changed = gpu_power.is_some_and(|p| p != plugged);
            gpu_power = Some(plugged);
            gpu_checked = std::time::Instant::now();
            let s = &st.settings;
            let changed = crate::gpu::apply(&s.gpu_by_power, &s.gpu_always_discrete, &s.gpu_always_integrated, plugged);
            if !changed.is_empty() {
                let which = if plugged { "discrete" } else { "integrated" };
                state::log("INFO", format!("Graphics: {}", changed.iter().map(|(n, g)| format!("{n} set to the {g} GPU")).collect::<Vec<_>>().join(", ")));
                // Only when an app that follows the power source is open, since it keeps its GPU until restarted.
                if power_changed && s.notifications {
                    let running = crate::leftovers::running_programs();
                    let any_open = s
                        .gpu_by_power
                        .iter()
                        .filter(|e| !s.gpu_always_discrete.contains(e) && !s.gpu_always_integrated.contains(e))
                        .any(|e| crate::gpu::targets(e).iter().any(|t| running.contains(&t.display().to_string().to_lowercase())));
                    if any_open {
                        let source = if plugged { "Plugged in" } else { "On battery" };
                        notify::toast_replacing("gpu", "argus", &format!("{source}: apps set by power source use the {which} GPU. Open ones switch when you reopen them."), "settings");
                    }
                }
            }
        } else if st.settings.gpu_by_power.is_empty() {
            gpu_power = None;
        }

        if last_release.elapsed().as_secs() >= 60 {
            last_release = std::time::Instant::now();
            if st.settings.notifications {
                notify::release_held();
            }
        }

        let now = Time::now();
        if st.update_checked.is_none_or(|t| (now - t).num_hours() >= 24) && !user_busy() {
            let _ = state::update(|s| s.update_checked = Some(now));
            st = state::load();
            std::thread::spawn(|| {
                if let Ok(Some(r)) = crate::update::check() {
                    let mut tell = false;
                    let _ = state::update(|s| {
                        tell = s.update_notified.as_deref() != Some(r.version.as_str());
                        s.update_notified = Some(r.version.clone());
                    });
                    if tell {
                        state::log("UPDATES", format!("argus {} is available", r.version));
                        notify::deliver("argus update", &format!("Version {} is available. Click to see it.", r.version), "settings");
                    }
                }
            });
        }
        if st.settings.awake && awake::wanted(&st.settings, now) == awake::Want::Off {
            let _ = state::update(|s| {
                s.settings.awake = false;
                s.settings.awake_until = None;
            });
            state::log("INFO", "Keep awake: timer ended, off");
            st = state::load();
            sync_extras(&st, &aw, &copilot, &mut applied);
        }
        if !running && now >= next_run {
            if st.settings.defer_while_gaming && user_busy() {
                next_run = now + Dur::minutes(10);
                let _ = state::update(|s| s.next_run = Some(next_run));
            } else {
                running = true;
                start_run(tx.clone());
            }
        }

        if let Ok(r) = rx.try_recv() {
            running = false;
            st = state::load();
            match r {
                Ok(o) => {
                    if st.settings.notifications {
                        notify::for_outcome(&o);
                    }
                }
                Err(e) => {
                    state::log("ERROR", format!("Check run failed: {e}"));
                    if st.settings.notifications {
                        notify::deliver("argus error", &format!("The checks could not run: {e}"), "checks");
                    }
                }
            }
            next_run = Time::now() + Dur::minutes(st.settings.interval_minutes.max(5) as i64);
            let _ = state::update(|s| s.next_run = Some(next_run));
            seen_mtime = None;
        }

        // Pick up changes made by the window (mutes, fixes, settings, its own checks).
        if last_poll.elapsed().as_secs() >= 3 {
            last_poll = std::time::Instant::now();
            let m = state::modified_time();
            if m != seen_mtime {
                seen_mtime = m;
                st = state::load();
                let l = light_for(&st);
                if l != light {
                    light = l;
                    let _ = tray.set_icon(Some(tray_icon(light)));
                }
                let _ = tray.set_tooltip(Some(tooltip(&st)));
                sync_extras(&st, &aw, &copilot, &mut applied);
                // Only on a new run or interval change, so a gaming deferral isn't undone.
                let schedule = (st.last_run, st.settings.interval_minutes);
                if schedule != seen_schedule {
                    seen_schedule = schedule;
                    if let (false, Some(last)) = (running, st.last_run) {
                        next_run = last + Dur::minutes(st.settings.interval_minutes.max(5) as i64);
                        let _ = state::update(|s| s.next_run = Some(next_run));
                    }
                }
            }
        }

        wait_for_messages(250);
    }
}

struct AwakeMenu {
    menu: Submenu,
    off: CheckMenuItem,
    forever: CheckMenuItem,
    timed: Vec<(u32, CheckMenuItem)>,
    screen: CheckMenuItem,
}

type SettingsChange = Box<dyn Fn(&mut state::Settings)>;

impl AwakeMenu {
    fn new() -> Self {
        let off = CheckMenuItem::new("Off", true, true, None);
        let forever = CheckMenuItem::new("Until turned off", true, false, None);
        let timed: Vec<(u32, CheckMenuItem)> =
            [(30, "For 30 minutes"), (60, "For 1 hour"), (120, "For 2 hours"), (240, "For 4 hours")].into_iter().map(|(m, label)| (m, CheckMenuItem::new(label, true, false, None))).collect();
        let screen = CheckMenuItem::new("Keep screen on too", true, false, None);
        let menu = Submenu::new("Keep awake", true);
        let _ = menu.append_items(&[&off, &forever]);
        for (_, item) in &timed {
            let _ = menu.append(item);
        }
        let _ = menu.append_items(&[&PredefinedMenuItem::separator(), &screen]);
        AwakeMenu { menu, off, forever, timed, screen }
    }

    fn change_for(&self, id: &tray_icon::menu::MenuId) -> Option<SettingsChange> {
        if id == self.off.id() {
            return Some(Box::new(|s| {
                s.awake = false;
                s.awake_until = None;
            }));
        }
        if id == self.forever.id() {
            return Some(Box::new(|s| {
                s.awake = true;
                s.awake_until = None;
                s.awake_minutes = 0;
            }));
        }
        if id == self.screen.id() {
            return Some(Box::new(|s| s.awake_screen = !s.awake_screen));
        }
        let (mins, _) = self.timed.iter().find(|(_, item)| item.id() == id)?;
        let mins = *mins;
        Some(Box::new(move |s| {
            s.awake = true;
            s.awake_until = Some(Time::now() + Dur::minutes(mins as i64));
            s.awake_minutes = mins;
        }))
    }
}

fn sync_extras(st: &state::AppState, aw: &AwakeMenu, copilot: &CheckMenuItem, applied: &mut awake::Want) {
    let s = &st.settings;
    let want = awake::wanted(s, Time::now());
    if want != *applied {
        awake::apply(want);
        *applied = want;
    }
    let on = want != awake::Want::Off;
    aw.off.set_checked(!on);
    aw.forever.set_checked(on && s.awake_until.is_none());
    for (mins, item) in &aw.timed {
        item.set_checked(on && s.awake_until.is_some() && s.awake_minutes == *mins);
    }
    aw.screen.set_checked(s.awake_screen);
    aw.menu.set_text(match &s.awake_until {
        Some(u) if on => format!("Keep awake (until {})", u.format("%H:%M")),
        _ if on => "Keep awake (on)".to_string(),
        _ => "Keep awake".to_string(),
    });

    copilot.set_checked(s.remap_copilot);
    keys::REMAP_ON.store(s.remap_copilot, std::sync::atomic::Ordering::Relaxed);
    if s.remap_copilot {
        keys::start_remap_thread();
    }
}

pub fn pump_messages() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn wait_for_messages(ms: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};
    unsafe {
        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, ms, QS_ALLINPUT);
    }
}

/// One interval after the last check, so restarting doesn't check early, but never before `soonest`.
fn first_run(last_run: Option<Time>, interval_minutes: u32, soonest: Time) -> Time {
    let interval = Dur::minutes(interval_minutes.max(5) as i64);
    last_run.map(|l| l + interval).filter(|n| *n > soonest).unwrap_or(soonest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{Dur, Time};

    #[test]
    fn first_run_follows_the_last_check() {
        let at = |m| Time::local(2027, 1, 1, 12, m, 0);
        assert_eq!(first_run(Some(at(0)), 60, at(20)), at(0) + Dur::hours(1));
        assert_eq!(first_run(Some(at(0)), 15, at(20)), at(20));
        assert_eq!(first_run(None, 60, at(20)), at(20));
        assert_eq!(first_run(Some(at(0)), 1, at(2)), at(5));
    }

    fn state(last_run: bool, results: &[(&str, state::Status)], findings: &[bool]) -> state::AppState {
        let t = Time::local(2027, 1, 1, 12, 0, 0);
        state::AppState {
            last_run: last_run.then_some(t),
            results: results.iter().map(|(id, status)| state::CheckResult { id: id.to_string(), status: *status, detail: String::new(), items: vec![], since: t }).collect(),
            findings: findings.iter().map(|&dismissed| state::Finding { time: t, text: "f".into(), dismissed }).collect(),
            ..Default::default()
        }
    }

    fn pixel(px: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        px[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn light_follows_the_results() {
        use state::Status::*;
        assert!(light_for(&state(false, &[("a", Changed)], &[false])) == Light::Grey);
        assert!(light_for(&state(true, &[], &[])) == Light::Green);
        assert!(light_for(&state(true, &[("a", Ok)], &[true])) == Light::Green);
        assert!(light_for(&state(true, &[("a", CantCheck)], &[])) == Light::Amber);
        assert!(light_for(&state(true, &[], &[false])) == Light::Amber);
        assert!(light_for(&state(true, &[("a", CantCheck), ("b", Changed)], &[false])) == Light::Red);
    }

    #[test]
    fn muted_checks_dont_light_the_icon() {
        let mut s = state(true, &[("a", state::Status::Changed)], &[]);
        s.muted.push("a".into());
        assert!(light_for(&s) == Light::Green);
    }

    #[test]
    fn icon_colour_per_light() {
        let centre = |l| pixel(&icon_rgba(l, 32), 32, 16, 16);
        assert_eq!(centre(Light::Grey), [110, 110, 112, 255]);
        assert_eq!(centre(Light::Green), [238, 238, 236, 255]);
        assert_eq!(centre(Light::Amber), [255, 69, 46, 255]);
        assert_eq!(centre(Light::Red), [255, 69, 46, 255]);
    }

    #[test]
    fn icon_has_a_clear_margin_and_dark_edge() {
        for size in [16, 32, 64] {
            let px = icon_rgba(Light::Green, size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            assert_eq!(pixel(&px, size, 0, 0)[3], 0);
            assert_eq!(pixel(&px, size, size - 1, size / 2)[3], 0);
            assert_eq!(pixel(&px, size, 1, size / 2), [18, 18, 18, 255]);
            assert_eq!(pixel(&px, size, size / 2, size - 2), [18, 18, 18, 255]);
        }
        let px = icon_rgba_inset(Light::Red, 64, 16.0);
        assert_eq!(pixel(&px, 64, 15, 32)[3], 0);
        assert_eq!(pixel(&px, 64, 16, 32), [18, 18, 18, 255]);
        assert_eq!(pixel(&px, 64, 32, 32), [255, 69, 46, 255]);
    }

    #[test]
    fn tooltip_says_what_needs_a_look() {
        use state::Status::*;
        assert_eq!(tooltip(&state(false, &[], &[])), "argus: waiting for first check\nLast check: not yet");
        let when = Time::local(2027, 1, 1, 12, 0, 0).format("%d %b %H:%M");
        assert_eq!(tooltip(&state(true, &[("a", Ok)], &[true])), format!("argus: all good\nLast check: {when}"));
        assert_eq!(tooltip(&state(true, &[("a", Changed), ("b", Changed), ("c", CantCheck)], &[false])), format!("argus: 2 changed, 1 can't check, 1 new finding(s)\nLast check: {when}"));
        assert_eq!(tooltip(&state(true, &[("c", CantCheck)], &[])), format!("argus: 1 can't check\nLast check: {when}"));
    }

    #[test]
    fn icon_png_holds_the_icon_pixels() {
        // 128 px makes more than one stored deflate block.
        let size = 128u32;
        let png = icon_png(Light::Red, size);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[16..20], &size.to_be_bytes());
        assert_eq!(&png[20..24], &size.to_be_bytes());
        // The IEND chunk and its well-known CRC.
        assert_eq!(&png[png.len() - 12..], &[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let z = &png[41..41 + idat_len];
        let (mut raw, mut i) = (vec![], 2);
        loop {
            let last = z[i] == 1;
            let len = u16::from_le_bytes([z[i + 1], z[i + 2]]) as usize;
            assert_eq!(u16::from_le_bytes([z[i + 3], z[i + 4]]), !(len as u16));
            raw.extend_from_slice(&z[i + 5..i + 5 + len]);
            i += 5 + len;
            if last {
                break;
            }
        }
        assert_eq!(z.len(), i + 4);
        let rgba = icon_rgba(Light::Red, size);
        let rows: Vec<u8> = rgba.chunks(size as usize * 4).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
        assert_eq!(raw, rows);
    }
}
