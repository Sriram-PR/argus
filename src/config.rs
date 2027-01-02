use crate::time::Time;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_CHECKS: &str = include_str!("../checks.default.toml");

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Tweaks watched on top of the Basic checks, by id. Each becomes its Watch check, with the tweak itself as Fix.
    pub tweaks: &'static [&'static str],
}

impl Preset {
    /// The checks file this preset writes.
    pub fn toml(&self) -> String {
        let mut text = DEFAULT_CHECKS.to_string();
        for t in self.tweaks.iter().filter_map(|id| crate::optimize::find(id)) {
            text.push('\n');
            text.push_str(&crate::optimize::preset_check(t));
        }
        text
    }

    /// The names of the tweaks it watches, in order.
    pub fn watches(&self) -> Vec<&'static str> {
        self.tweaks.iter().filter_map(|id| crate::optimize::find(id)).map(|t| t.name).collect()
    }
}

/// Ready-made sets of checks. The first is what a new install starts with; every other one is Basic plus tweaks.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "common",
        name: "Basic",
        description: "A small safe set for any PC: free space on C:, suggested apps, advertising ID, tailored experiences, update peer sharing and Game Bar recording.",
        tweaks: &[],
    },
    Preset {
        id: "privacy",
        name: "Privacy",
        description: "Basic, plus what Windows collects: diagnostic data, activity history, feedback requests, app-launch tracking, inking and typing, the language list, the typing dictionary and online speech recognition.",
        tweaks: &["telemetry", "activity", "feedback-requests", "app-launch-tracking", "inking-typing", "language-list", "typing-dictionary", "online-speech"],
    },
    Preset {
        id: "no-ads",
        name: "No ads",
        description: "Basic, plus Windows' suggestions and promotions: in Start, Settings, the lock screen, search, File Explorer, notifications, sharing and phone suggestions.",
        tweaks: &["start-promotions", "settings-suggestions", "windows-tips", "lock-screen-tips", "explorer-sync-ads", "search-highlights", "suggested-notifications", "phone-suggestions", "share-suggestions"],
    },
    Preset {
        id: "no-ai",
        name: "No AI",
        description: "Basic, plus Windows' AI features: Ask Copilot, Recall, the AI in Notepad and Paint, and Edge's AI model.",
        tweaks: &["ask-copilot", "recall", "notepad-ai", "paint-ai", "edge-ai-model"],
    },
    Preset {
        id: "security",
        name: "Security",
        description: "Basic, plus AutoRun off, Remote Assistance off and LLMNR off.",
        tweaks: &["autorun", "remote-assistance", "llmnr"],
    },
    Preset {
        id: "gaming",
        name: "Gaming",
        description: "Basic, which already keeps Game Bar recording off, plus mouse acceleration off and the Sticky, Filter and Toggle Keys shortcuts off, at your desktop and at sign-in, so a held or repeated key doesn't pop up a prompt mid-game.",
        tweaks: &["mouse-acceleration", "keyboard-shortcuts", "keyboard-shortcuts-signin"],
    },
];

pub fn data_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("AppData").join("Local"));
    local.join("argus")
}

/// Earlier versions kept their data in %USERPROFILE%\Tools\argus, often next to the exe itself.
fn old_data_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Tools").join("argus"))
}

/// Moves argus's files from the old data folder once, leaving any exe there in place.
/// Runs under a lock: after an update the tray and the window start together, and the second must not
/// create fresh files in the new folder while the first is still moving the old ones.
pub fn move_old_data() {
    let lock = (0..100).find_map(|_| {
        crate::state::SingleInstance::try_new("Local\\argus-move-data").or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            None
        })
    });
    let (Some(old), new) = (old_data_dir(), data_dir()) else { return };
    let has_data = |d: &std::path::Path| d.join("app-state.json").exists() || d.join("checks.toml").exists();
    if !has_data(&old) || has_data(&new) {
        return;
    }
    let moved = move_files(&old, &new);
    crate::state::log("INFO", format!("Moved argus's data ({moved} items) from {} to {}", old.display(), new.display()));
    drop(lock);
}

/// Moves everything but exes from `old` into `new`, removing `old` if that empties it. Returns how many items moved.
fn move_files(old: &std::path::Path, new: &std::path::Path) -> usize {
    let _ = std::fs::create_dir_all(new);
    let mut moved = 0;
    for e in std::fs::read_dir(old).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
            continue;
        }
        if std::fs::rename(e.path(), new.join(e.file_name())).is_ok() {
            moved += 1;
        }
    }
    let _ = std::fs::remove_dir(old);
    moved
}

