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
            theme: "paper".into(),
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
    /// Worth undoing entries you said are deliberate, by their key.
    pub ignored_harmful: Vec<String>,
    /// When Check last read the boot options and what it said, since reading them needs admin.
    pub boot_checked: Option<(Time, String)>,
    /// Portable programs hidden from Apps, by their own folder or file.
    pub ignored_portable: Vec<String>,
    pub deleted_leftovers: Vec<String>,
    pub last_event_check: Option<Time>,
    pub last_run: Option<Time>,
    pub next_run: Option<Time>,
    pub last_heartbeat: Option<Time>,
    pub last_reminder: Option<Time>,
    pub pause_warned: Option<Time>,
    pub update_checked: Option<Time>,
    pub update_notified: Option<String>,
    /// The version Not now was pressed for, so the window's update line stays away until a newer one.
    pub update_dismissed: Option<String>,
    pub last_daily_log: Option<crate::time::Date>,
    pub runs_since_heartbeat: u32,
    /// Notifications held back during quiet hours, as "title: line", shown together when they end.
    pub held_notices: Vec<String>,
    /// Notifications the tray passed to the argus window because it was in front, for it to show
    /// as its own toasts; the window takes them as it reads the state.
    pub window_notices: Vec<String>,
    /// False only on a new install until the welcome is finished; a state file from before it existed counts as done.
    #[serde(default = "yes")]
    pub setup_done: bool,
    /// Each disk's last health status, so a change can be reported.
    pub disk_health: std::collections::BTreeMap<String, String>,
    /// Values as they were before argus first applied each tweak, by tweak id; Undo restores them.
    pub tweak_undo: std::collections::BTreeMap<String, Vec<crate::optimize::Saved>>,
    /// When each tweak's values in `tweak_undo` were saved.
    pub tweak_saved_at: std::collections::BTreeMap<String, Time>,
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
    let (s, problem) = load_from(&config::state_file());
    if let Some(p) = problem {
        log("ERROR", p);
    }
    s
}

/// The state in this file, or a fresh one. An unreadable file is moved aside and the returned text says where.
fn load_from(path: &std::path::Path) -> (AppState, Option<String>) {
    if let Ok(text) = std::fs::read_to_string(path) {
        match serde_json::from_str::<AppState>(&text) {
            Ok(s) => return (s, None),
            Err(e) => {
                // Moved aside so the next save can't overwrite it.
                let bad = path.with_file_name(format!("app-state.bad-{}.json", Time::now().format("%Y%m%d-%H%M%S")));
                if std::fs::rename(path, &bad).is_ok() {
                    return (AppState::default(), Some(format!("app-state.json was unreadable ({e}), moved to {} and started fresh", bad.display())));
                }
            }
        }
    }
    (AppState::default(), None)
}

pub fn save(s: &AppState) -> Result<(), String> {
    save_to(&config::state_file(), s)
}

fn save_to(path: &std::path::Path, s: &AppState) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| format!("could not write state: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("could not save state: {e}"))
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
    tail(&bytes, max)
}

