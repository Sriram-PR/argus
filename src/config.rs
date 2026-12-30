use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_CHECKS: &str = include_str!("../checks.default.toml");

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub toml: &'static str,
}

/// Ready-made sets of checks. The first is what a new install starts with.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "common",
        name: "Common",
        description: "A small safe set for any PC: free space on C:, suggested apps, advertising ID, tailored experiences, update peer sharing and Game Bar recording.",
        toml: DEFAULT_CHECKS,
    },
    Preset {
        id: "author",
        name: "Author's setup",
        description: "The checks argus was built around: OneDrive removed, update policies, startup apps, Samsung Magician, FxSound and a Linux dual boot. Many only make sense on that PC.",
        toml: include_str!("../presets/author.toml"),
    },
];

pub fn data_dir() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("AppData").join("Local")
    });
    local.join("argus")
}

/// Earlier versions kept their data in %USERPROFILE%\Tools\argus, often next to the exe itself.
fn old_data_dir() -> Option<PathBuf> { std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Tools").join("argus")) }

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

pub fn checks_file() -> PathBuf { data_dir().join("checks.toml") }
pub fn log_file() -> PathBuf { data_dir().join("argus.log") }
pub fn state_file() -> PathBuf { data_dir().join("app-state.json") }
pub fn fixes_dir() -> PathBuf { data_dir().join("fixes") }
pub fn backups_dir() -> PathBuf { data_dir().join("backups") }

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

fn default_group() -> String { "Other".into() }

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
    Registry { path: String, value: String, expected: Expected },
    RegistryAbsent { path: String, value: String },
    StartupRun { hive: String, value: String },
    StartupFolder { scope: String, file: String },
    TaskDisabled { task: String },
    TasksAbsent { task: String },
    Service { service: String, start: String },
    DeliveryOptimization { expected: String },
    KnownFolder { value: String, expected: String },
    JsonFlag { file: String, pointer: String, expected: Expected },
    StoreAppsAbsent { pattern: String },
    ProgramsAbsent { pattern: String },
    ProcessAbsent { process: String },
    DiskFree { drive: String, min_gb: u64 },
}

impl Kind {
    pub fn describe(&self) -> String {
        match self {
            Kind::Registry { path, value, expected } => format!("Registry {path}\\{value} = {expected}"),
            Kind::RegistryAbsent { path, value } => format!("Registry {path}\\{value} must not exist"),
            Kind::StartupRun { hive, value } => format!("Startup entry '{value}' ({hive} Run) is disabled"),
            Kind::StartupFolder { scope, file } => format!("Startup shortcut '{file}' ({scope} users) is disabled"),
            Kind::TaskDisabled { task } => format!("Scheduled task '{task}' is disabled"),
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
}

/// Copies checks.toml to backups\checks-<time>.toml, if there is one. Returns the backup's path.
pub fn backup_current() -> Result<Option<PathBuf>, String> {
    let path = checks_file();
    if !path.exists() {
        return Ok(None);
    }
    std::fs::create_dir_all(backups_dir()).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let to = (1..).map(|n| backups_dir().join(if n == 1 { format!("checks-{stamp}.toml") } else { format!("checks-{stamp}-{n}.toml") })).find(|p| !p.exists()).unwrap();
    std::fs::copy(&path, &to).map_err(|e| format!("could not back up checks.toml: {e}"))?;
    Ok(Some(to))
}

/// Replaces checks.toml with a preset after backing up the current file. Returns the backup's path.
pub fn apply_preset(id: &str) -> Result<Option<PathBuf>, String> {
    let preset = PRESETS.iter().find(|p| p.id == id).ok_or_else(|| format!("unknown preset '{id}'"))?;
    parse(preset.toml)?;
    let backup = backup_current()?;
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    std::fs::write(checks_file(), preset.toml).map_err(|e| format!("could not write checks.toml: {e}"))?;
    Ok(backup)
}

pub struct Backup {
    pub path: PathBuf,
    pub when: chrono::DateTime<chrono::Local>,
    /// None if the file can't be read as checks.
    pub checks: Option<usize>,
}

/// Saved copies of checks.toml, newest first.
pub fn backups() -> Vec<Backup> {
    let mut list: Vec<Backup> = std::fs::read_dir(backups_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .filter_map(|e| {
            let when = e.metadata().ok()?.modified().ok()?.into();
            let checks = std::fs::read_to_string(e.path()).ok().and_then(|t| parse(&t).ok()).map(|c| c.checks.len());
            Some(Backup { path: e.path(), when, checks })
        })
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.when));
    list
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
    let mut text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(check);
    parse(&text)?;
    std::fs::write(&path, text).map_err(|e| e.to_string())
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
pub fn add_check_table(mut check: toml::Table) -> Result<String, String> {
    let taken: Vec<String> = load().map(|c| c.checks.into_iter().map(|c| c.id).collect()).unwrap_or_default();
    let base = check.get("id").and_then(|v| v.as_str()).unwrap_or("check").to_string();
    let id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|i| !taken.contains(i)).unwrap();
    check.insert("id".into(), id.clone().into());
    let text = toml::to_string(&toml::Table::from_iter([("check".to_string(), toml::Value::Array(vec![check.into()]))])).map_err(|e| e.to_string())?;
    add_check(&text)?;
    Ok(id)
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

fn parse(text: &str) -> Result<Config, String> {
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
    fn bundled_checks_load_with_valid_patterns() {
        for p in PRESETS {
            let cfg = parse(p.toml).unwrap_or_else(|e| panic!("{}: {e}", p.id));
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
        let got: Vec<Expected> = cfg.checks.into_iter().map(|c| match c.kind { Kind::Registry { expected, .. } => expected, _ => unreachable!() }).collect();
        assert_eq!(got, [Expected::Int(0), Expected::Bool(true), Expected::Text("0".into())]);
    }
}
