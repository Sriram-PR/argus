use crate::checks::Outcome;
use crate::{config, state, tray};
use tauri_winrt_notification::{Duration, Toast};

const APP_ID: &str = "SettingsWatchdog";

/// Registers the app's own notification name and icon, so notifications aren't shown as
/// "Windows PowerShell" and clicks come back to this process.
pub fn register_identity() {
    use winreg::enums::HKEY_CURRENT_USER;
    let icon = config::data_dir().join("icon.png");
    let _ = std::fs::write(&icon, tray::icon_png(tray::Light::Green, 64));
    if let Ok((k, _)) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}")) {
        let _ = k.set_value("DisplayName", &crate::ui::TITLE);
        let _ = k.set_value("IconUri", &icon.display().to_string());
    }
}

/// Text after the first ", runs " or similar detail is dropped: the window has it.
fn short(s: &str) -> String {
    let head = s.split(", runs ").next().unwrap_or(s);
    let head = head.split(" (script ").next().unwrap_or(head);
    if head.chars().count() > 70 { format!("{}…", head.chars().take(69).collect::<String>()) } else { head.to_string() }
}

fn summary(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => short(one),
        [first, rest @ ..] => format!("{} · +{} more", short(first), rest.len()),
    }
}

/// `tab` is the window tab a click opens.
pub fn toast(title: &str, line: &str, tab: &str) {
    let tab = tab.to_string();
    let res = Toast::new(APP_ID)
        .title(title)
        .text1(line)
        .duration(Duration::Long)
        .launch(&tab)
        .on_activated(move |arg| {
            tray::open_window_at(arg.as_deref().unwrap_or(&tab));
            Ok(())
        })
        .show();
    if let Err(e) = res {
        state::log("CANTCHECK", format!("Could not show a notification: {e}"));
    }
}

pub fn for_outcome(o: &Outcome) {
    let alerts: Vec<String> = o.new_issues.iter().chain(o.new_findings.iter()).cloned().collect();
    if !alerts.is_empty() {
        let tab = if o.new_issues.is_empty() { "findings" } else { "checks" };
        toast(&format!("Watchdog: {} new", alerts.len()), &summary(&alerts), tab);
    } else if !o.new_cant.is_empty() {
        toast(&format!("Watchdog: can't check {}", o.new_cant.len()), &summary(&o.new_cant), "checks");
    } else if o.remind {
        toast(&format!("Watchdog: {} still changed", o.open_issues.len()), &summary(&o.open_issues), "checks");
    }
    if let Some(text) = &o.pause_notice {
        toast("Windows Update", text, "maintenance");
    }
    if let Some((runs, found)) = o.heartbeat {
        toast("Watchdog is still running", &format!("{runs} checks and {found} findings in the last 30 days"), "checks");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_summary() {
        let items = vec![
            r"New service: Steam Client Service (manual), runs C:\Program Files (x86)\Common Files\Steam\steamservice.exe, signed by Valve Corp.".to_string(),
            r"New scheduled task: \FxSound\Update (enabled), runs C:\x.exe".to_string(),
        ];
        assert_eq!(summary(&items), "New service: Steam Client Service (manual) · +1 more");
        assert_eq!(summary(&items[1..]), r"New scheduled task: \FxSound\Update (enabled)");
        assert!(short(&"x".repeat(200)).chars().count() == 70);
    }
}