fn tail(bytes: &[u8], max: usize) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<String> = text.lines().map(|l| l.trim_start_matches('\u{feff}').to_string()).collect();
    let start = lines.len().saturating_sub(max);
    lines[start..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("argus-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn welcome_only_on_a_new_install() {
        assert!(!AppState::default().setup_done);
        let old: AppState = serde_json::from_str("{}").unwrap();
        assert!(old.setup_done, "a state file from before the welcome counts as set up");
    }

    #[test]
    fn settings_defaults() {
        let s = Settings::default();
        assert_eq!((s.interval_minutes, s.first_check_delay_seconds), (60, 120));
        assert_eq!((s.quiet_hours, s.quiet_from, s.quiet_to), (true, 23, 8));
        assert_eq!((s.theme.as_str(), s.vpn_words.as_str()), ("paper", "vpn, wireguard"));
        assert!(s.notifications && s.defer_while_gaming && s.game_warnings && s.monthly_notice);
        assert!(!s.awake && s.awake_until.is_none() && !s.awake_screen && !s.remap_copilot);
    }

    #[test]
    fn older_partial_state_keeps_its_data() {
        // Written before quiet hours, themes and several lists existed, with a field since removed.
        let old = r#"{
            "settings": { "interval_minutes": 30, "notifications": false, "gone_setting": 1 },
            "muted": ["disk-c"],
            "results": [{ "id": "a", "status": "Changed", "detail": "d", "since": "2026-12-31T18:51:22.157601800+11:00" }],
            "findings": [{ "time": "2026-12-31T07:51:22Z", "text": "new app" }],
            "update_reports": [{ "installed": "2026-12-30T10:00:00Z", "titles": ["KB1"] }],
            "known_drivers": { "x.sys": "1.0" },
            "last_daily_log": "2026-12-31",
            "tweak_undo": { "t": [{ "path": "HKCU\\X", "name": "v", "value": null }] }
        }"#;
        let s: AppState = serde_json::from_str(old).unwrap();
        assert_eq!((s.settings.interval_minutes, s.settings.notifications), (30, false));
        assert_eq!((s.settings.quiet_from, s.settings.quiet_to, s.settings.theme.as_str()), (23, 8, "paper"));
        assert_eq!(s.muted, ["disk-c"]);
        assert!(s.results[0].items.is_empty() && s.results[0].status == Status::Changed);
        assert_eq!(s.results[0].since, Time::parse("2026-12-31T07:51:22.1576018Z").unwrap());
        assert!(!s.findings[0].dismissed);
        assert!(!s.update_reports[0].done && s.update_reports[0].found.is_empty());
        assert_eq!(s.known_drivers["x.sys"], "1.0");
        assert!(s.tweak_undo["t"][0].key_existed && s.setup_done);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp("save");
        let path = dir.join("app-state.json");
        let mut s = AppState { muted: vec!["a".into()], setup_done: true, window_size: Some([800.0, 600.0]), ..Default::default() };
        s.settings.quiet_from = 22;
        s.settings.gpu_by_power = vec![r"C:\Games\x.exe".into()];
        s.last_run = Time::parse("2027-01-01T10:00:00Z");
        s.removed_checks.push(RemovedCheck { time: Time::parse("2027-01-01T09:00:00Z").unwrap(), name: "A".into(), toml: "[[check]]\nid = \"a\"".into() });
        save_to(&path, &s).unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        let (back, problem) = load_from(&path);
        assert!(problem.is_none());
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&s).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_state_is_moved_aside() {
        let dir = temp("bad");
        let path = dir.join("app-state.json");
        let (fresh, problem) = load_from(&path);
        assert!(problem.is_none() && !fresh.setup_done, "no file means a new install");
        std::fs::write(&path, "{ \"muted\": [").unwrap();
        let (s, problem) = load_from(&path);
        assert!(s.muted.is_empty() && problem.unwrap().contains("app-state.bad-"));
        assert!(!path.exists());
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read_to_string(kept[0].path()).unwrap(), "{ \"muted\": [");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn counts_skip_muted_and_dismissed() {
        let r = |id: &str, status| CheckResult { id: id.into(), status, detail: String::new(), items: vec![], since: Time::now() };
        let f = |dismissed| Finding { time: Time::now(), text: String::new(), dismissed };
        let s = AppState {
            muted: vec!["m".into()],
            results: vec![r("a", Status::Changed), r("m", Status::Changed), r("b", Status::CantCheck), r("c", Status::Ok)],
            findings: vec![f(false), f(true)],
            ..Default::default()
        };
        assert_eq!(s.counts(), (1, 1, 1));
        assert!(s.is_muted("m") && !s.is_muted("a"));
        assert_eq!(s.result("b").map(|r| r.status), Some(Status::CantCheck));
    }

    #[test]
    fn log_keeps_the_newest_lines() {
        let dir = temp("log");
        let path = dir.join("argus.log");
        let text: String = (0..2201).map(|i| format!("line {i}\r\n")).collect();
        std::fs::write(&path, &text).unwrap();
        trim_log(&path);
        let left = std::fs::read_to_string(&path).unwrap();
        assert_eq!(left.lines().count(), 2000);
        assert!(left.starts_with("line 201\r\n") && left.ends_with("line 2200\r\n"));
        // At the limit nothing is cut.
        std::fs::write(&path, &text[..text.find("line 2200").unwrap()]).unwrap();
        trim_log(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 2200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_tail_drops_bom() {
        assert_eq!(tail("\u{feff}a\r\nb\r\nc\r\n".as_bytes(), 5), ["a", "b", "c"]);
        assert_eq!(tail(b"a\nb\nc\n", 2), ["b", "c"]);
        assert!(tail(b"", 3).is_empty());
    }

    #[test]
    fn single_instance_is_exclusive() {
        let name = format!("Local\\argus-test-{}", std::process::id());
        assert!(!SingleInstance::is_running(&name));
        let first = SingleInstance::try_new(&name).unwrap();
        assert!(SingleInstance::try_new(&name).is_none());
        assert!(SingleInstance::is_running(&name));
        drop(first);
        assert!(!SingleInstance::is_running(&name));
        assert!(SingleInstance::try_new(&name).is_some());
    }

    #[test]
    fn lock_waits_for_the_holder() {
        let name = format!("Local\\argus-test-lock-{}", std::process::id());
        let held = Lock::acquire(&name);
        let other = name.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let _g = Lock::acquire(&other);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(300)).is_err(), "got the lock while it was held");
        drop(held);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok());
        t.join().unwrap();
    }
}
