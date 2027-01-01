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
        // Windows queues a second notice from the same app behind one still on screen, so the old one is
        // taken down first and the new state shows at once.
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

pub fn for_outcome(o: &Outcome) {
    let alerts: Vec<String> = o.new_issues.iter().chain(o.new_findings.iter()).cloned().collect();
    if !alerts.is_empty() {
        let tab = if o.new_issues.is_empty() { "findings" } else { "checks" };
        toast(&format!("argus: {} new", alerts.len()), &summary(&alerts), tab);
    } else if !o.new_cant.is_empty() {
        toast(&format!("argus: can't check {}", o.new_cant.len()), &summary(&o.new_cant), "checks");
    } else if o.remind {
        toast(&format!("argus: {} still changed", o.open_issues.len()), &summary(&o.open_issues), "checks");
    }
    if !o.update_reports.is_empty() {
        toast("Windows Update report", &summary(&o.update_reports), "findings");
    }
    if let Some(text) = &o.pause_notice {
        toast("Windows Update", text, "maintenance");
    }
    if let Some((runs, found)) = o.heartbeat {
        toast("argus is still running", &format!("{runs} checks and {found} findings in the last 30 days"), "checks");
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