pub fn checks_file() -> PathBuf {
    data_dir().join("checks.toml")
}
pub fn log_file() -> PathBuf {
    data_dir().join("argus.log")
}
pub fn state_file() -> PathBuf {
    data_dir().join("app-state.json")
}
pub fn fixes_dir() -> PathBuf {
    data_dir().join("fixes")
}
pub fn backups_dir() -> PathBuf {
    data_dir().join("backups")
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Config {
    #[serde(default)]
    pub watch: Watch,
    #[serde(default, rename = "check")]
    pub checks: Vec<Check>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Watch {
    #[serde(default)]
    pub removed_store_apps: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Check {
    pub id: String,
    pub name: String,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default)]
    pub note: String,
    /// None = default fix for this kind, "none" = no fix button, anything else = PowerShell script.
    #[serde(default)]
    pub fix: Option<String>,
    #[serde(default)]
    pub fix_admin: Option<bool>,
    #[serde(flatten)]
    pub kind: Kind,
}

fn default_group() -> String {
    "Other".into()
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Expected {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl std::fmt::Display for Expected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Expected::Bool(b) => write!(f, "{b}"),
            Expected::Int(i) => write!(f, "{i}"),
            Expected::Text(s) => write!(f, "{s}"),
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Registry {
        path: String,
        value: String,
        expected: Expected,
    },
    RegistryAbsent {
        path: String,
        value: String,
    },
    /// A number (DWORD or text) whose `mask` bits must all be off, such as the shortcut bit in an
    /// accessibility Flags value; the other bits are the user's own and aren't looked at.
    RegistryBitsOff {
        path: String,
        value: String,
        mask: u32,
    },
    StartupRun {
        hive: String,
        value: String,
    },
    StartupFolder {
        scope: String,
        file: String,
    },
    /// `path` is the task's folder, like `\Acme\`; without it every task of that name counts.
    TaskDisabled {
        task: String,
        #[serde(default)]
        path: Option<String>,
    },
    TasksAbsent {
        task: String,
    },
    Service {
        service: String,
        start: String,
    },
    DeliveryOptimization {
        expected: String,
    },
    KnownFolder {
        value: String,
        expected: String,
    },
    JsonFlag {
        file: String,
        pointer: String,
        expected: Expected,
    },
    StoreAppsAbsent {
        pattern: String,
    },
    ProgramsAbsent {
        pattern: String,
    },
    ProcessAbsent {
        process: String,
    },
    DiskFree {
        drive: String,
        min_gb: u64,
    },
}

impl Kind {
    pub fn describe(&self) -> String {
        match self {
            Kind::Registry { path, value, expected } => format!("Registry {path}\\{value} = {expected}"),
            Kind::RegistryAbsent { path, value } => format!("Registry {path}\\{value} must not exist"),
            Kind::RegistryBitsOff { path, value, mask } => format!("Registry {path}\\{value} has bit {mask} off"),
            Kind::StartupRun { hive, value } => format!("Startup entry '{value}' ({hive} Run) is disabled"),
            Kind::StartupFolder { scope, file } => format!("Startup shortcut '{file}' ({scope} users) is disabled"),
            Kind::TaskDisabled { task, .. } => format!("Scheduled task '{task}' is disabled"),
            Kind::TasksAbsent { task } => format!("No scheduled task named '{task}'"),
            Kind::Service { service, start } => format!("Service {service} start type is {start}"),
            Kind::DeliveryOptimization { expected } => format!("Delivery Optimization mode is {expected}"),
            Kind::KnownFolder { value, expected } => format!("User Shell Folders '{value}' is {expected}"),
            Kind::JsonFlag { file, pointer, expected } => format!("{file} {pointer} = {expected}"),
            Kind::StoreAppsAbsent { pattern } => format!("No installed Store app matches: {pattern}"),
            Kind::ProgramsAbsent { pattern } => format!("No installed program matches: {pattern}"),
            Kind::ProcessAbsent { process } => format!("Process {process}.exe is not running"),
            Kind::DiskFree { drive, min_gb } => format!("Drive {drive} has at least {min_gb} GB free"),
        }
    }

    /// The field holding what the check wants, as text to edit. None for kinds that only look for something.
    pub fn target(&self) -> Option<(&'static str, String)> {
        match self {
            Kind::Registry { expected, .. } | Kind::JsonFlag { expected, .. } => Some(("expected", expected.to_string())),
            Kind::Service { start, .. } => Some(("start", start.clone())),
            Kind::DeliveryOptimization { expected } | Kind::KnownFolder { expected, .. } => Some(("expected", expected.clone())),
            Kind::DiskFree { min_gb, .. } => Some(("min_gb", min_gb.to_string())),
            _ => None,
        }
    }

    /// Edited text for the field `target` names, in the type the check had: a number stays a number.
    pub fn target_value(&self, text: &str) -> Result<toml::Value, String> {
        let t = text.trim();
        let number = || t.parse::<i64>().map(toml::Value::Integer).map_err(|_| format!("{t:?} isn't a whole number"));
        match self {
            Kind::Registry { expected, .. } | Kind::JsonFlag { expected, .. } => match expected {
                Expected::Int(_) => number(),
                Expected::Bool(_) => t.parse::<bool>().map(toml::Value::Boolean).map_err(|_| format!("{t:?} isn't true or false")),
                Expected::Text(_) => Ok(text.into()),
            },
            Kind::DiskFree { .. } => t.parse::<u64>().map(|n| toml::Value::Integer(n as i64)).map_err(|_| format!("{t:?} isn't a whole number of GB")),
            Kind::Service { .. } if !["Automatic", "Manual", "Disabled"].contains(&t) => Err(format!("{t:?} isn't Automatic, Manual or Disabled")),
            _ if t.is_empty() => Err("it can't be empty".into()),
            _ => Ok(t.into()),
        }
    }
}

/// Copies checks.toml to backups\checks-<time>.toml, if there is one. Returns the backup's path.
pub fn backup_current() -> Result<Option<PathBuf>, String> {
    backup_file(&checks_file(), &backups_dir())
}

fn backup_file(path: &std::path::Path, dir: &std::path::Path) -> Result<Option<PathBuf>, String> {
    if !path.exists() {
        return Ok(None);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = Time::now().format("%Y%m%d-%H%M%S");
    let to = (1..).map(|n| dir.join(if n == 1 { format!("checks-{stamp}.toml") } else { format!("checks-{stamp}-{n}.toml") })).find(|p| !p.exists()).unwrap();
    std::fs::copy(path, &to).map_err(|e| format!("could not back up checks.toml: {e}"))?;
    Ok(Some(to))
}

/// Replaces checks.toml with a preset after backing up the current file. Returns the backup's path.
pub fn apply_preset(id: &str) -> Result<Option<PathBuf>, String> {
    let preset = PRESETS.iter().find(|p| p.id == id).ok_or_else(|| format!("unknown preset '{id}'"))?;
    let text = preset.toml();
    parse(&text)?;
    let backup = backup_current()?;
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    std::fs::write(checks_file(), text).map_err(|e| format!("could not write checks.toml: {e}"))?;
    Ok(backup)
}

#[derive(Clone)]
pub struct Backup {
    pub path: PathBuf,
    pub when: Time,
    /// None if the file can't be read as checks.
    pub checks: Option<usize>,
}

/// Saved copies of checks.toml, newest first.
pub fn backups() -> Vec<Backup> {
    backups_in(&backups_dir())
}

/// When a backup was made, from the `-YYYYMMDD-HHMMSS` in its name. A copy keeps the modified time of what it
/// copied, so that time is only a fallback. A second backup in the same second ends in `-2`, `-3`, ...
fn name_time(path: &std::path::Path) -> Option<Time> {
    let mut stem = path.file_stem()?.to_str()?;
    if let Some((rest, n)) = stem.rsplit_once('-') {
        if n.len() < 4 && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
            stem = rest;
        }
    }
    let (date, time) = stem.rsplit_once('-')?;
    let date = date.rsplit('-').next()?;
    if date.len() != 8 || time.len() != 6 || !date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |s: &str| s.parse::<i16>().ok();
    let (y, mo, d, h, mi, se) = (n(&date[..4])?, n(&date[4..6])?, n(&date[6..])?, n(&time[..2])?, n(&time[2..4])?, n(&time[4..])?);
    Time::try_local(y, i8::try_from(mo).ok()?, i8::try_from(d).ok()?, i8::try_from(h).ok()?, i8::try_from(mi).ok()?, i8::try_from(se).ok()?)
}

fn backups_in(dir: &std::path::Path) -> Vec<Backup> {
    let mut list: Vec<Backup> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .filter_map(|e| {
            let when = name_time(&e.path()).or_else(|| Time::from_system(e.metadata().ok()?.modified().ok()?))?;
            let checks = std::fs::read_to_string(e.path()).ok().and_then(|t| parse(&t).ok()).map(|c| c.checks.len());
            Some(Backup { path: e.path(), when, checks })
        })
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.when));
    list
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum StoredKind {
    /// A copy of checks.toml, in backups\.
    Checks,
    /// A folder Settings → Tweak backups → Export wrote, in tweak-backups\.
    TweakExport,
    /// What a removal took, for Put back, in removed\.
    Removal,
}

/// Something argus keeps as a backup, listed so old ones can be cleaned up.
#[derive(Clone)]
pub struct Stored {
    pub path: PathBuf,
    pub kind: StoredKind,
    pub when: Time,
    pub bytes: u64,
    /// For a copy of checks.toml: how many checks it has, None if it can't be read.
    pub checks: Option<usize>,
}

fn size_of(path: &std::path::Path) -> u64 {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| size_of(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// Whether a removal backup can still be put back: Put back renames its removed.json once it has.
pub fn can_put_back(s: &Stored) -> bool {
    s.kind == StoredKind::Removal && s.path.join("removed.json").exists()
}

/// Every backup argus keeps, newest first within each kind.
pub fn stored_backups() -> Vec<Stored> {
    stored_in(&data_dir())
}

fn stored_in(data: &std::path::Path) -> Vec<Stored> {
    let mut out: Vec<Stored> =
        backups_in(&data.join("backups")).into_iter().map(|b| Stored { bytes: size_of(&b.path), path: b.path, kind: StoredKind::Checks, when: b.when, checks: b.checks }).collect();
    for (dir, kind) in [("tweak-backups", StoredKind::TweakExport), ("removed", StoredKind::Removal)] {
        let mut folders: Vec<Stored> = std::fs::read_dir(data.join(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| {
                Some(Stored { when: name_time(&e.path()).or_else(|| Time::from_system(e.metadata().ok()?.modified().ok()?))?, bytes: size_of(&e.path()), path: e.path(), kind, checks: None })
            })
            .collect();
        folders.sort_by_key(|s| std::cmp::Reverse(s.when));
        out.extend(folders);
    }
    out
}

/// The copies of checks.toml beyond the newest `keep`, for ticking in one go.
pub fn older_checks_copies(list: &[Stored], keep: usize) -> Vec<PathBuf> {
    list.iter().filter(|s| s.kind == StoredKind::Checks).skip(keep).map(|s| s.path.clone()).collect()
}

/// What `recycle` returns when you said No at Windows' own prompt.
pub const CANCELLED: &str = "cancelled";

/// Moves files and folders to the Recycle Bin, so a cleanup can be undone from there. Windows asks before
/// anything that can't go there, say with the Recycle Bin turned off, is deleted for good.
pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    recycle_with(paths, true)
}

/// `windows_asks`: leave Windows' own prompts on. Sources disagree on whether its "permanently delete?" warning
/// survives the no-prompts flag, so only tests, on a folder known to recycle, turn them off.
fn recycle_with(paths: &[PathBuf], windows_asks: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};
    // The Recycle Bin only takes full paths; anything else would be deleted for good.
    if let Some(p) = paths.iter().find(|p| !p.is_absolute()) {
        return Err(format!("not a full path, so it can't go to the Recycle Bin: {}", p.display()));
    }
    // Something already gone, say deleted by hand, is nothing to do.
    let paths: Vec<&PathBuf> = paths.iter().filter(|p| p.exists()).collect();
    if paths.is_empty() {
        return Ok(());
    }
    // A list of paths, each ending in a null, the whole list ending in another.
    let mut from: Vec<u16> = vec![];
    for p in &paths {
        from.extend(p.as_os_str().encode_wide_lossy());
        from.push(0);
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI | if windows_asks { 0 } else { FOF_NOCONFIRMATION }) as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    let left: Vec<String> = paths.iter().filter(|p| p.exists()).map(|p| p.display().to_string()).collect();
    if op.fAnyOperationsAborted != 0 && !left.is_empty() {
        return Err(CANCELLED.into());
    }
    match (code, left.is_empty()) {
        (0, true) => Ok(()),
        (_, true) => Err(format!("Windows reported error {code}, though everything is gone")),
        _ => Err(format!("still there: {}", left.join(", "))),
    }
}

trait EncodeWide {
    fn encode_wide_lossy(&self) -> Vec<u16>;
}

impl EncodeWide for std::ffi::OsStr {
    fn encode_wide_lossy(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

/// Puts a backup back as checks.toml, first backing up the current file so this can be undone too.
pub fn restore_backup(from: &std::path::Path) -> Result<Option<PathBuf>, String> {
    let text = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    parse(&text)?;
    let backup = backup_current()?;
    std::fs::write(checks_file(), text).map_err(|e| format!("could not write checks.toml: {e}"))?;
    Ok(backup)
}

/// Appends a check to checks.toml, refusing anything that would leave the file unreadable.
pub fn add_check(check: &str) -> Result<(), String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    std::fs::write(&path, with_check(&text, check)?).map_err(|e| e.to_string())
}

fn with_check(text: &str, check: &str) -> Result<String, String> {
    let mut text = text.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(check);
    parse(&text)?;
    Ok(text)
}

const REMOVED_CHECK: &str = "removed-store";

/// Adds pattern parts to the `[watch]` list and to the "Removed Store apps stay removed" check,
/// creating either if missing, so argus reports it when Windows brings one back. Parts for apps
/// argus removed come from [`name_pattern`]; Watch again passes back a part exactly as it was.
pub fn watch_removed_apps(parts: &[String]) -> Result<(), String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let out = with_removed_apps(&text, parts);
    parse(&out)?;
    std::fs::write(&path, out).map_err(|e| e.to_string())
}

/// The pattern part for one package name: the whole name, so Microsoft.People doesn't also match
/// Microsoft.PeopleExperienceHost.
pub fn name_pattern(name: &str) -> String {
    format!("^{}$", regex::escape(name))
}

/// A pattern part as people read it: Microsoft.People for ^Microsoft\.People$.
pub fn plain_part(part: &str) -> String {
    part.trim_start_matches('^').trim_end_matches('$').replace('\\', "")
}

fn merged_pattern(old: &str, add: &[String]) -> String {
    let mut parts: Vec<String> = old.split('|').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect();
    for a in add {
        if parts.iter().any(|p| p.eq_ignore_ascii_case(a)) {
            continue;
        }
        // Before whole-name parts, removing an app wrote it unanchored; upgrade that part in place.
        let bare = a.strip_prefix('^').and_then(|b| b.strip_suffix('$'));
        match parts.iter_mut().find(|p| bare.is_some_and(|b| p.eq_ignore_ascii_case(b))) {
            Some(p) => *p = a.clone(),
            None => parts.push(a.clone()),
        }
    }
    parts.join("|")
}

/// The string value of a `key = value` line, in any TOML quoting and with any trailing comment.
fn literal_value(line: &str) -> String {
    let parsed = toml::from_str::<toml::Table>(line).ok().and_then(|t| t.values().next().and_then(|v| v.as_str()).map(str::to_string));
    parsed.unwrap_or_else(|| line.split_once('=').map(|(_, v)| v.trim().trim_matches(['\'', '"']).to_string()).unwrap_or_default())
}

/// A TOML string for `s`: single-quoted when it can be, so regex backslashes stay readable.
fn toml_string(s: &str) -> String {
    if s.contains('\'') || s.contains('\n') {
        toml::Value::String(s.to_string()).to_string()
    } else {
        format!("'{s}'")
    }
}

fn key_line(lines: &[String], from: usize, key: &str) -> Option<usize> {
    (from + 1..lines.len()).take_while(|&j| !lines[j].trim_start().starts_with('[')).find(|&j| lines[j].trim_start().starts_with(key) && lines[j].contains('='))
}

fn removed_check_start(lines: &[String]) -> Option<usize> {
    let target = format!("id = \"{REMOVED_CHECK}\"");
    lines.iter().enumerate().filter(|(_, l)| l.trim() == "[[check]]").map(|(i, _)| i).find(|&i| key_line(lines, i, "id").is_some_and(|j| lines[j].trim() == target))
}

/// The removed apps argus watches: the `[watch]` list and the removed-apps check's pattern, as written.
pub fn watched_removed_apps(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let check = cfg.checks.iter().find_map(|c| match (&c.kind, c.id == REMOVED_CHECK) {
        (Kind::StoreAppsAbsent { pattern }, true) => Some(pattern.as_str()),
        _ => None,
    });
    for part in cfg.watch.removed_store_apps.split('|').chain(check.unwrap_or("").split('|')).map(str::trim).filter(|p| !p.is_empty()) {
        if !out.iter().any(|o| o == part) {
            out.push(part.to_string());
        }
    }
    out
}

/// Stops watching one removed app; the removed-apps check goes too once it has nothing left to watch.
pub fn unwatch_removed_app(part: &str) -> Result<(), String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let out = without_removed_app(&text, part);
    parse(&out)?;
    std::fs::write(&path, out).map_err(|e| e.to_string())
}

fn without_part(old: &str, part: &str) -> String {
    old.split('|').map(str::trim).filter(|p| !p.is_empty() && *p != part).collect::<Vec<_>>().join("|")
}

fn without_removed_app(text: &str, part: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    if let Some(j) = lines.iter().position(|l| l.trim() == "[watch]").and_then(|w| key_line(&lines, w, "removed_store_apps")) {
        lines[j] = format!("removed_store_apps = {}", toml_string(&without_part(&literal_value(&lines[j]), part)));
    }
    let mut s = lines.join("\n");
    s.push('\n');
    if let Some(j) = removed_check_start(&lines).and_then(|i| key_line(&lines, i, "pattern")) {
        let left = without_part(&literal_value(&lines[j]), part);
        if left.is_empty() {
            // An empty pattern would match every app.
            return without_check(&s, REMOVED_CHECK).0;
        }
        lines[j] = format!("pattern = {}", toml_string(&left));
        s = lines.join("\n");
        s.push('\n');
    }
    s
}

fn with_removed_apps(text: &str, names: &[String]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    match lines.iter().position(|l| l.trim() == "[watch]") {
        Some(w) => match key_line(&lines, w, "removed_store_apps") {
            Some(j) => lines[j] = format!("removed_store_apps = {}", toml_string(&merged_pattern(&literal_value(&lines[j]), names))),
            None => lines.insert(w + 1, format!("removed_store_apps = {}", toml_string(&merged_pattern("", names)))),
        },
        None => {
            let at = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
            lines.insert(at, format!("[watch]\nremoved_store_apps = {}\n", toml_string(&merged_pattern("", names))));
        }
    }
    match removed_check_start(&lines).and_then(|i| key_line(&lines, i, "pattern")) {
        Some(j) => lines[j] = format!("pattern = {}", toml_string(&merged_pattern(&literal_value(&lines[j]), names))),
        None => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.push(String::new());
            lines.push(format!(
                "[[check]]\nid = \"{REMOVED_CHECK}\"\nname = \"Removed Store apps stay removed\"\ngroup = \"Removed apps\"\nkind = \"store_apps_absent\"\npattern = '{}'\nnote = \"Fix removes them for all accounts and from the default apps for new accounts.\"",
                merged_pattern("", names)
            ));
        }
    }
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

/// The `[[check]]` block with this id, as written in checks.toml.
pub fn check_block(id: &str) -> Option<String> {
    block_in(&std::fs::read_to_string(checks_file()).ok()?, id)
}

fn block_in(text: &str, id: &str) -> Option<String> {
    let target = format!("id = \"{id}\"");
    let lines: Vec<&str> = text.lines().collect();
    let start = (0..lines.len()).find(|&i| {
        lines[i].trim() == "[[check]]" && {
            let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with('[')).unwrap_or(lines.len());
            lines[i..end].iter().any(|l| l.trim() == target)
        }
    })?;
    let end = (start + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with('[')).unwrap_or(lines.len());
    Some(lines[start..end].join("\n").trim_end().to_string())
}

