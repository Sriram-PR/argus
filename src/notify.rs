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

/// Shows a notification, or holds it for after quiet hours. While the argus window is the one in
/// front, it's passed to the window instead, which shows it as a toast of its own.
pub fn deliver(title: &str, line: &str, tab: &str) {
    if window_in_front() {
        let _ = state::update(|s| s.window_notices.push(format!("{title}: {line}")));
        return;
    }
    if is_quiet(&state::load().settings, local_hour()) {
        let held = format!("{title}: {line}");
        let _ = state::update(|s| s.held_notices.push(held));
        state::log("INFO", format!("Quiet hours: held a notification ({title})"));
        return;
    }
    toast(title, line, tab);
}

/// True while the window in front is argus's own: titled argus and run from this same exe.
fn window_in_front() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() {
            return false;
        }
        let mut title = [0u16; 32];
        let n = GetWindowTextW(h, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
        if String::from_utf16_lossy(&title[..n]) != crate::ui::TITLE {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return false;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(p);
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ok && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase() == exe
    }
}

/// After quiet hours, shows what was held as one notification.
pub fn release_held() {
    let st = state::load();
    if st.held_notices.is_empty() || is_quiet(&st.settings, local_hour()) {
        return;
    }
    let mut held = vec![];
    let _ = state::update(|s| held = std::mem::take(&mut s.held_notices));
    if !held.is_empty() && window_in_front() {
        let line = format!("argus: {} during quiet hours: {}", held.len(), summary(&held));
        let _ = state::update(|s| s.window_notices.push(line));
    } else if !held.is_empty() {
        toast(&format!("argus: {} during quiet hours", held.len()), &summary(&held), "checks");
    }
}

/// One notification per check: the most important thing as the headline, the rest named after it.
pub fn for_outcome(o: &Outcome) {
    if let Some((title, line, tab)) = compose(o, state::load().settings.monthly_notice) {
        deliver(&title, &line, tab);
    }
}

/// The title, line and tab of the notification for `o`, if it calls for one.
pub fn compose(o: &Outcome, monthly: bool) -> Option<(String, String, &'static str)> {
    let mut parts: Vec<(String, String, &'static str)> = vec![];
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
    let (title, line, tab) = parts.first().cloned()?;
    let also: Vec<&str> = parts[1..].iter().map(|p| p.0.as_str()).collect();
    let line = if also.is_empty() { line } else { format!("{line} · also: {}", also.join(", ")) };
    Some((title, line, tab))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_can_run_past_midnight() {
        let mut s = state::Settings::default();
        assert!(is_quiet(&s, 23) && is_quiet(&s, 0) && is_quiet(&s, 7) && !is_quiet(&s, 8) && !is_quiet(&s, 22));
        (s.quiet_from, s.quiet_to) = (13, 15);
        assert!(is_quiet(&s, 13) && is_quiet(&s, 14) && !is_quiet(&s, 15) && !is_quiet(&s, 12));
        (s.quiet_from, s.quiet_to) = (0, 6);
        assert!(is_quiet(&s, 0) && is_quiet(&s, 5) && !is_quiet(&s, 6) && !is_quiet(&s, 23));
        s.quiet_hours = false;
        assert!(!is_quiet(&s, 3));
    }

    #[test]
    fn same_start_and_end_is_never_quiet() {
        let mut s = state::Settings::default();
        (s.quiet_from, s.quiet_to) = (22, 22);
        assert!((0..24).all(|h| !is_quiet(&s, h)));
    }

    #[test]
    fn one_line_summary() {
        let items = vec![
            r"New service: Steam Client Service (manual), runs C:\Program Files (x86)\Common Files\Steam\steamservice.exe, signed by Valve Corp.".to_string(),
            r"New scheduled task: \FxSound\Update (enabled), runs C:\x.exe".to_string(),
        ];
        assert_eq!(summary(&items), "New service: Steam Client Service (manual) · +1 more");
        assert_eq!(summary(&items[1..]), r"New scheduled task: \FxSound\Update (enabled)");
        assert_eq!(summary(&[]), "");
        assert_eq!(short("Startup script added (script C:\\x.ps1)"), "Startup script added");
    }

    #[test]
    fn long_lines_are_cut_by_characters() {
        assert_eq!(short(&"x".repeat(70)), "x".repeat(70));
        let cut = short(&"é".repeat(200));
        assert_eq!(cut.chars().count(), 70);
        assert!(cut.ends_with("é…"));
    }

    #[test]
    fn xml_special_characters_are_escaped() {
        assert_eq!(xml_escape(r#"AT&T <VPN> "on""#), "AT&amp;T &lt;VPN&gt; &quot;on&quot;");
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn nothing_new_means_no_notification() {
        assert_eq!(compose(&Outcome::default(), true), None);
        assert_eq!(compose(&Outcome { open_issues: strings(&["a"]), ..Default::default() }, true), None, "still changed, but no reminder due");
        assert_eq!(compose(&Outcome { heartbeat: Some((100, 2)), ..Default::default() }, false), None, "monthly notice turned off");
    }

    #[test]
    fn changes_and_findings_are_the_headline() {
        let o = Outcome {
            new_issues: strings(&["Game Mode turned off"]),
            new_findings: strings(&["New service: X (manual), runs C:\\x.exe"]),
            new_cant: strings(&["c"]),
            remind: true,
            ..Default::default()
        };
        let (title, line, tab) = compose(&o, true).unwrap();
        assert_eq!((title.as_str(), line.as_str(), tab), ("argus: 2 new", "Game Mode turned off · +1 more", "checks"));
        let o = Outcome { new_findings: strings(&["New service: X (manual), runs C:\\x.exe"]), ..Default::default() };
        assert_eq!(compose(&o, true), Some(("argus: 1 new".into(), "New service: X (manual)".into(), "findings")));
    }

    #[test]
    fn can_t_check_comes_before_a_reminder() {
        let o = Outcome { new_cant: strings(&["a", "b"]), open_issues: strings(&["x"]), remind: true, ..Default::default() };
        assert_eq!(compose(&o, true).unwrap().0, "argus: can't check 2");
        let o = Outcome { open_issues: strings(&["x"]), remind: true, ..Default::default() };
        assert_eq!(compose(&o, true), Some(("argus: 1 still changed".into(), "x".into(), "checks")));
    }

    #[test]
    fn the_rest_are_named_after_the_headline() {
        let o = Outcome {
            new_issues: strings(&["Game Mode turned off"]),
            update_reports: strings(&["KB1 installed"]),
            pause_notice: Some("Windows Update pause ends Fri 08 Jan 12:00".into()),
            heartbeat: Some((100, 2)),
            ..Default::default()
        };
        let line = compose(&o, true).unwrap().1;
        assert_eq!(line, "Game Mode turned off · also: Windows Update report, Windows Update, argus is still running");
        let o = Outcome { pause_notice: Some("Windows Update pause ended Fri 08 Jan 12:00".into()), heartbeat: Some((100, 2)), ..Default::default() };
        assert_eq!(compose(&o, false), Some(("Windows Update".into(), "Windows Update pause ended Fri 08 Jan 12:00".into(), "system")));
        let o = Outcome { heartbeat: Some((100, 2)), ..Default::default() };
        assert_eq!(compose(&o, true).unwrap().1, "100 checks and 2 findings in the last 30 days");
    }
}
