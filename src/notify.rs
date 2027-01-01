use crate::checks::Outcome;
use crate::{config, state, tray};

const APP_ID: &str = "argus";
pub const PROTOCOL: &str = "argus";

/// Gives notifications the app's own name and icon, and registers argus: links. A click opens
/// the link, so it works even after the process that sent the notification has exited.
pub fn register_identity() {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let icon = config::data_dir().join("icon.png");
    let _ = std::fs::write(&icon, tray::icon_png(tray::Light::Green, 64));
    if let Ok((k, _)) = hkcu.create_subkey(format!(r"Software\Classes\AppUserModelId\{APP_ID}")) {
        let _ = k.set_value("DisplayName", &crate::ui::TITLE);
        let _ = k.set_value("IconUri", &icon.display().to_string());
    }
    let Ok(exe) = std::env::current_exe() else { return };
    if let Ok((k, _)) = hkcu.create_subkey(format!(r"Software\Classes\{PROTOCOL}")) {
        let _ = k.set_value("", &format!("URL:{}", crate::ui::TITLE));
        let _ = k.set_value("URL Protocol", &"");
        if let Ok((cmd, _)) = k.create_subkey(r"shell\open\command") {
            let _ = cmd.set_value("", &format!("\"{}\" --window \"%1\"", exe.display()));
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn show(title: &str, line: &str, tab: &str, tag: Option<&str>) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    let xml = format!(
        r#"<toast launch="{PROTOCOL}:{tab}" activationType="protocol"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        xml_escape(title),
        xml_escape(line)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    if let Some(tag) = tag {
        // Windows queues a second notice behind one still on screen, so the old one is taken down first.
        let (tag, group, app) = (HSTRING::from(tag), HSTRING::from(APP_ID), HSTRING::from(APP_ID));
        let _ = ToastNotificationManager::History()?.RemoveGroupedTagWithId(&tag, &group, &app);
        toast.SetTag(&tag)?;
        toast.SetGroup(&group)?;
    }
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
}

/// Text after the first ", runs " or similar detail is dropped: the window has it.
fn short(s: &str) -> String {
    let head = s.split(", runs ").next().unwrap_or(s);
    let head = head.split(" (script ").next().unwrap_or(head);
    if head.chars().count() > 70 {
        format!("{}…", head.chars().take(69).collect::<String>())
    } else {
        head.to_string()
    }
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
    if let Err(e) = show(title, line, tab, None) {
        state::log("CANTCHECK", format!("Could not show a notification: {e}"));
    }
}

/// A notice that replaces the previous one with the same `tag` instead of waiting behind it.
pub fn toast_replacing(tag: &str, title: &str, line: &str, tab: &str) {
    if let Err(e) = show(title, line, tab, Some(tag)) {
        state::log("CANTCHECK", format!("Could not show a notification: {e}"));
    }
}

/// Whether `hour` (local, 0 to 23) falls in the quiet hours, which may run past midnight.
pub fn is_quiet(s: &state::Settings, hour: u8) -> bool {
    if !s.quiet_hours || s.quiet_from == s.quiet_to {
        return false;
    }
    if s.quiet_from < s.quiet_to {
        (s.quiet_from..s.quiet_to).contains(&hour)
    } else {
        hour >= s.quiet_from || hour < s.quiet_to
    }
}

fn local_hour() -> u8 {
    crate::time::Time::now().format("%H").parse().unwrap_or(12)
}

/// Shows a notification, or holds it for after quiet hours.
pub fn deliver(title: &str, line: &str, tab: &str) {
    if is_quiet(&state::load().settings, local_hour()) {
        let held = format!("{title}: {line}");
        let _ = state::update(|s| s.held_notices.push(held));
        state::log("INFO", format!("Quiet hours: held a notification ({title})"));
        return;
    }
    toast(title, line, tab);
}

/// After quiet hours, shows what was held as one notification.
pub fn release_held() {
    let st = state::load();
    if st.held_notices.is_empty() || is_quiet(&st.settings, local_hour()) {
        return;
    }
    let mut held = vec![];
    let _ = state::update(|s| held = std::mem::take(&mut s.held_notices));
    if !held.is_empty() {
        toast(&format!("argus: {} during quiet hours", held.len()), &summary(&held), "checks");
    }
}

/// One notification per check: the most important thing as the headline, the rest named after it.
pub fn for_outcome(o: &Outcome) {
    let monthly = state::load().settings.monthly_notice;
    let mut parts: Vec<(String, String, &str)> = vec![];
    let alerts: Vec<String> = o.new_issues.iter().chain(o.new_findings.iter()).cloned().collect();
    if !alerts.is_empty() {
        parts.push((format!("argus: {} new", alerts.len()), summary(&alerts), if o.new_issues.is_empty() { "findings" } else { "checks" }));
    } else if !o.new_cant.is_empty() {
        parts.push((format!("argus: can't check {}", o.new_cant.len()), summary(&o.new_cant), "checks"));
    } else if o.remind {
        parts.push((format!("argus: {} still changed", o.open_issues.len()), summary(&o.open_issues), "checks"));
    }
    if !o.update_reports.is_empty() {
        parts.push(("Windows Update report".into(), summary(&o.update_reports), "findings"));
    }
    if let Some(text) = &o.pause_notice {
        parts.push(("Windows Update".into(), text.clone(), "system"));
    }
    if let (Some((runs, found)), true) = (o.heartbeat, monthly) {
        parts.push(("argus is still running".into(), format!("{runs} checks and {found} findings in the last 30 days"), "checks"));
    }
    let Some((title, line, tab)) = parts.first().cloned() else { return };
    let also: Vec<&str> = parts[1..].iter().map(|p| p.0.as_str()).collect();
    let line = if also.is_empty() { line } else { format!("{line} · also: {}", also.join(", ")) };
    deliver(&title, &line, tab);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_can_run_past_midnight() {
        let mut s = state::Settings::default();
        assert!(is_quiet(&s, 23) && is_quiet(&s, 3) && !is_quiet(&s, 8) && !is_quiet(&s, 22));
        (s.quiet_from, s.quiet_to) = (13, 15);
        assert!(is_quiet(&s, 14) && !is_quiet(&s, 15) && !is_quiet(&s, 12));
        s.quiet_hours = false;
        assert!(!is_quiet(&s, 14));
    }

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