/// Sets one field of the `[[check]]` with this id, adding it after the id if the check doesn't have it,
/// and leaving the rest of the file as written.
pub fn set_check_field(id: &str, key: &str, value: &toml::Value) -> Result<(), String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let out = with_field(&text, id, key, value).ok_or_else(|| format!("{id} is no longer among your checks"))?;
    parse(&out)?;
    std::fs::write(&path, out).map_err(|e| e.to_string())
}

/// Takes `key` out of the check with this id, say a Fix script emptied in Edit. Nothing to take out is fine.
pub fn remove_check_field(id: &str, key: &str) -> Result<(), String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let out = with_field_as(&text, id, key, None).ok_or_else(|| format!("{id} is no longer among your checks"))?;
    parse(&out)?;
    std::fs::write(&path, out).map_err(|e| e.to_string())
}

fn with_field(text: &str, id: &str, key: &str, value: &toml::Value) -> Option<String> {
    with_field_as(text, id, key, Some(value))
}

/// Where a `key = ...` line sits in lines `start..end`, through the closing line when its value is a
/// multi-line string (''' or \"\"\"), as a Fix script from a preset is.
fn field_lines(lines: &[String], start: usize, end: usize, key: &str) -> Option<(usize, usize)> {
    let first = (start..end).find(|&i| lines[i].trim_start().strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('=')))?;
    let value = lines[first].split_once('=').map(|(_, v)| v.trim_start()).unwrap_or("");
    for quote in ["'''", "\"\"\""] {
        if let Some(rest) = value.strip_prefix(quote) {
            if !rest.contains(quote) {
                let last = (first + 1..end).find(|&j| lines[j].contains(quote))?;
                return Some((first, last));
            }
        }
    }
    Some((first, first))
}

