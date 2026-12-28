use crate::checks::Outcome;
use crate::state;
use tauri_winrt_notification::{Duration, Toast};

pub fn toast(title: &str, lines: &[String]) {
    let mut body: Vec<String> = lines.iter().take(3).cloned().collect();
    if lines.len() > 3 {
        body.push(format!("...and {} more", lines.len() - 3));
    }
    let res = Toast::new(Toast::POWERSHELL_APP_ID)
        .title(title)
        .text1(&body.join("\n"))
        .text2("Open the watchdog from the tray icon for details.")
        .duration(Duration::Long)
        .show();
    if let Err(e) = res {
        state::log("CANTCHECK", format!("Could not show a notification: {e}"));
    }
}

pub fn for_outcome(o: &Outcome) {
    let alerts: Vec<String> = o.new_issues.iter().chain(o.new_findings.iter()).cloned().collect();
    if !alerts.is_empty() {
        toast(&format!("Watchdog: {} change(s) found", alerts.len()), &alerts);
    } else if !o.new_cant.is_empty() {
        toast(&format!("Watchdog: couldn't check {} item(s)", o.new_cant.len()), &o.new_cant);
    } else if o.remind {
        toast(&format!("Watchdog reminder: {} issue(s) still open", o.open_issues.len()), &o.open_issues);
    }
    if let Some(text) = &o.pause_notice {
        toast("Windows Update", &[text.clone(), "Extend the pause in Settings > Windows Update if you're not ready to update.".into()]);
    }
    if let Some((runs, found)) = o.heartbeat {
        toast(
            "Watchdog is still running",
            &[format!("Checks run in the last 30 days: {runs}"), format!("Findings in the last 30 days: {found}"), "You get this notice about once a month.".into()],
        );
    }
}
