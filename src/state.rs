use crate::config;
use crate::time::Time;
use serde::{Deserialize, Serialize};
use std::io::Write;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Changed,
    CantCheck,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CheckResult {
    pub id: String,
    pub status: Status,
    pub detail: String,
    #[serde(default)]
    pub items: Vec<String>,
    pub since: Time,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Finding {
    pub time: Time,
    pub text: String,
    #[serde(default)]
    pub dismissed: bool,
}

/// One finished check run, kept a week for Home's timeline.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Run {
    pub time: Time,
    pub problems: u32,
}

/// A check taken out of checks.toml from the Checks tab, kept so it can be added back.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RemovedCheck {
    pub time: Time,
    pub name: String,
    pub toml: String,
}

/// Windows updates installed close together, and what argus found after them until the next restart.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UpdateReport {
    pub installed: Time,
    pub titles: Vec<String>,
    #[serde(default)]
    pub found: Vec<String>,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub dismissed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub interval_minutes: u32,
    pub first_check_delay_seconds: u32,
    pub notifications: bool,
    pub defer_while_gaming: bool,
    pub awake: bool,
    pub awake_until: Option<Time>,
    pub awake_minutes: u32,
    pub awake_screen: bool,
    pub remap_copilot: bool,
    pub game_warnings: bool,
    pub vpn_words: String,
    /// Apps that use the high-performance GPU when plugged in and the power-saving one on battery.
    pub gpu_by_power: Vec<String>,
    /// Of those, the apps that use the discrete GPU on battery too.
    pub gpu_always_discrete: Vec<String>,
    /// And the ones that use the integrated GPU even when plugged in.
    pub gpu_always_integrated: Vec<String>,
    /// winget ids App updates leaves out, Update all included.
    pub winget_skip: Vec<String>,
    /// The window's colour theme, by id (see `ui::THEMES`).
    pub theme: String,
    /// Notifications wait between these hours (local, 0 to 23) and show as one summary afterwards.
    pub quiet_hours: bool,
    pub quiet_from: u8,
    pub quiet_to: u8,
    pub monthly_notice: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interval_minutes: 60,
            first_check_delay_seconds: 120,
            notifications: true,
            defer_while_gaming: true,
            awake: false,
            awake_until: None,
            awake_minutes: 0,
            awake_screen: false,
            remap_copilot: false,
            game_warnings: true,
            vpn_words: "vpn, wireguard".into(),
            gpu_by_power: vec![],
            gpu_always_discrete: vec![],
            gpu_always_integrated: vec![],
            winget_skip: vec![],
            theme: "ink".into(),
            quiet_hours: true,
            quiet_from: 23,
            quiet_to: 8,
            monthly_notice: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct AppState {
    pub settings: Settings,
    pub muted: Vec<String>,
    pub results: Vec<CheckResult>,
    pub findings: Vec<Finding>,
    pub known_startup: Vec<String>,
    pub known_apps: Vec<String>,
    pub known_drivers: std::collections::BTreeMap<String, String>,
    pub known_services: Vec<String>,
    pub known_tasks: Vec<String>,
    pub ignored_leftovers: Vec<String>,
    pub deleted_leftovers: Vec<String>,
    pub last_event_check: Option<Time>,
    pub last_run: Option<Time>,
    pub next_run: Option<Time>,
    pub last_heartbeat: Option<Time>,
    pub last_reminder: Option<Time>,
    pub pause_warned: Option<Time>,
    pub update_checked: Option<Time>,
    pub update_notified: Option<String>,
    pub last_daily_log: Option<crate::time::Date>,
    pub runs_since_heartbeat: u32,
    /// Notifications held back during quiet hours, as "title: line", shown together when they end.
    pub held_notices: Vec<String>,
    /// False only on a new install until the welcome is finished; a state file from before it existed counts as done.
    #[serde(default = "yes")]
    pub setup_done: bool,
    /// Each disk's last health status, so a change can be reported.
    pub disk_health: std::collections::BTreeMap<String, String>,
    /// Values as they were before argus first applied each Optimize tweak, by tweak id; Undo restores them.
    pub tweak_undo: std::collections::BTreeMap<String, Vec<crate::optimize::Saved>>,
    pub update_reports: Vec<UpdateReport>,
    pub removed_checks: Vec<RemovedCheck>,
    /// Removed apps you stopped watching, as they were written in the pattern, so they can be watched again.
    pub unwatched_apps: Vec<String>,
    pub runs: Vec<Run>,
    /// The window's size and whether it was maximised when last closed, to open the same way.
    pub window_size: Option<[f32; 2]>,
    pub window_maximized: bool,
}