fn with_field_as(text: &str, id: &str, key: &str, value: Option<&toml::Value>) -> Option<String> {
    let target = format!("id = \"{id}\"");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let start = (0..lines.len()).find(|&i| {
        lines[i].trim() == "[[check]]" && {
            let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with('[')).unwrap_or(lines.len());
            lines[i..end].iter().any(|l| l.trim() == target)
        }
    })?;
    let end = (start + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with('[')).unwrap_or(lines.len());
    match (field_lines(&lines, start, end, key), value) {
        (Some((a, b)), Some(v)) => {
            lines.splice(a..=b, [format!("{key} = {v}")]);
        }
        (Some((a, b)), None) => {
            lines.drain(a..=b);
        }
        (None, Some(v)) => {
            let id_line = (start..end).find(|&i| lines[i].trim() == target)?;
            lines.insert(id_line + 1, format!("{key} = {v}"));
        }
        (None, None) => {}
    }
    let mut s = lines.join("\n");
    s.push('\n');
    Some(s)
}

/// Removes the `[[check]]` with this id from checks.toml, leaving the rest of the file as written.
pub fn remove_check(id: &str) -> Result<bool, String> {
    let path = checks_file();
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let (out, removed) = without_check(&text, id);
    if removed {
        parse(&out)?;
        std::fs::write(&path, out).map_err(|e| e.to_string())?;
    }
    Ok(removed)
}

