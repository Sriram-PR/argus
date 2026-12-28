use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_CHECKS: &str = include_str!("../checks.default.toml");

pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    home.join("Tools").join("argus")
}
pub fn checks_file() -> PathBuf { data_dir().join("checks.toml") }
pub fn log_file() -> PathBuf { data_dir().join("argus.log") }
pub fn state_file() -> PathBuf { data_dir().join("app-state.json") }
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
        let cfg = parse(DEFAULT_CHECKS).unwrap();
        assert!(!cfg.checks.is_empty());
        for c in &cfg.checks {
            if let Kind::StoreAppsAbsent { pattern } | Kind::ProgramsAbsent { pattern } = &c.kind {
                regex::Regex::new(pattern).unwrap_or_else(|e| panic!("{}: {e}", c.id));
            }
        }
        regex::Regex::new(&cfg.watch.removed_store_apps).unwrap();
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