impl AppState {
    pub fn is_muted(&self, id: &str) -> bool {
        self.muted.iter().any(|m| m == id)
    }
    pub fn result(&self, id: &str) -> Option<&CheckResult> {
        self.results.iter().find(|r| r.id == id)
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let live = self.results.iter().filter(|r| !self.is_muted(&r.id));
        let (mut ch, mut cc) = (0, 0);
        for r in live {
            match r.status {
                Status::Changed => ch += 1,
                Status::CantCheck => cc += 1,
                Status::Ok => {}
            }
        }
        (ch, cc, self.findings.iter().filter(|f| !f.dismissed).count())
    }
}

fn yes() -> bool {
    true
}

pub fn load() -> AppState {
    let path = config::state_file();
    if let Ok(text) = std::fs::read_to_string(&path) {
        match serde_json::from_str::<AppState>(&text) {
            Ok(s) => return s,
            Err(e) => {
                // Moved aside so the next save can't overwrite it.
                let bad = path.with_file_name(format!("app-state.bad-{}.json", Time::now().format("%Y%m%d-%H%M%S")));
                if std::fs::rename(&path, &bad).is_ok() {
                    log("ERROR", format!("app-state.json was unreadable ({e}), moved to {} and started fresh", bad.display()));
                }
            }
        }
    }
    AppState::default()
}

pub fn save(s: &AppState) -> Result<(), String> {
    let path = config::state_file();
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("could not write state: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("could not save state: {e}"))
}

/// Loads, changes and saves the state while holding the lock, so the tray and the window never overwrite each other.
pub fn update<R>(f: impl FnOnce(&mut AppState) -> R) -> Result<R, String> {
    let _g = Lock::acquire("Local\\argus-state");
    let mut s = load();
    let r = f(&mut s);
    save(&s)?;
    Ok(r)
}

pub fn modified_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(config::state_file()).and_then(|m| m.modified()).ok()
}

pub struct Lock(windows_sys::Win32::Foundation::HANDLE);

impl Lock {
    pub fn acquire(name: &str) -> Lock {
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let w = wide(name);
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, w.as_ptr());
            if !h.is_null() {
                WaitForSingleObject(h, 60_000);
            }
            Lock(h)
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::ReleaseMutex;
        if !self.0.is_null() {
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}

pub struct SingleInstance(windows_sys::Win32::Foundation::HANDLE);

impl SingleInstance {
    pub fn try_new(name: &str) -> Option<SingleInstance> {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let w = wide(name);
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, w.as_ptr());
            if h.is_null() {
                return Some(SingleInstance(h));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(h);
                return None;
            }
            Some(SingleInstance(h))
        }
    }

    pub fn is_running(name: &str) -> bool {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        let w = wide(name);
        unsafe {
            let h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, w.as_ptr());
            if h.is_null() {
                false
            } else {
                CloseHandle(h);
                true
            }
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn log_lines(kind: &str, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let stamp = Time::now().format("%Y-%m-%d %H:%M");
    let path = config::log_file();
    let _g = Lock::acquire("Local\\argus-log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        for l in lines {
            let _ = write!(f, "{stamp}  {kind:<10} {l}\r\n");
        }
    }
    trim_log(&path);
}

pub fn log(kind: &str, line: impl Into<String>) {
    log_lines(kind, &[line.into()]);
}

fn trim_log(path: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > 2200 {
        let keep = lines[lines.len() - 2000..].join("\r\n") + "\r\n";
        let _ = std::fs::write(path, keep);
    }
}

pub fn read_log_tail(max: usize) -> Vec<String> {
    let Ok(bytes) = std::fs::read(config::log_file()) else { return vec![] };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text.lines().map(|l| l.trim_start_matches('\u{feff}').to_string()).collect();
    let start = lines.len().saturating_sub(max);
    lines[start..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_only_on_a_new_install() {
        assert!(!AppState::default().setup_done);
        let old: AppState = serde_json::from_str("{}").unwrap();
        assert!(old.setup_done, "a state file from before the welcome counts as set up");
    }
}