fn without_check(text: &str, id: &str) -> (String, bool) {
    let target = format!("id = \"{id}\"");
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<&str> = vec![];
    let mut removed = false;
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() == "[[check]]" {
            let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with('[')).unwrap_or(lines.len());
            if lines[i..end].iter().any(|l| l.trim() == target) {
                removed = true;
                i = end;
                continue;
            }
        }
        out.push(lines[i]);
        i += 1;
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let mut s = out.join("\n");
    s.push('\n');
    (s, removed)
}

/// Adds a check built as a table, renaming its id if it's taken. Returns the id it was added under.
pub fn add_check_table(check: toml::Table) -> Result<String, String> {
    let taken: Vec<String> = load().map(|c| c.checks.into_iter().map(|c| c.id).collect()).unwrap_or_default();
    let (id, text) = table_text(check, &taken)?;
    add_check(&text)?;
    Ok(id)
}

/// The check as TOML text, under a free id. Returns the id and the text.
fn table_text(mut check: toml::Table, taken: &[String]) -> Result<(String, String), String> {
    let base = check.get("id").and_then(|v| v.as_str()).unwrap_or("check").to_string();
    let id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|i| !taken.contains(i)).unwrap();
    check.insert("id".into(), id.clone().into());
    let text = toml::to_string(&toml::Table::from_iter([("check".to_string(), toml::Value::Array(vec![check.into()]))])).map_err(|e| e.to_string())?;
    Ok((id, text))
}

