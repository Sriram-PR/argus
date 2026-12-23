use crate::{checks, config, notify, state};
use chrono::Local;
use std::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub const TRAY_MUTEX: &str = "Local\\SettingsWatchdogTray";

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

pub fn icon_rgba(light: Light, size: u32) -> Vec<u8> {
    let (r, g, b) = match light {
        Light::Grey => (110, 110, 110),
        Light::Green => (215, 215, 215),
        Light::Amber => (232, 98, 72),
        Light::Red => (232, 98, 72),
    };
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    let c = (size as f32 - 1.0) / 2.0;
    let rad = size as f32 / 2.0 - 1.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let a = (rad - d + 0.5).clamp(0.0, 1.0);
            // Dark ring so the dot keeps its edge on light taskbars.
            let ring = d > rad - 3.0 && d < rad - 1.5;
            let (pr, pg, pb) = if ring { (18, 18, 18) } else { (r, g, b) };
            px.extend_from_slice(&[pr, pg, pb, (a * 255.0) as u8]);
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
        if ch > 0 { parts.push(format!("{ch} changed")) }
        if cc > 0 { parts.push(format!("{cc} can't check")) }
        if nf > 0 { parts.push(format!("{nf} new finding(s)")) }
        parts.join(", ")
    };
    format!("Settings watchdog: {what}\nLast check: {when}")
}

pub fn open_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--window").spawn();
    }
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
    matches!(st, 2 | 3 | 4)
}

pub fn run() {
    let Some(_instance) = state::SingleInstance::try_new(TRAY_MUTEX) else {
        open_window();
        return;
    };

    let menu = Menu::new();
    let open = MenuItem::new("Open watchdog", true, None);
    let check = MenuItem::new("Check now", true, None);
    let folder = MenuItem::new("Open data folder", true, None);
    let quit = MenuItem::new("Quit (stop watching)", true, None);
    let _ = menu.append_items(&[&open, &check, &folder, &PredefinedMenuItem::separator(), &quit]);

    let mut st = state::load();
    let mut light = light_for(&st);
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(tooltip(&st))
        .with_icon(tray_icon(light))
        .build()
        .expect("could not create the tray icon");

    state::log("INFO", "Watchdog app started (tray)");
    let (tx, rx) = mpsc::channel::<Result<checks::Outcome, String>>();
    let mut running = false;
    let first_delay = chrono::Duration::seconds(st.settings.first_check_delay_seconds as i64);
    let mut next_run = Local::now() + first_delay;
    let _ = state::update(|s| s.next_run = Some(next_run));
    let mut seen_mtime = state::modified_time();
    let mut last_poll = std::time::Instant::now();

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
                state::log("INFO", "Watchdog app stopped from the tray menu");
                return;
            }
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                open_window();
            }
        }

        let now = Local::now();
        if !running && now >= next_run {
            if st.settings.defer_while_gaming && user_busy() {
                next_run = now + chrono::Duration::minutes(10);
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
                        notify::toast("Watchdog error", &["The checks could not run.".into(), e]);
                    }
                }
            }
            next_run = Local::now() + chrono::Duration::minutes(st.settings.interval_minutes.max(5) as i64);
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
                if let Some(n) = st.next_run {
                    if !running && n < next_run {
                        next_run = n;
                    }
                }
            }
        }

        wait_for_messages(250);
    }
}

fn pump_messages() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn wait_for_messages(ms: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};
    unsafe {
        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, ms, QS_ALLINPUT);
    }
}
