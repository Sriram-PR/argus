use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_CHECKS: &str = include_str!("../checks.default.toml");

pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    home.join("Tools").join("argus")
}
/// argus was called Settings Watchdog until Dec 2026, with its files in Tools\watchdog.
pub fn migrate_from_watchdog() {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    let new = data_dir();
    let old = new.with_file_name("watchdog");
    if !new.join("app-state.json").exists() && old.join("app-state.json").exists() {
        let _ = std::fs::create_dir_all(&new);
        for (from, to) in [("checks.toml", "checks.toml"), ("app-state.json", "app-state.json"), ("watchdog.log", "argus.log"), ("fixes", "fixes"), ("state.json", "state.json")] {
            let _ = std::fs::rename(old.join(from), new.join(to));
        }
    }
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Classes\watchdog");
    let _ = hkcu.delete_subkey_all(r"Software\Classes\AppUserModelId\SettingsWatchdog");
    if let Ok(run) = hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_ALL_ACCESS) {
        if run.delete_value("SettingsWatchdog").is_ok() {
            if let Ok(exe) = std::env::current_exe() {
                let _ = run.set_value("argus", &format!("\"{}\"", exe.display()));
            }
        }
    }
}

pub fn checks_file() -> PathBuf { data_dir().join("checks.toml") }
pub fn log_file() -> PathBuf { data_dir().join("argus.log") }
pub fn state_file() -> PathBuf { data_dir().join("app-state.json") }
pub fn old_state_file() -> PathBuf { data_dir().join("state.json") }
pub fn fixes_dir() -> PathBuf { data_dir().join("fixes") }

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

pub fn load() -> Result<Config, String> {
    let path = checks_file();
    if !path.exists() {
        let _ = std::fs::create_dir_all(data_dir());
        std::fs::write(&path, DEFAULT_CHECKS).map_err(|e| format!("could not create {}: {e}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let cfg: Config = toml::from_str(&text).map_err(|e| format!("checks.toml has an error: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    for c in &cfg.checks {
        if !seen.insert(c.id.clone()) {
            return Err(format!("checks.toml: the id '{}' is used twice", c.id));
        }
    }
    Ok(cfg)
}