pub fn load() -> Result<Config, String> {
    let path = checks_file();
    if !path.exists() {
        let _ = std::fs::create_dir_all(data_dir());
        std::fs::write(&path, DEFAULT_CHECKS).map_err(|e| format!("could not create {}: {e}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    parse(&text)
}

pub fn parse(text: &str) -> Result<Config, String> {
    let cfg: Config = toml::from_str(text).map_err(|e| format!("checks.toml has an error: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    for c in &cfg.checks {
        if !seen.insert(c.id.clone()) {
            return Err(format!("checks.toml: the id '{}' is used twice", c.id));
        }
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_backups_are_listed_by_kind_and_recycled() {
        let root = std::env::temp_dir().join(format!("argus-test-{}-stored", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (backups, exports, removed) = (root.join("backups"), root.join("tweak-backups").join("20270102-101010"), root.join("removed").join("Acme-20270102-101010"));
        for d in [&backups, &exports, &removed] {
            std::fs::create_dir_all(d).unwrap();
        }
        // Written newest first, so only the names can put them in order.
        for n in (1..=7).rev() {
            std::fs::write(backups.join(format!("checks-2027010{n}-000000.toml")), format!("[[check]]\nid = \"c{n}\"\nname = \"C\"\nkind = \"process_absent\"\nprocess = \"x\"\n")).unwrap();
        }
        std::fs::write(exports.join("values.reg"), "x".repeat(100)).unwrap();
        std::fs::write(removed.join("removed.json"), "[]").unwrap();
        let list = stored_in(&root);
        assert_eq!(list[0].when.format("%Y-%m-%d %H:%M"), "2027-01-07 00:00", "dated by name, newest first");
        for bad in ["checks-2027013-000000.toml", "Acme-20271340-000000", "checks-20270231-000000.toml", "checks-20270101-250000.toml", "checks.toml"] {
            assert!(name_time(std::path::Path::new(bad)).is_none(), "{bad}");
        }
        assert_eq!(name_time(std::path::Path::new(r"removed\Some-App-20270102-101112")).map(|t| t.format("%H:%M:%S")).as_deref(), Some("10:11:12"));
        assert_eq!(list.iter().filter(|s| s.kind == StoredKind::Checks).count(), 7);
        assert!(list.iter().any(|s| s.kind == StoredKind::TweakExport && s.bytes == 100));
        assert!(list.iter().any(|s| s.kind == StoredKind::Removal && s.path == removed));
        let old = older_checks_copies(&list, 5);
        assert_eq!(old.len(), 2);
        assert!(old.iter().all(|p| p.to_string_lossy().contains("checks-2027010") && !p.to_string_lossy().contains("20270107")), "the newest are kept: {old:?}");
        let mut gone = old.clone();
        gone.push(exports.clone());
        recycle_with(&gone, false).unwrap();
        assert!(gone.iter().all(|p| !p.exists()));
        let after = stored_in(&root);
        assert_eq!(after.iter().filter(|s| s.kind == StoredKind::Checks).count(), 5);
        assert!(!after.iter().any(|s| s.kind == StoredKind::TweakExport));
        assert_eq!(recycle_with(&[root.join("not-there")], false), Ok(()), "something already gone is nothing to do");
        assert!(recycle_with(&[PathBuf::from("relative.toml")], false).is_err(), "a relative path would be deleted for good");
        assert_eq!(name_time(std::path::Path::new("checks-20270102-101112-2.toml")).map(|t| t.format("%H:%M:%S")).as_deref(), Some("10:11:12"), "a second backup in the same second");
        // Taken back out of the Recycle Bin, so test runs don't fill it up; then the folder goes for good.
        let back = format!(
            "$bin = (New-Object -ComObject Shell.Application).Namespace(10); $fso = New-Object -ComObject Scripting.FileSystemObject\n$root = $fso.GetFolder({}).ShortPath\n@($bin.Items() | Where-Object {{ $f = $_.ExtendedProperty('System.Recycle.DeletedFrom'); $fso.FolderExists($f) -and $fso.GetFolder($f).ShortPath.StartsWith($root) }}) | ForEach-Object {{ $_.InvokeVerb('undelete') }}",
            crate::fix::q(&root.display().to_string())
        );
        assert!(crate::fix::run_wrapped(&back).starts_with("OK"));
        for _ in 0..20 {
            if gone.iter().all(|p| p.exists()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(gone.iter().all(|p| p.exists()), "put back from the Recycle Bin");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn edited_targets_keep_their_type() {
        let reg = |e: Expected| Kind::Registry { path: "HKCU\\X".into(), value: "V".into(), expected: e };
        assert_eq!(reg(Expected::Int(0)).target(), Some(("expected", "0".into())));
        assert_eq!(reg(Expected::Int(0)).target_value(" 5 "), Ok(toml::Value::Integer(5)));
        assert!(reg(Expected::Int(0)).target_value("five").is_err());
        assert_eq!(reg(Expected::Text("1".into())).target_value("2"), Ok(toml::Value::String("2".into())), "text that looks like a number stays text");
        assert_eq!(reg(Expected::Bool(true)).target_value("false"), Ok(toml::Value::Boolean(false)));
        let disk = Kind::DiskFree { drive: "C:".into(), min_gb: 20 };
        assert_eq!(disk.target(), Some(("min_gb", "20".into())));
        assert!(disk.target_value("-1").is_err());
        let svc = Kind::Service { service: "S".into(), start: "Disabled".into() };
        assert_eq!(svc.target_value("Manual"), Ok(toml::Value::String("Manual".into())));
        assert!(svc.target_value("Sometimes").is_err());
        assert_eq!(Kind::ProcessAbsent { process: "x".into() }.target(), None);
    }

    #[test]
    fn a_field_is_set_in_its_own_check_only() {
        let text = "# mine\n[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"registry\"\npath = 'HKCU\\X'\nvalue = \"V\"\nexpected = 0  # was off\n\n[[check]]\nid = \"b\"\nname = \"B\"\nkind = \"service\"\nservice = \"S\"\nstart = \"Disabled\"\nstart_note_x = 1\n";
        let out = with_field(text, "a", "expected", &toml::Value::Integer(1)).unwrap();
        let cfg = parse(&out).unwrap();
        assert!(matches!(&cfg.checks[0].kind, Kind::Registry { expected: Expected::Int(1), path, .. } if path == r"HKCU\X"));
        assert!(out.starts_with("# mine\n") && out.contains("name = \"B\""));
        let out = with_field(&out, "b", "start", &toml::Value::String("Manual".into())).unwrap();
        assert!(out.contains("start = \"Manual\"\nstart_note_x = 1"), "{out}");
        let path = toml::Value::String(r#"C:\Users\it's "x""#.into());
        let out = with_field(text, "a", "expected", &path).unwrap();
        assert!(matches!(&parse(&out).unwrap().checks[0].kind, Kind::Registry { expected: Expected::Text(t), .. } if t == r#"C:\Users\it's "x""#), "{out}");
        let out = with_field(text, "a", "note", &toml::Value::String("mine".into())).unwrap();
        assert!(out.contains("id = \"a\"\nnote = \"mine\"\nname = \"A\""), "a field the check doesn't have goes after its id: {out}");
        assert_eq!(parse(&out).unwrap().checks[0].note, "mine");
        assert!(with_field(text, "c", "expected", &toml::Value::Integer(1)).is_none());
    }

    #[test]
    fn watch_line_is_read_in_any_quoting() {
        assert_eq!(literal_value(r"removed_store_apps = 'A|B\.C'"), r"A|B\.C");
        assert_eq!(literal_value(r#"removed_store_apps = "A|B\\.C" # my list"#), r"A|B\.C");
        assert_eq!(literal_value("removed_store_apps = 'A' # note"), "A");
        assert_eq!(toml_string(r"A|B\.C"), r"'A|B\.C'");
        let odd = toml_string("it's");
        assert_eq!(literal_value(&format!("k = {odd}")), "it's", "a value with a quote still round-trips");
    }

    #[test]
    fn removed_apps_are_watched() {
        let names: Vec<String> = ["Microsoft.Copilot", "MSTeams"].iter().map(|n| name_pattern(n)).collect();
        let base = "[settings]\ninterval_minutes = 60\n\n[watch]\nremoved_store_apps = ''\n\n[[check]]\nid = \"a\"\nname = \"A\"\ngroup = \"G\"\nkind = \"process_absent\"\nprocess = \"x\"\n";
        let out = with_removed_apps(base, &names);
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.watch.removed_store_apps, r"^Microsoft\.Copilot$|^MSTeams$");
        assert!(cfg.checks.iter().any(|c| c.id == "removed-store" && matches!(&c.kind, Kind::StoreAppsAbsent { pattern } if pattern == r"^Microsoft\.Copilot$|^MSTeams$")));
        // Running it again with one more app extends both lists instead of adding a second check.
        let again = with_removed_apps(&out, &[name_pattern("MSTeams"), name_pattern("Clipchamp.Clipchamp")]);
        let cfg = parse(&again).unwrap();
        assert_eq!(cfg.checks.iter().filter(|c| c.id == "removed-store").count(), 1);
        assert_eq!(watched_removed_apps(&cfg), vec![r"^Microsoft\.Copilot$", "^MSTeams$", r"^Clipchamp\.Clipchamp$"]);
        // Unwatching takes it out of both; the last one takes the check with it.
        let one = without_removed_app(&again, "^MSTeams$");
        assert_eq!(watched_removed_apps(&parse(&one).unwrap()), vec![r"^Microsoft\.Copilot$", r"^Clipchamp\.Clipchamp$"]);
        let none = without_removed_app(&without_removed_app(&one, r"^Microsoft\.Copilot$"), r"^Clipchamp\.Clipchamp$");
        let cfg = parse(&none).unwrap();
        assert!(cfg.watch.removed_store_apps.is_empty() && !cfg.checks.iter().any(|c| c.id == "removed-store"));
        assert!(cfg.checks.iter().any(|c| c.id == "a"));
        // Watch again puts a part back exactly as it was, a hand-written fragment included.
        let back = parse(&with_removed_apps(&none, &[r"^Microsoft\.Copilot$".to_string(), "StickyNotes".to_string()])).unwrap();
        assert_eq!(watched_removed_apps(&back), vec![r"^Microsoft\.Copilot$", "StickyNotes"]);
    }

    #[test]
    fn whole_name_parts_match_only_that_app() {
        let re = regex::Regex::new(&name_pattern("Microsoft.People")).unwrap();
        assert!(re.is_match("Microsoft.People"));
        assert!(!re.is_match("Microsoft.PeopleExperienceHost"));
        assert!(!re.is_match("MicrosoftXPeople"), "the dot is literal");
        assert_eq!(plain_part(r"^Microsoft\.People$"), "Microsoft.People");
        assert_eq!(plain_part("StickyNotes"), "StickyNotes");
    }

    #[test]
    fn an_older_unanchored_part_is_upgraded_not_doubled() {
        assert_eq!(merged_pattern(r"GetHelp|Microsoft\.People", &[name_pattern("Microsoft.People")]), r"GetHelp|^Microsoft\.People$");
        assert_eq!(merged_pattern(r"^Microsoft\.People$", &[name_pattern("Microsoft.People")]), r"^Microsoft\.People$");
    }

    #[test]
    fn bundled_checks_load_with_valid_patterns() {
        for p in PRESETS {
            let cfg = parse(&p.toml()).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            assert_eq!(p.watches().len(), p.tweaks.len(), "{}: every tweak id exists", p.id);
            for id in p.tweaks {
                assert!(crate::optimize::find(id).is_some_and(crate::optimize::watchable), "{} / {id}: a single check can watch it", p.id);
            }
            let ids: Vec<&String> = cfg.checks.iter().map(|c| &c.id).collect();
            assert!(ids.iter().all(|i| ids.iter().filter(|j| *j == i).count() == 1), "{}: ids are unique", p.id);
            assert!(!cfg.checks.is_empty(), "{} is empty", p.id);
            for c in &cfg.checks {
                if let Kind::StoreAppsAbsent { pattern } | Kind::ProgramsAbsent { pattern } = &c.kind {
                    regex::Regex::new(pattern).unwrap_or_else(|e| panic!("{} / {}: {e}", p.id, c.id));
                }
            }
            // A bad pattern here silently turns the removed-apps watcher off.
            regex::Regex::new(&cfg.watch.removed_store_apps).unwrap_or_else(|e| panic!("{} watch: {e}", p.id));
        }
    }

    #[test]
    fn removing_a_check_leaves_the_others() {
        let text = "# top\n[[check]]\nid = \"a\"\nname = \"A\"\n\n[[check]]\nid = \"tweak-x\"\nname = \"X\"\n\n[[check]]\nid = \"b\"\nname = \"B\"\n";
        let (out, removed) = without_check(text, "tweak-x");
        assert!(removed);
        assert_eq!(out, "# top\n[[check]]\nid = \"a\"\nname = \"A\"\n\n[[check]]\nid = \"b\"\nname = \"B\"\n");
        assert!(!without_check(text, "nope").1);
    }

    #[test]
    fn old_data_moves_but_the_exe_stays() {
        let root = std::env::temp_dir().join(format!("argus-move-{}", std::process::id()));
        let (old, new) = (root.join("Tools").join("argus"), root.join("Local").join("argus"));
        std::fs::create_dir_all(old.join("fixes")).unwrap();
        for f in ["checks.toml", "app-state.json", "argus.exe", "argus.old.exe"] {
            std::fs::write(old.join(f), f).unwrap();
        }
        std::fs::write(old.join("fixes").join("a.ps1"), "x").unwrap();
        assert_eq!(move_files(&old, &new), 3);
        assert_eq!(std::fs::read_to_string(new.join("checks.toml")).unwrap(), "checks.toml");
        assert!(new.join("fixes").join("a.ps1").exists() && new.join("app-state.json").exists());
        assert!(old.join("argus.exe").exists() && old.join("argus.old.exe").exists() && !new.join("argus.exe").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_ids_rejected() {
        let one = "[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"process_absent\"\nprocess = \"x\"\n";
        assert!(parse(&one.repeat(2)).unwrap_err().contains("'a'"));
    }

    #[test]
    fn expected_keeps_its_type() {
        let check = |e: &str| format!("[[check]]\nid = \"{e}\"\nname = \"A\"\nkind = \"registry\"\npath = 'HKCU\\X'\nvalue = \"v\"\nexpected = {e}\n");
        let cfg = parse(&[check("0"), check("true"), check("'0'")].concat()).unwrap();
        let got: Vec<Expected> = cfg
            .checks
            .into_iter()
            .map(|c| match c.kind {
                Kind::Registry { expected, .. } => expected,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(got, [Expected::Int(0), Expected::Bool(true), Expected::Text("0".into())]);
    }

    const TWO: &str =
        "[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"process_absent\"\nprocess = \"x\"\n\n[[check]]\nid = \"b\"\nname = \"B\"\ngroup = \"G\"\nkind = \"disk_free\"\ndrive = \"C:\"\nmin_gb = 20\n";

    fn ids(text: &str) -> Vec<String> {
        parse(text).unwrap().checks.into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn optional_fields_take_defaults() {
        let cfg = parse(TWO).unwrap();
        let a = &cfg.checks[0];
        assert_eq!((a.group.as_str(), a.note.as_str(), a.fix.is_none(), a.fix_admin.is_none()), ("Other", "", true, true));
        assert!(matches!(cfg.checks[1].kind, Kind::DiskFree { min_gb: 20, .. }));
        assert!(cfg.watch.removed_store_apps.is_empty());
        let empty = parse("").unwrap();
        assert!(empty.checks.is_empty());
    }

    #[test]
    fn errors_say_what_is_wrong() {
        let missing = parse("[[check]]\nid = \"a\"\nkind = \"process_absent\"\nprocess = \"x\"\n").unwrap_err();
        assert!(missing.starts_with("checks.toml has an error") && missing.contains("line") && missing.contains("name"), "{missing}");
        let kind = parse("[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"nonsense\"\n").unwrap_err();
        assert!(kind.contains("nonsense"), "{kind}");
        let syntax = parse("[[check]]\nid = \"a\nname = \"A\"\n").unwrap_err();
        assert!(syntax.contains("line 2"), "{syntax}");
    }

    #[test]
    fn removed_check_can_be_added_back() {
        let block = block_in(TWO, "a").unwrap();
        assert_eq!(block, "[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"process_absent\"\nprocess = \"x\"");
        let (without, removed) = without_check(TWO, "a");
        assert!(removed);
        assert_eq!(ids(&without), ["b"]);
        assert_eq!(ids(&with_check(&without, &block).unwrap()), ["b", "a"]);
        assert!(block_in(TWO, "nope").is_none());
        // Only the exact id counts, not one that starts the same.
        assert!(block_in(TWO, "b").unwrap().contains("min_gb = 20") && block_in(&TWO.replace("\"b\"", "\"ab\""), "a").unwrap().contains("process"));
    }

    #[test]
    fn adding_a_check_refuses_a_broken_file() {
        assert!(with_check(TWO, "[[check]]\nid = \"a\"\nname = \"Again\"\nkind = \"process_absent\"\nprocess = \"y\"\n").unwrap_err().contains("used twice"));
        assert!(with_check(TWO, "[[check]]\nid = \"c\"\n").is_err());
        // A file without a final newline still gets the new check on its own line.
        let added = with_check(TWO.trim_end(), "[[check]]\nid = \"c\"\nname = \"C\"\nkind = \"process_absent\"\nprocess = \"z\"\n").unwrap();
        assert_eq!(ids(&added), ["a", "b", "c"]);
    }

    #[test]
    fn built_check_gets_a_free_id() {
        let mut t = toml::Table::new();
        for (k, v) in [("id", "tweak-x"), ("name", "X"), ("kind", "registry"), ("path", r"HKCU\Software\X"), ("value", "v")] {
            t.insert(k.into(), v.into());
        }
        t.insert("expected".into(), 1.into());
        let (id, text) = table_text(t.clone(), &["a".into()]).unwrap();
        assert_eq!(id, "tweak-x");
        let (id, text2) = table_text(t, &["tweak-x".into(), "tweak-x-2".into()]).unwrap();
        assert_eq!(id, "tweak-x-3");
        let both = with_check(&with_check(TWO, &text).unwrap(), &text2).unwrap();
        let cfg = parse(&both).unwrap();
        let c = cfg.checks.iter().find(|c| c.id == "tweak-x-3").unwrap();
        assert!(matches!(&c.kind, Kind::Registry { path, expected: Expected::Int(1), .. } if path == r"HKCU\Software\X"));
    }

    #[test]
    fn backups_round_trip() {
        let root = std::env::temp_dir().join(format!("argus-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (file, dir) = (root.join("checks.toml"), root.join("backups"));
        assert_eq!(backup_file(&file, &dir), Ok(None));
        std::fs::write(&file, TWO).unwrap();
        let first = backup_file(&file, &dir).unwrap().unwrap();
        std::fs::write(&file, "not toml [").unwrap();
        // Two backups in the same second must not overwrite each other.
        let second = backup_file(&file, &dir).unwrap().unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read_to_string(&first).unwrap(), TWO);
        let list = backups_in(&dir);
        assert_eq!(list.len(), 2);
        let count = |p: &PathBuf| list.iter().find(|b| &b.path == p).unwrap().checks;
        assert_eq!((count(&first), count(&second)), (Some(2), None));
        assert!(backups_in(&root.join("none")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn merged_pattern_dedupes_and_trims() {
        assert_eq!(merged_pattern("", &[name_pattern("A.B")]), r"^A\.B$");
        assert_eq!(merged_pattern(r" ^A\.B$ | | C ", &[name_pattern("A.B"), "C".into(), name_pattern("D+")]), r"^A\.B$|C|^D\+$");
        assert_eq!(merged_pattern(r"^A\.B$", &[name_pattern("a.b")]), r"^A\.B$", "the same app in another case isn't added twice");
        assert_eq!(merged_pattern(r"a\.b", &[name_pattern("A.B")]), r"^A\.B$", "an old unanchored part is upgraded whatever its case");
    }

    #[test]
    fn a_multiline_fix_is_replaced_and_removed_whole() {
        let text = "[[check]]\nid = \"a\"\nname = \"A\"\nkind = \"process_absent\"\nprocess = \"x\"\nfix = '''\nStop-Process x\nWrite-Output done\n'''\nfix_admin = false\n\n[[check]]\nid = \"b\"\nname = \"B\"\nkind = \"process_absent\"\nprocess = \"y\"\n";
        let set = with_field(text, "a", "fix", &toml::Value::String("one\ntwo".into())).unwrap();
        let c = parse(&set).unwrap();
        assert_eq!(c.checks[0].fix.as_deref(), Some("one\ntwo"));
        assert_eq!(c.checks[0].fix_admin, Some(false));
        assert!(!set.contains("Stop-Process"), "{set}");
        let gone = with_field_as(&set, "a", "fix", None).unwrap();
        let c = parse(&gone).unwrap();
        assert!(c.checks[0].fix.is_none() && c.checks[1].id == "b", "{gone}");
        assert_eq!(with_field_as(&gone, "b", "fix", None).unwrap(), gone, "nothing to remove");
    }

    #[test]
    fn watch_section_is_created_when_missing() {
        let out = with_removed_apps(TWO, &[name_pattern("Clipchamp.Clipchamp")]);
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.watch.removed_store_apps, r"^Clipchamp\.Clipchamp$");
        assert_eq!(ids(&out), ["a", "b", "removed-store"]);
        let empty = parse(&with_removed_apps("", &["X".into()])).unwrap();
        assert_eq!(watched_removed_apps(&empty), ["X"]);
    }
}
