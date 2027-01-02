use crate::config::{Check, Config, Expected, Kind};
use crate::state::{self, CheckResult, Finding, Status, UpdateReport};
use crate::time::{Dur, Time};
use regex::Regex;
use serde::Deserialize;
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use winreg::enums::*;
use winreg::RegKey;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub enum RegVal {
    Int(i64),
    Text(String),
    Bin(Vec<u8>),
}

fn split_hive(path: &str) -> Option<(RegKey, String)> {
    let p = path.replace(":\\", "\\");
    let (hive, rest) = p.split_once('\\').unwrap_or((p.as_str(), ""));
    let key = match hive.to_ascii_uppercase().as_str() {
        "HKLM" | "HKEY_LOCAL_MACHINE" => RegKey::predef(HKEY_LOCAL_MACHINE),
        "HKU" | "HKEY_USERS" => RegKey::predef(HKEY_USERS),
        "HKCU" | "HKEY_CURRENT_USER" => RegKey::predef(HKEY_CURRENT_USER),
        _ => return None,
    };
    Some((key, rest.to_string()))
}

pub fn open_key(path: &str) -> Option<RegKey> {
    let (root, sub) = split_hive(path)?;
    root.open_subkey_with_flags(sub, KEY_READ | KEY_WOW64_64KEY).ok()
}

pub fn reg_read(path: &str, name: &str) -> Option<RegVal> {
    let key = open_key(path)?;
    let raw = key.get_raw_value(name).ok()?;
    Some(convert(&raw.bytes, raw.vtype))
}

fn convert(bytes: &[u8], vtype: RegType) -> RegVal {
    match vtype {
        REG_DWORD if bytes.len() >= 4 => RegVal::Int(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64),
        REG_QWORD if bytes.len() >= 8 => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[..8]);
            RegVal::Int(u64::from_le_bytes(b) as i64)
        }
        REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ => {
            let u: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            RegVal::Text(String::from_utf16_lossy(&u).trim_end_matches('\0').to_string())
        }
        _ => RegVal::Bin(bytes.to_vec()),
    }
}

impl std::fmt::Display for RegVal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegVal::Int(i) => write!(f, "{i}"),
            RegVal::Text(s) => write!(f, "{s}"),
            RegVal::Bin(b) => write!(f, "{}", b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")),
        }
    }
}

/// A flags value as a number, whether Windows stored it as a DWORD or as text (the accessibility Flags are text).
fn bits_of(v: &RegVal) -> Option<u32> {
    match v {
        RegVal::Int(n) => u32::try_from(*n).ok(),
        RegVal::Text(t) => t.trim().parse().ok(),
        RegVal::Bin(_) => None,
    }
}

fn matches_expected(v: &RegVal, e: &Expected) -> bool {
    match (v, e) {
        (RegVal::Int(a), Expected::Int(b)) => a == b,
        (RegVal::Int(a), Expected::Bool(b)) => (*a != 0) == *b,
        (RegVal::Text(a), Expected::Text(b)) => a.eq_ignore_ascii_case(b),
        (RegVal::Text(a), Expected::Int(b)) => a.trim() == b.to_string(),
        _ => false,
    }
}

/// StartupApproved: first byte even = enabled, odd = disabled, missing = enabled.
pub fn approved_enabled(approved_path: &str, name: &str) -> bool {
    match reg_read(approved_path, name) {
        Some(RegVal::Bin(b)) if !b.is_empty() => b[0] % 2 == 0,
        _ => true,
    }
}

const HKCU_APPROVED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const HKLM_APPROVED: &str = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

pub fn run_key(hive: &str) -> (&'static str, String) {
    match hive.to_ascii_uppercase().as_str() {
        "HKLM" => (r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run", format!(r"{HKLM_APPROVED}\Run")),
        "HKLM32" => (r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", format!(r"{HKLM_APPROVED}\Run32")),
        _ => (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", format!(r"{HKCU_APPROVED}\Run")),
    }
}

pub fn startup_folder(scope: &str) -> (std::path::PathBuf, String) {
    if scope.eq_ignore_ascii_case("all") {
        let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
        (std::path::PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs\StartUp"), format!(r"{HKLM_APPROVED}\StartupFolder"))
    } else {
        let ad = std::env::var("APPDATA").unwrap_or_default();
        (std::path::PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs\Startup"), format!(r"{HKCU_APPROVED}\StartupFolder"))
    }
}

pub fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"%([^%]+)%").unwrap());
    re.replace_all(s, |c: &regex::Captures| std::env::var(&c[1]).unwrap_or_else(|_| c[0].to_string())).into_owned()
}

fn installed_programs() -> Vec<String> {
    let mut out = vec![];
    for (root, path, flags) in [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", 0),
    ] {
        if let Ok(k) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | flags) {
            for sub in k.enum_keys().flatten() {
                if let Ok(sk) = k.open_subkey_with_flags(&sub, KEY_READ | flags) {
                    if let Ok(n) = sk.get_value::<String, _>("DisplayName") {
                        if !n.trim().is_empty() {
                            out.push(n);
                        }
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn enabled_startup() -> Vec<String> {
    let mut out = vec![];
    for hive in ["HKCU", "HKLM", "HKLM32"] {
        let (run, approved) = run_key(hive);
        if let Some(k) = open_key(run) {
            for (name, _) in k.enum_values().flatten() {
                if !name.is_empty() && approved_enabled(&approved, &name) {
                    out.push(name);
                }
            }
        }
    }
    for scope in ["user", "all"] {
        let (dir, approved) = startup_folder(scope);
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if e.path().is_file() && !n.eq_ignore_ascii_case("desktop.ini") && approved_enabled(&approved, &n) {
                    out.push(n);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[derive(serde::Deserialize, Clone)]
pub struct ServiceInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Display")]
    pub display: String,
    #[serde(rename = "Start")]
    pub start: String,
}

/// Installed services with their display names, for picking one to watch.
pub fn service_list() -> Result<Vec<ServiceInfo>, String> {
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8\nConvertTo-Json -Compress -InputObject @(Get-Service | Sort-Object DisplayName | ForEach-Object { @{ Name = $_.Name; Display = $_.DisplayName; Start = \"$($_.StartType)\" } })";
    let list: Vec<ServiceInfo> = crate::maint::powershell_json(script, std::time::Duration::from_secs(60))?;
    // Per-user copies (AarSvc_a2089) get a new suffix each sign-in, so a check on one would soon point at nothing.
    Ok(list.into_iter().filter(|s| crate::autoruns::base_service_name(&s.name) == s.name).collect())
}

#[derive(serde::Deserialize, Clone)]
pub struct TaskInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "State")]
    pub state: String,
}

/// Scheduled tasks with their folder and state, for picking one to keep off.
pub fn task_list() -> Result<Vec<TaskInfo>, String> {
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8\nConvertTo-Json -Compress -InputObject @(Get-ScheduledTask | Sort-Object TaskName | ForEach-Object { @{ Name = $_.TaskName; Path = $_.TaskPath; State = \"$($_.State)\" } })";
    crate::maint::powershell_json(script, std::time::Duration::from_secs(60))
}

/// Drive letters of fixed disks, like `C:`.
pub fn fixed_drives() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:", (b'A' + i) as char))
        .filter(|d| {
            let root: Vec<u16> = format!("{d}\\").encode_utf16().chain([0]).collect();
            unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
        })
        .collect()
}

/// The field a check compares against and the value the setting has now, for accepting a change made on purpose.
/// None for kinds with nothing to compare, or when the setting can't be read.
pub fn current_expected(kind: &Kind) -> Option<(&'static str, toml::Value)> {
    match kind {
        Kind::Registry { path, value, .. } => match reg_read(path, value)? {
            RegVal::Int(n) => Some(("expected", n.into())),
            RegVal::Text(t) => Some(("expected", t.into())),
            RegVal::Bin(_) => None,
        },
        Kind::Service { service, .. } => service_start(service).filter(|s| s != "Unknown").map(|s| ("start", s.into())),
        Kind::KnownFolder { value, .. } => match reg_read(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders", value)? {
            RegVal::Text(t) => Some(("expected", t.into())),
            _ => None,
        },
        Kind::JsonFlag { file, pointer, .. } => {
            let text = std::fs::read_to_string(expand_env(file)).ok()?;
            match serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).ok()?.pointer(pointer)? {
                serde_json::Value::Bool(b) => Some(("expected", (*b).into())),
                serde_json::Value::Number(n) => Some(("expected", n.as_i64()?.into())),
                serde_json::Value::String(t) => Some(("expected", t.clone().into())),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Windows treats package names without regard to case, so the watch list does too.
fn package_regex(pattern: &str) -> Result<Regex, regex::Error> {
    regex::RegexBuilder::new(pattern).case_insensitive(true).build()
}

fn service_start(name: &str) -> Option<String> {
    let path = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}");
    open_key(&path)?;
    Some(
        match reg_read(&path, "Start") {
            Some(RegVal::Int(2)) => "Automatic",
            Some(RegVal::Int(3)) => "Manual",
            Some(RegVal::Int(4)) => "Disabled",
            Some(RegVal::Int(0)) => "Boot",
            Some(RegVal::Int(1)) => "System",
            _ => "Unknown",
        }
        .to_string(),
    )
}

fn glob_to_regex(glob: &str) -> Regex {
    let esc = regex::escape(glob).replace(r"\*", ".*").replace(r"\?", ".");
    Regex::new(&format!("(?i)^{esc}$")).unwrap()
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct Snapshot {
    pub appx: Option<Vec<Appx>>,
    pub appx_error: Option<String>,
    pub tasks: Option<Vec<Task>>,
    pub tasks_error: Option<String>,
    pub do_mode: Option<String>,
    pub do_error: Option<String>,
    pub procs: Option<Vec<String>>,
    pub procs_error: Option<String>,
    pub events: Option<Vec<Event>>,
    pub whea: Option<Vec<Event>>,
    pub crashes: Option<Vec<Crash>>,
    pub disks: Option<Vec<crate::maint::Disk>>,
    pub updates: Option<Vec<Event>>,
    pub wakes: Option<Vec<Wake>>,
}

/// A wake from sleep, from Power-Troubleshooter's event: the device that woke the PC, or the task
/// behind a wake timer.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Wake {
    #[serde(rename = "Time")]
    pub time: String,
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "Owner")]
    pub owner: String,
    #[serde(rename = "Context")]
    pub context: String,
}

/// A blue screen, unexpected shutdown, graphics driver reset or app crash from the event logs.
#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Crash {
    #[serde(rename = "Time")]
    pub time: String,
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "Id")]
    pub id: u32,
    #[serde(rename = "Data")]
    pub data: Vec<String>,
    #[serde(rename = "Msg")]
    pub msg: String,
}

/// Names for the stop codes people actually run into; others show as the bare code.
fn stop_code_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x0A => "IRQL_NOT_LESS_OR_EQUAL",
        0x1A => "MEMORY_MANAGEMENT",
        0x1E => "KMODE_EXCEPTION_NOT_HANDLED",
        0x3B => "SYSTEM_SERVICE_EXCEPTION",
        0x50 => "PAGE_FAULT_IN_NONPAGED_AREA",
        0x7E => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
        0x9F => "DRIVER_POWER_STATE_FAILURE",
        0xD1 => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
        0xEF => "CRITICAL_PROCESS_DIED",
        0x116 => "VIDEO_TDR_FAILURE",
        0x117 => "VIDEO_TDR_TIMEOUT_DETECTED",
        0x124 => "WHEA_UNCORRECTABLE_ERROR",
        0x133 => "DPC_WATCHDOG_VIOLATION",
        0x139 => "KERNEL_SECURITY_CHECK_FAILURE",
        _ => return None,
    })
}

fn local_time(t: &str) -> String {
    Time::parse(t).map(|t| t.format("%d %b %H:%M")).unwrap_or_default()
}

/// Defender's signature updates arrive several times a day and Store app updates are listed by product id;
/// neither is the kind of update this report is for.
fn worth_reporting(title: &str) -> bool {
    let store_id = title.len() > 13 && title.as_bytes()[12] == b'-' && title[..12].bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    !store_id && !title.contains("Security Intelligence Update")
}

/// Adds installed updates to the open report when they came within 3 hours of it, else starts a new one.
pub fn file_updates(reports: &mut Vec<UpdateReport>, updates: &[(Time, String)]) {
    for (time, title) in updates {
        match reports.last_mut() {
            Some(r) if !r.done && (*time - r.installed).num_minutes().abs() <= 180 => {
                if !r.titles.contains(title) {
                    r.titles.push(title.clone());
                }
            }
            _ => reports.push(UpdateReport { installed: *time, titles: vec![title.clone()], found: vec![], done: false, dismissed: false }),
        }
    }
    let excess = reports.len().saturating_sub(20);
    reports.drain(..excess);
}

/// Adds this run's changes to open reports and closes those that have seen a restart since the install,
/// or that needed none, or are 3 days old. Returns the ones closed now.
pub fn close_reports(reports: &mut [UpdateReport], changes: &[String], booted: Time, restart_pending: bool, now: Time) -> Vec<UpdateReport> {
    let mut closed = vec![];
    for r in reports.iter_mut().filter(|r| !r.done) {
        for c in changes {
            if !r.found.contains(c) {
                r.found.push(c.clone());
            }
        }
        let age = now - r.installed;
        if booted > r.installed || (!restart_pending && age.num_minutes() >= 60) || age.num_days() >= 3 {
            r.done = true;
            closed.push(r.clone());
        }
    }
    closed
}

pub fn report_title(r: &UpdateReport) -> String {
    match r.titles.len() {
        0 => "Windows update".into(),
        1 => r.titles[0].clone(),
        n => format!("{} and {} more", r.titles[0], n - 1),
    }
}

fn booted_at(now: Time) -> Time {
    let ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    now - Dur::milliseconds(ms as i64)
}

fn restart_pending() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired").is_ok()
}

/// Wakes you didn't cause: wake timers, network adapters and other devices. The power button, lid,
/// keyboard, mouse and USB controllers (which they wake through) are left out, as that's usually you.
pub fn wake_findings(wakes: &[Wake]) -> Vec<String> {
    let you = Regex::new(r"(?i)power button|lid|keyboard|mouse|\bhid\b|touchpad|usb|fingerprint").unwrap();
    let mut out = vec![];
    for w in wakes {
        let when = local_time(&w.time);
        let (owner, context, source) = (w.owner.trim(), w.context.trim(), w.source.trim());
        if !owner.is_empty() || !context.is_empty() {
            let what = if context.is_empty() { owner } else { context };
            out.push(format!("PC woke itself from sleep ({when}): wake timer set by {what}"));
        } else if source.is_empty() {
            out.push(format!("PC woke from sleep ({when}): Windows didn't record why"));
        } else if !you.is_match(source) {
            out.push(format!("PC woke from sleep ({when}): woken by {source}"));
        }
    }
    out
}

fn version_parts(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

/// Drivers not from Microsoft, by name. One that disappears was usually swapped for a Microsoft driver
/// by Windows Update, since unplugged devices keep their entry.
pub fn driver_findings(before: &std::collections::BTreeMap<String, String>, now: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let mut out = vec![];
    for (name, ver) in now {
        match before.get(name) {
            Some(old) if old != ver && version_parts(ver) < version_parts(old) => out.push(format!("Driver rolled back: {name} {old} → {ver}")),
            Some(old) if old != ver => out.push(format!("Driver updated: {name} {old} → {ver}")),
            None => out.push(format!("New driver installed: {name} {ver}")),
            _ => {}
        }
    }
    for (name, old) in before {
        if !now.contains_key(name) {
            out.push(format!("Driver removed or replaced by a Microsoft one: {name} {old}"));
        }
    }
    out
}

/// Disks whose health Windows now reports differently from the last check. New disks aren't reported.
pub fn disk_findings(before: &std::collections::BTreeMap<String, String>, now: &[crate::maint::Disk]) -> Vec<String> {
    now.iter().filter_map(|d| before.get(&d.name).filter(|was| **was != d.health).map(|was| format!("Disk health changed: {} is now {} (was {was})", d.name, d.health))).collect()
}

/// One finding per blue screen, unexpected shutdown and driver reset; app crashes grouped per app.
pub fn crash_findings(events: &[Crash]) -> Vec<String> {
    let mut out = vec![];
    let mut apps: Vec<(String, String, usize, String)> = vec![];
    let hex = Regex::new(r"0x[0-9a-fA-F]+").unwrap();
    for e in events {
        let when = local_time(&e.time);
        match (e.source.as_str(), e.id) {
            ("Microsoft-Windows-WER-SystemErrorReporting", 1001) => {
                let code = hex.find(&e.msg).and_then(|m| u32::from_str_radix(m.as_str().trim_start_matches("0x"), 16).ok());
                let what = match code {
                    Some(c) => format!("stop code 0x{c:X}{}", stop_code_name(c).map(|n| format!(" {n}")).unwrap_or_default()),
                    None => "stop code not recorded".into(),
                };
                out.push(format!("Blue screen: {what} ({when})"));
            }
            // A blue screen also logs this, with its stop code; that one already has its own finding.
            ("Microsoft-Windows-Kernel-Power", 41) if e.data.first().is_none_or(|c| c == "0") => {
                out.push(format!("Unexpected shutdown: Windows restarted without shutting down cleanly ({when})"));
            }
            ("Display", 4101) => {
                let driver = e.msg.split_whitespace().skip_while(|w| !w.eq_ignore_ascii_case("driver")).nth(1).unwrap_or("unknown").to_string();
                out.push(format!("Graphics driver stopped responding and recovered: {driver} ({when})"));
            }
            ("Application Error", 1000) => {
                let app = e.data.first().cloned().unwrap_or_default();
                let module = e.data.get(3).cloned().unwrap_or_default();
                match apps.iter_mut().find(|a| a.0.eq_ignore_ascii_case(&app)) {
                    Some(a) => {
                        a.2 += 1;
                        a.3 = when;
                    }
                    None => apps.push((app, module, 1, when)),
                }
            }
            _ => {}
        }
    }
    for (app, module, n, when) in apps {
        let times = if n == 1 { String::new() } else { format!(" {n} times") };
        let place = if module.is_empty() || module.eq_ignore_ascii_case(&app) { String::new() } else { format!(" in {module}") };
        out.push(format!("App crashed{times}: {app}{place} ({when})"));
    }
    out
}

/// One finding per distinct error and minute: both threads of a core often report the same error
/// together, and identical lines would be impossible to tell apart.
fn whea_findings(lines: &[(String, String)]) -> Vec<String> {
    let mut counted: Vec<(&str, &str, usize)> = vec![];
    for (line, when) in lines {
        match counted.iter_mut().find(|(l, w, _)| l == line && w == when) {
            Some(c) => c.2 += 1,
            None => counted.push((line, when, 1)),
        }
    }
    counted.into_iter().map(|(line, when, n)| if n == 1 { format!("{line} ({when})") } else { format!("{line} ({when}, {n} times)") }).collect()
}

pub fn whea_line(msg: &str) -> String {
    whea_line_with(msg, crate::cpu::map())
}

/// `whea_line` with the processor layout given, so it can be tested.
fn whea_line_with(msg: &str, cpus: &[crate::cpu::Logical]) -> String {
    let field = |key: &str| msg.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim().to_string());
    let first = msg.lines().next().unwrap_or("").to_lowercase();
    // "uncorrected" contains "corrected", so it has to be looked for first.
    let kind = if first.contains("uncorrected") {
        "uncorrected"
    } else if first.contains("corrected") {
        "corrected"
    } else if first.contains("fatal") {
        "fatal"
    } else {
        "logged"
    };
    let mut parts = vec![];
    if let Some(c) = field("Reported by component:") {
        parts.push(c);
    }
    if let Some(t) = field("Error Type:") {
        parts.push(t.to_lowercase());
    }
    let mut line = format!("Hardware error, {kind}: {}", if parts.is_empty() { first.clone() } else { parts.join(", ") });
    if let Some(apic) = field("Processor APIC ID:") {
        // Windows logs the processor's own APIC ID; name the core and the CPU numbers Windows shows instead.
        let named = apic.parse().ok().and_then(|a| crate::cpu::describe(a, cpus));
        line.push_str(&match named {
            Some(core) => format!(" on {core}"),
            None => format!(" (APIC ID {apic})"),
        });
    }
    line
}

#[derive(Deserialize, Debug, Clone)]
pub struct Appx {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "IsFramework", default)]
    pub is_framework: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Task {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "State")]
    pub state: String,
    #[serde(rename = "Path", default)]
    pub path: String,
    #[serde(rename = "Run", default)]
    pub run: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Event {
    #[serde(rename = "Time")]
    pub time: String,
    #[serde(rename = "Msg")]
    pub msg: String,
}

const SNAPSHOT_PS: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$r = @{}
try { $r.appx = @(Get-AppxPackage | ForEach-Object { @{ Name = $_.Name; IsFramework = [bool]$_.IsFramework } }) } catch { $r.appx_error = $_.Exception.Message }
try { $r.tasks = @(Get-ScheduledTask | ForEach-Object { @{ Name = $_.TaskName; State = "$($_.State)"; Path = "$($_.TaskPath)"; Run = (@($_.Actions | Where-Object Execute | ForEach-Object { "$($_.Execute) $($_.Arguments)".Trim() }) -join ' ; ') } }) } catch { $r.tasks_error = $_.Exception.Message }
try { $r.do_mode = "$((Get-DOConfig).DownloadMode)"; if (-not $r.do_mode) { throw 'no download mode returned' } } catch { $r.do_mode = $null; $r.do_error = $_.Exception.Message }
try { $r.procs = @(Get-Process | Select-Object -ExpandProperty ProcessName -Unique) } catch { $r.procs_error = $_.Exception.Message }
try {
  $since = [datetime]::Parse('__SINCE__', [Globalization.CultureInfo]::InvariantCulture)
  $evts = @(Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-AppXDeploymentServer/Operational'; StartTime = $since } -ErrorAction SilentlyContinue)
  $r.events = @($evts | ForEach-Object { @{ Time = $_.TimeCreated.ToString('o'); Msg = (($_.Message -split "`n")[0]).Trim() } })
} catch { }
try {
  $whea = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WHEA-Logger'; StartTime = $since } -ErrorAction SilentlyContinue)
  $r.whea = @($whea | ForEach-Object { @{ Time = $_.TimeCreated.ToString('o'); Msg = (($_.Message -split "`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ }) -join "`n") } })
} catch { }
try { $r.disks = @(Get-PhysicalDisk | ForEach-Object { @{ Name = $_.FriendlyName; Health = "$($_.HealthStatus)" } }) } catch { }
try {
  $sys = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 41,1001,4101; StartTime = $since } -ErrorAction SilentlyContinue | Where-Object { $_.ProviderName -in 'Microsoft-Windows-Kernel-Power','Microsoft-Windows-WER-SystemErrorReporting','Display' })
  $app = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error'; Id = 1000; StartTime = $since } -ErrorAction SilentlyContinue)
  $r.crashes = @(@($sys) + @($app) | Sort-Object TimeCreated | ForEach-Object { @{ Time = $_.TimeCreated.ToString('o'); Source = $_.ProviderName; Id = $_.Id; Data = @($_.Properties | Select-Object -First 8 | ForEach-Object { "$($_.Value)" }); Msg = (($_.Message -split "`n")[0]).Trim() } })
} catch { }
try {
  $wu = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WindowsUpdateClient'; Id = 19; StartTime = $since } -ErrorAction SilentlyContinue)
  $r.updates = @($wu | ForEach-Object { @{ Time = $_.TimeCreated.ToString('o'); Msg = "$($_.Properties[0].Value)" } })
} catch { }
try {
  $pw = @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Power-Troubleshooter'; Id = 1; StartTime = $since } -ErrorAction SilentlyContinue)
  $r.wakes = @($pw | ForEach-Object { $d = @{}; ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { $d[$_.Name] = "$($_.'#text')" }; @{ Time = $_.TimeCreated.ToString('o'); Source = $d.WakeSourceText; Owner = $d.WakeTimerOwner; Context = $d.WakeTimerContext } })
} catch { }
$r | ConvertTo-Json -Depth 4 -Compress
"#;

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    base64(&bytes)
}

/// Windows PowerShell 5.1 with no window. PSModulePath is cleared because a value inherited from
/// PowerShell 7 makes 5.1 load 7's modules, and cmdlets like Get-AuthenticodeSignature then fail.
pub fn powershell() -> std::process::Command {
    let mut c = std::process::Command::new("powershell.exe");
    c.env_remove("PSModulePath").creation_flags(CREATE_NO_WINDOW);
    c
}

pub fn snapshot(since: Time) -> Result<Snapshot, String> {
    let script = SNAPSHOT_PS.replace("__SINCE__", &since.format("%Y-%m-%dT%H:%M:%S").to_string());
    let out = crate::checks::powershell()
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded_command(&script)])
        .output()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let json = text.trim().trim_start_matches('\u{feff}');
    serde_json::from_str(json).map_err(|e| {
        let err = String::from_utf8_lossy(&out.stderr);
        format!("PowerShell snapshot unreadable ({e}); {}", err.lines().next().unwrap_or(""))
    })
}

/// A watched startup entry that's gone may only have moved: the check then follows it.
fn moved_or_missing(name: &str, missing: &str) -> Eval {
    match crate::startup::moved(name) {
        Some(e) if e.enabled => changed(format!("moved to {} as '{}' and starts with Windows again", e.place.describe(), e.name)),
        Some(e) => ok(format!("moved to {} as '{}', off", e.place.describe(), e.name)),
        None => cant(missing),
    }
}

struct Eval {
    status: Status,
    detail: String,
    items: Vec<String>,
}

fn ok(detail: impl Into<String>) -> Eval {
    Eval { status: Status::Ok, detail: detail.into(), items: vec![] }
}
fn changed(detail: impl Into<String>) -> Eval {
    Eval { status: Status::Changed, detail: detail.into(), items: vec![] }
}
fn cant(detail: impl Into<String>) -> Eval {
    Eval { status: Status::CantCheck, detail: detail.into(), items: vec![] }
}

struct Ctx<'a> {
    snap: &'a Result<Snapshot, String>,
    programs: Vec<String>,
}

impl Ctx<'_> {
    fn snap_part<'b, T>(&'b self, get: impl Fn(&'b Snapshot) -> (&'b Option<T>, &'b Option<String>)) -> Result<&'b T, String> {
        match self.snap {
            Err(e) => Err(e.clone()),
            Ok(s) => {
                let (v, err) = get(s);
                v.as_ref().ok_or_else(|| err.clone().unwrap_or_else(|| "not returned".into()))
            }
        }
    }
}

fn evaluate(check: &Check, ctx: &Ctx) -> Eval {
    match &check.kind {
        Kind::Registry { path, value, expected } => match reg_read(path, value) {
            None => changed(format!("expected {expected}, now not set")),
            Some(v) if matches_expected(&v, expected) => ok("as expected"),
            Some(v) => changed(format!("expected {expected}, now {v}")),
        },
        Kind::RegistryBitsOff { path, value, mask } => match reg_read(path, value) {
            None => changed("not set, so Windows uses its default, which has it on"),
            Some(v) => match bits_of(&v) {
                None => cant(format!("not a number: {v}")),
                Some(n) if n & mask == 0 => ok(format!("off ({n})")),
                Some(n) => changed(format!("on again ({n})")),
            },
        },
        Kind::RegistryAbsent { path, value } => match reg_read(path, value) {
            None => ok("not present"),
            Some(v) => changed(format!("present again: {v}")),
        },
        Kind::StartupRun { hive, value } => {
            let (run, approved) = run_key(hive);
            if reg_read(run, value).is_none() {
                moved_or_missing(value, "startup entry not found (renamed or uninstalled?)")
            } else if approved_enabled(&approved, value) {
                changed("set to start with Windows again")
            } else {
                ok("disabled")
            }
        }
        Kind::StartupFolder { scope, file } => {
            let (dir, approved) = startup_folder(scope);
            if !dir.join(file).exists() {
                moved_or_missing(file, "startup shortcut not found (renamed or uninstalled?)")
            } else if approved_enabled(&approved, file) {
                changed("set to start with Windows again")
            } else {
                ok("disabled")
            }
        }
        Kind::TaskDisabled { task, path } => match ctx.snap_part(|s| (&s.tasks, &s.tasks_error)) {
            Err(e) => cant(format!("could not list tasks: {e}")),
            Ok(tasks) => {
                let re = glob_to_regex(task);
                let found: Vec<&Task> = tasks.iter().filter(|t| re.is_match(&t.name) && path.as_ref().is_none_or(|p| p.eq_ignore_ascii_case(&t.path))).collect();
                if found.is_empty() {
                    cant("task not found (renamed or uninstalled?)")
                } else if found.iter().any(|t| t.state != "Disabled") {
                    changed("turned on again")
                } else {
                    ok("disabled")
                }
            }
        },
        Kind::TasksAbsent { task } => match ctx.snap_part(|s| (&s.tasks, &s.tasks_error)) {
            Err(e) => cant(format!("could not list tasks: {e}")),
            Ok(tasks) => {
                let re = glob_to_regex(task);
                let found: Vec<String> = tasks.iter().filter(|t| re.is_match(&t.name)).map(|t| t.name.clone()).collect();
                if found.is_empty() {
                    ok("none found")
                } else {
                    Eval { status: Status::Changed, detail: format!("back: {}", found.join(", ")), items: found }
                }
            }
        },
        Kind::Service { service, start } => match service_start(service) {
            None => cant("service not found (renamed or uninstalled?)"),
            Some(s) if s.eq_ignore_ascii_case(start) => ok(s),
            Some(s) => changed(format!("expected {start}, now {s}")),
        },
        Kind::DeliveryOptimization { expected } => match ctx.snap_part(|s| (&s.do_mode, &s.do_error)) {
            Err(e) => cant(format!("could not read mode: {e}")),
            Ok(m) if m.eq_ignore_ascii_case(expected) => ok(m.clone()),
            Ok(m) => changed(format!("expected {expected}, now {m}")),
        },
        Kind::KnownFolder { value, expected } => {
            let usf = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
            match reg_read(usf, value) {
                Some(RegVal::Text(t)) => {
                    let now = expand_env(&t);
                    let want = expand_env(expected);
                    if now.trim_end_matches('\\').eq_ignore_ascii_case(want.trim_end_matches('\\')) {
                        ok(now)
                    } else {
                        changed(format!("moved to {now}"))
                    }
                }
                _ => cant("folder setting not found"),
            }
        }
        Kind::JsonFlag { file, pointer, expected } => {
            let path = expand_env(file);
            let Ok(text) = std::fs::read_to_string(&path) else { return cant("settings file not found (moved or uninstalled?)") };
            let Ok(json) = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')) else { return cant("settings file unreadable") };
            match json.pointer(pointer) {
                None => cant(format!("{pointer} no longer in the file (format changed?)")),
                Some(v) => {
                    let same = match (v, expected) {
                        (serde_json::Value::Bool(a), Expected::Bool(b)) => a == b,
                        (serde_json::Value::Number(a), Expected::Int(b)) => a.as_i64() == Some(*b),
                        (serde_json::Value::String(a), Expected::Text(b)) => a == b,
                        _ => false,
                    };
                    if same {
                        ok(v.to_string())
                    } else {
                        changed(format!("expected {expected}, now {v}"))
                    }
                }
            }
        }
        Kind::StoreAppsAbsent { pattern } => match (ctx.snap_part(|s| (&s.appx, &s.appx_error)), package_regex(pattern)) {
            (_, Err(e)) => cant(format!("bad pattern: {e}")),
            (Err(e), _) => cant(format!("could not list Store apps: {e}")),
            (Ok(a), _) if a.len() < 10 => cant(format!("only {} Store apps listed", a.len())),
            (Ok(a), Ok(re)) => {
                let mut found: Vec<String> = a.iter().filter(|p| re.is_match(&p.name)).map(|p| p.name.clone()).collect();
                found.sort();
                found.dedup();
                if found.is_empty() {
                    ok("none installed")
                } else {
                    Eval { status: Status::Changed, detail: format!("back: {}", found.join(", ")), items: found }
                }
            }
        },
        Kind::ProgramsAbsent { pattern } => match Regex::new(pattern) {
            Err(e) => cant(format!("bad pattern: {e}")),
            Ok(_) if ctx.programs.len() < 10 => cant(format!("only {} installed programs listed", ctx.programs.len())),
            Ok(re) => {
                let found: Vec<String> = ctx.programs.iter().filter(|p| re.is_match(p)).cloned().collect();
                if found.is_empty() {
                    ok("none installed")
                } else {
                    Eval { status: Status::Changed, detail: format!("back: {}", found.join(", ")), items: found }
                }
            }
        },
        Kind::ProcessAbsent { process } => match ctx.snap_part(|s| (&s.procs, &s.procs_error)) {
            Err(e) => cant(format!("could not list processes: {e}")),
            Ok(p) => {
                if p.iter().any(|n| n.eq_ignore_ascii_case(process)) {
                    changed("running again")
                } else {
                    ok("not running")
                }
            }
        },
        Kind::DiskFree { drive, min_gb } => match disk_free_gb(drive) {
            None => cant(format!("can't read free space on {drive}")),
            Some(gb) if gb < *min_gb as f64 => changed(format!("{gb:.0} GB free, below {min_gb} GB")),
            Some(gb) => ok(format!("{gb:.0} GB free")),
        },
    }
}

fn disk_free_gb(drive: &str) -> Option<f64> {
    disk_space(drive).map(|(free, _)| free as f64 / 1024f64.powi(3))
}

/// Free and total bytes on a drive such as `C:`.
pub fn disk_space(drive: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = format!("{}\\", drive.trim_end_matches(['\\', '/']));
    let (mut free, mut total): (u64, u64) = (0, 0);
    let ok = unsafe { GetDiskFreeSpaceExW(crate::state::wide(&root).as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some((free, total))
}

#[derive(Default, Debug, Clone)]
pub struct Outcome {
    pub new_issues: Vec<String>,
    pub new_cant: Vec<String>,
    pub new_findings: Vec<String>,
    pub pause_notice: Option<String>,
    pub open_issues: Vec<String>,
    pub heartbeat: Option<(u32, usize)>,
    pub remind: bool,
    pub update_reports: Vec<String>,
}

/// Findings for startup entries and Store apps not seen before. None on the first run, when nothing is known
/// yet, nor for apps when they couldn't be listed this time.
fn new_startup_and_apps(known_startup: &[String], known_apps: &[String], startup_now: &[String], apps_now: Option<&[String]>) -> Vec<String> {
    let mut findings = vec![];
    if known_startup.is_empty() && known_apps.is_empty() {
        return findings;
    }
    let ks: HashSet<&String> = known_startup.iter().collect();
    for s in startup_now {
        if !ks.contains(s) {
            findings.push(format!("New app set to start with Windows: {s}"));
        }
    }
    if let Some(apps) = apps_now {
        let ka: HashSet<&String> = known_apps.iter().collect();
        for a in apps {
            if !ka.contains(a) {
                findings.push(format!("New Store app installed: {a}"));
            }
        }
    }
    findings
}

/// Watched removed apps that Windows or the Store put back, from AppX deployment events. None when the
/// pattern isn't a valid regex; an empty pattern watches nothing.
fn removed_app_findings(evts: &[Event], pattern: &str) -> Option<Vec<String>> {
    let re = package_regex(pattern).ok()?;
    let mut findings = vec![];
    let op_re = Regex::new(r"Deployment (\w+) operation").unwrap();
    let pkg_re = Regex::new(r"Package ([^ ]+)").unwrap();
    let mut seen = HashSet::new();
    for ev in evts {
        let (Some(op), Some(pkg)) = (op_re.captures(&ev.msg), pkg_re.captures(&ev.msg)) else { continue };
        let op = op[1].to_string();
        let pkg = pkg[1].trim_end_matches(['.', ':']).to_string();
        if op.starts_with("Remove") || op.starts_with("Deprovision") || pattern.is_empty() {
            continue;
        }
        let name = pkg.split('_').next().unwrap_or(&pkg).to_string();
        if !re.is_match(&name) {
            continue;
        }
        let what = if op.starts_with("Stage") {
            "downloaded"
        } else if op.starts_with("Provision") {
            "added to the default apps"
        } else if op.contains("Register") {
            "installed"
        } else {
            op.as_str()
        };
        if seen.insert(format!("{name}|{what}")) {
            let when = Time::parse(&ev.time).map(|t| t.format("%d %b %H:%M")).unwrap_or_default();
            findings.push(format!("Removed app {what} by Windows/Store: {name} ({when})"));
        }
    }
    Some(findings)
}

/// "Name: detail", except for a name that ends in a colon itself, like "Enough free space on C:", which would
/// read "C:: 30 GB free"; that one gets its detail in brackets.
fn labeled(name: &str, detail: &str) -> String {
    if name.ends_with(':') {
        format!("{name} ({detail})")
    } else {
        format!("{name}: {detail}")
    }
}

/// Log lines for checks whose status moved since the last run.
struct Transitions {
    changed: Vec<String>,
    cant: Vec<String>,
    resolved: Vec<String>,
}

/// Compares this run's results with the last ones: a check that newly changed or can't be checked is
/// notified unless muted, and every changed, unmuted check stays open.
fn transitions(results: &[CheckResult], st: &state::AppState, names: &dyn Fn(&str) -> String, o: &mut Outcome) -> Transitions {
    let mut t = Transitions { changed: vec![], cant: vec![], resolved: vec![] };
    for r in results {
        let was = st.result(&r.id).map(|p| p.status);
        let muted = st.is_muted(&r.id);
        let label = labeled(&names(&r.id), &r.detail);
        if was != Some(r.status) {
            match r.status {
                Status::Changed => {
                    t.changed.push(label.clone());
                    if !muted {
                        o.new_issues.push(label.clone())
                    }
                }
                Status::CantCheck => {
                    t.cant.push(label.clone());
                    if !muted {
                        o.new_cant.push(label.clone())
                    }
                }
                Status::Ok if was.is_some() => {
                    let n = names(&r.id);
                    t.resolved.push(format!("{n}{} back to normal ({})", if n.ends_with(':') { "" } else { ":" }, r.detail));
                }
                Status::Ok => {}
            }
        }
        if r.status == Status::Changed && !muted {
            o.open_issues.push(label);
        }
    }
    t
}

/// The monthly still-running notice: on the first run, then every 30 days.
fn heartbeat_due(last: Option<Time>, now: Time) -> bool {
    last.is_none_or(|h| (now - h).num_days() >= 30)
}

/// A daily reminder of issues still open, when this run found none new to notify about.
fn remind_due(o: &Outcome, last: Option<Time>, now: Time) -> bool {
    o.new_issues.is_empty() && !o.open_issues.is_empty() && last.is_none_or(|t| (now - t).num_hours() >= 24)
}

pub fn run(cfg: &Config) -> Result<Outcome, String> {
    let _run_lock = state::Lock::acquire("Local\\argus-run");
    let started = Time::now();
    let prev = state::load();
    let since = prev.last_event_check.unwrap_or(started);
    let snap = snapshot(since);
    let ctx = Ctx { snap: &snap, programs: installed_programs() };

    let mut results = vec![];
    for c in &cfg.checks {
        let e = evaluate(c, &ctx);
        let since = match prev.result(&c.id) {
            Some(p) if p.status == e.status => p.since,
            _ => started,
        };
        results.push(CheckResult { id: c.id.clone(), status: e.status, detail: e.detail, items: e.items, since });
    }

    let startup_now = enabled_startup();
    let apps_now: Option<Vec<String>> = snap.as_ref().ok().and_then(|s| s.appx.as_ref()).map(|a| {
        let mut v: Vec<String> = a.iter().filter(|p| !p.is_framework).map(|p| p.name.clone()).collect();
        v.sort();
        v.dedup();
        v
    });
    let first_time = prev.known_startup.is_empty() && prev.known_apps.is_empty();
    let mut findings = new_startup_and_apps(&prev.known_startup, &prev.known_apps, &startup_now, apps_now.as_deref());
    let mut drivers_now = std::collections::BTreeMap::new();
    for d in crate::maint::drivers() {
        drivers_now.insert(d.name, d.version);
    }
    if !prev.known_drivers.is_empty() && !drivers_now.is_empty() {
        findings.extend(driver_findings(&prev.known_drivers, &drivers_now));
    }
    let services_now = crate::autoruns::services();
    if !prev.known_services.is_empty() {
        findings.extend(crate::autoruns::new_items(&services_now, &prev.known_services));
    }
    let tasks_now = snap.as_ref().ok().and_then(|s| s.tasks.as_ref()).map(|t| crate::autoruns::tasks(t));
    if let (Some(t), false) = (&tasks_now, prev.known_tasks.is_empty()) {
        findings.extend(crate::autoruns::new_items(t, &prev.known_tasks));
    }
    let mut events_ok = false;
    if let Ok(s) = &snap {
        if let Some(f) = s.events.as_ref().and_then(|evts| removed_app_findings(evts, &cfg.watch.removed_store_apps)) {
            events_ok = true;
            findings.extend(f);
        }
    }

    // Health findings come after this; crashes and disk errors aren't settings an update changes.
    let watched = findings.clone();
    let disks_now = snap.as_ref().ok().and_then(|s| s.disks.clone());
    if let Some(disks) = &disks_now {
        findings.extend(disk_findings(&prev.disk_health, disks));
    }
    if let Some(wakes) = snap.as_ref().ok().and_then(|s| s.wakes.as_ref()) {
        findings.extend(wake_findings(wakes));
    }
    if let Some(crashes) = snap.as_ref().ok().and_then(|s| s.crashes.as_ref()) {
        findings.extend(crash_findings(crashes));
    }
    if let Some(whea) = snap.as_ref().ok().and_then(|s| s.whea.as_ref()) {
        let lines: Vec<(String, String)> = whea.iter().map(|e| (whea_line(&e.msg), Time::parse(&e.time).map(|t| t.format("%d %b %H:%M")).unwrap_or_default())).collect();
        findings.extend(whea_findings(&lines));
    }
    let updates_now: Vec<(Time, String)> = snap
        .as_ref()
        .ok()
        .and_then(|s| s.updates.as_ref())
        .map(|u| {
            let mut v: Vec<(Time, String)> = u.iter().filter(|e| worth_reporting(&e.msg)).filter_map(|e| Time::parse(&e.time).map(|t| (t, e.msg.trim().to_string()))).collect();
            v.sort();
            v
        })
        .unwrap_or_default();
    let (booted, pending) = (booted_at(started), restart_pending());
    let names = |id: &str| cfg.checks.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| id.to_string());
    let outcome = state::update(|st| {
        let mut o = Outcome::default();
        let Transitions { changed: log_changed, cant: log_cant, resolved: log_resolved } = transitions(&results, st, &names, &mut o);
        st.results = results.clone();
        for f in &findings {
            st.findings.insert(0, Finding { time: started, text: f.clone(), dismissed: false });
        }
        st.findings.truncate(300);
        o.new_findings = findings.clone();
        st.known_startup = startup_now.clone();
        if !drivers_now.is_empty() {
            st.known_drivers = drivers_now.clone();
        }
        if !services_now.is_empty() {
            st.known_services = services_now.iter().map(|i| i.key.clone()).collect();
        }
        if let Some(t) = &tasks_now {
            st.known_tasks = t.iter().map(|i| i.key.clone()).collect();
        }
        if let Some(a) = &apps_now {
            st.known_apps = a.clone();
        }
        if events_ok {
            st.last_event_check = Some(started);
        } else if st.last_event_check.is_none() {
            st.last_event_check = Some(since);
        }
        if let Some(disks) = &disks_now {
            st.disk_health = disks.iter().map(|d| (d.name.clone(), d.health.clone())).collect();
        }
        st.last_run = Some(started);
        st.runs_since_heartbeat += 1;
        let (ch, cc, _) = st.counts();
        st.runs.push(state::Run { time: started, problems: (ch + cc) as u32 });
        st.runs.retain(|r| (started - r.time).num_days() < 7);

        state::log_lines("CHANGED", &log_changed);
        state::log_lines("NEW", &findings);
        state::log_lines("CANTCHECK", &log_cant);
        state::log_lines("RESOLVED", &log_resolved);
        for (_, title) in &updates_now {
            state::log("UPDATES", format!("Installed: {title}"));
        }
        file_updates(&mut st.update_reports, &updates_now);
        let changes: Vec<String> = log_changed.iter().chain(watched.iter()).cloned().collect();
        for r in close_reports(&mut st.update_reports, &changes, booted, pending, started) {
            let title = report_title(&r);
            if r.found.is_empty() {
                state::log("UPDATES", format!("Update report: {title}: nothing argus watches changed"));
            } else {
                state::log("UPDATES", format!("Update report: {title}: {} change(s) found after it", r.found.len()));
                o.update_reports.push(format!("{}: {} change(s) found after it", title, r.found.len()));
            }
        }
        if first_time {
            state::log("INFO", "argus: list of startup apps and Store apps created (first run)");
        }

        let today = started.date();
        if st.last_daily_log != Some(today) {
            st.last_daily_log = Some(today);
            let (ch, cc, nf) = st.counts();
            let muted = st.results.iter().filter(|r| st.is_muted(&r.id)).count();
            let total = st.results.len();
            if ch + cc == 0 {
                state::log("OK", format!("daily summary: all {} checks fine ({muted} muted), {nf} findings not dismissed", total - muted));
            } else {
                state::log("DAILY", format!("{ch} changed, {cc} can't check, {muted} muted, {nf} findings not dismissed (of {total} checks)"));
            }
        }

        if heartbeat_due(st.last_heartbeat, started) {
            let found = st.findings.iter().filter(|f| (started - f.time).num_days() < 30).count();
            o.heartbeat = Some((st.runs_since_heartbeat, found));
            st.last_heartbeat = Some(started);
            st.runs_since_heartbeat = 0;
            state::log("HEARTBEAT", "monthly still-running notice sent");
        }

        if let Some(end) = crate::maint::pause().end {
            if let Some(text) = crate::maint::pause_notice(end, started, st.pause_warned) {
                st.pause_warned = Some(end);
                state::log("UPDATES", &text);
                o.pause_notice = Some(text);
            }
        }

        if remind_due(&o, st.last_reminder, started) {
            o.remind = true;
            st.last_reminder = Some(started);
        }
        if !o.new_issues.is_empty() {
            st.last_reminder = Some(started);
        }
        o
    })?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Check, Expected, Kind};
    use crate::state::{AppState, CheckResult, Status, UpdateReport};

    #[test]
    fn only_wakes_you_didnt_cause() {
        let w = |source: &str, owner: &str, context: &str| Wake { time: "2026-12-31T02:59:22+11:00".into(), source: source.into(), owner: owner.into(), context: context.into() };
        let found = wake_findings(&[
            w("Intel(R) USB 3.20 eXtensible Host Controller - 1.20 (Microsoft)", "", ""),
            w("Power Button", "", ""),
            w("", r"\Device\HarddiskVolume3\Windows\System32\svchost.exe (SystemEventsBroker)", r"Windows will execute 'NT TASK\Microsoft\Windows\UpdateOrchestrator\Reboot' scheduled task"),
            w("Intel(R) Wi-Fi 7 BE200 320MHz", "", ""),
            w("", "", ""),
        ]);
        assert_eq!(found.len(), 3);
        assert!(found[0].contains(r"wake timer set by Windows will execute 'NT TASK\Microsoft\Windows\UpdateOrchestrator\Reboot'"));
        assert!(found[1].ends_with("woken by Intel(R) Wi-Fi 7 BE200 320MHz"));
        assert!(found[2].ends_with("Windows didn't record why"));
    }

    #[test]
    fn update_reports() {
        assert!(!worth_reporting("Security Intelligence Update for Microsoft Defender Antivirus - KB2267602 (Version 1.469.49.0)"));
        assert!(!worth_reporting("9MV0B5HZVK9Z-Microsoft.GamingApp"));
        assert!(worth_reporting("2026-11 Security Update (KB5132061) (26200.9974)"));
        let t = Time::local(2026, 12, 2, 4, 0, 0);
        let mut reports = vec![];
        file_updates(&mut reports, &[(t, "A".into()), (t + Dur::minutes(30), "B".into()), (t + Dur::minutes(30), "B".into())]);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].titles, vec!["A", "B"]);
        // Restart still pending and not booted since: stays open and keeps collecting.
        let closed = close_reports(&mut reports, &["x".into()], t - Dur::hours(5), true, t + Dur::hours(2));
        assert!(closed.is_empty() && reports[0].found == vec!["x"]);
        // First run after the restart closes it with what it found.
        let closed = close_reports(&mut reports, &["x".into(), "y".into()], t + Dur::hours(3), false, t + Dur::hours(3));
        assert_eq!(closed[0].found, vec!["x", "y"]);
        assert!(reports[0].done);
        // A later update starts a new report.
        file_updates(&mut reports, &[(t + Dur::hours(4), "C".into())]);
        assert_eq!(reports.len(), 2);
    }

    #[test]
    fn driver_changes() {
        let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<std::collections::BTreeMap<_, _>>();
        let before = m(&[("GPU", "32.0.15.6094"), ("Audio", "6.0.9.1"), ("Pad", "1.2")]);
        let now = m(&[("GPU", "32.0.15.6109"), ("Audio", "6.0.8.9"), ("Wifi", "23.1")]);
        assert_eq!(
            driver_findings(&before, &now),
            vec![
                "Driver rolled back: Audio 6.0.9.1 → 6.0.8.9",
                "Driver updated: GPU 32.0.15.6094 → 32.0.15.6109",
                "New driver installed: Wifi 23.1",
                "Driver removed or replaced by a Microsoft one: Pad 1.2",
            ]
        );
    }

    #[test]
    fn disk_health_changes_are_reported() {
        let d = |n: &str, h: &str| crate::maint::Disk { name: n.into(), health: h.into() };
        let before = std::collections::BTreeMap::from([("A".to_string(), "Healthy".to_string()), ("B".to_string(), "Healthy".to_string())]);
        assert_eq!(disk_findings(&before, &[d("A", "Healthy"), d("B", "Warning"), d("New", "Healthy")]), ["Disk health changed: B is now Warning (was Healthy)"]);
    }

    #[test]
    fn crashes_read_plainly() {
        let ev = |source: &str, id: u32, data: &[&str], msg: &str| Crash {
            time: "2026-12-30T21:00:00+05:30".into(),
            source: source.into(),
            id,
            data: data.iter().map(|d| d.to_string()).collect(),
            msg: msg.into(),
        };
        let found = crash_findings(&[
            ev("Microsoft-Windows-WER-SystemErrorReporting", 1001, &[], "The computer has rebooted from a bugcheck.  The bugcheck was: 0x00000133 (0x0000000000000001, 0x0)."),
            ev("Microsoft-Windows-Kernel-Power", 41, &["307"], "The system has rebooted without cleanly shutting down first."),
            ev("Microsoft-Windows-Kernel-Power", 41, &["0"], "The system has rebooted without cleanly shutting down first."),
            ev("Display", 4101, &[], "Display driver nvlddmkm stopped responding and has successfully recovered."),
            ev("Application Error", 1000, &["game.exe", "1.0", "0", "d3d11.dll"], ""),
            ev("Application Error", 1000, &["game.exe", "1.0", "0", "d3d11.dll"], ""),
            ev("Application Error", 1000, &["Other.exe", "2", "0", "Other.exe"], ""),
        ]);
        let found: Vec<String> = found.iter().map(|f| f.split(" (").next().unwrap().to_string()).collect();
        assert_eq!(
            found,
            [
                "Blue screen: stop code 0x133 DPC_WATCHDOG_VIOLATION",
                "Unexpected shutdown: Windows restarted without shutting down cleanly",
                "Graphics driver stopped responding and recovered: nvlddmkm",
                "App crashed 2 times: game.exe in d3d11.dll",
                "App crashed: Other.exe",
            ]
        );
    }

    #[test]
    fn identical_hardware_errors_in_one_minute_are_one_finding() {
        let l = |line: &str, when: &str| (line.to_string(), when.to_string());
        let found = super::whea_findings(&[l("Hardware error on P-core 5", "01 Jan 14:27"), l("Hardware error on P-core 5", "01 Jan 14:27"), l("Hardware error on P-core 5", "01 Jan 14:37")]);
        assert_eq!(found, ["Hardware error on P-core 5 (01 Jan 14:27, 2 times)", "Hardware error on P-core 5 (01 Jan 14:37)"]);
    }

    #[test]
    fn uncorrected_is_not_read_as_corrected() {
        let line = whea_line_with("An uncorrected hardware error has occurred.\nReported by component: Memory", &[]);
        assert!(line.starts_with("Hardware error, uncorrected: Memory"), "{line}");
    }

    #[test]
    fn whea_message_to_one_line() {
        let msg = "A corrected hardware error has occurred.\nReported by component: Processor Core\nError Source: Corrected Machine Check\nError Type: Internal parity error\nProcessor APIC ID: 41\nThe details view of this entry contains further information.";
        assert_eq!(whea_line_with(msg, &[]), "Hardware error, corrected: Processor Core, internal parity error (APIC ID 41)");
        let p = |cpu, apic| crate::cpu::Logical { cpu, apic, core: apic >> 1, kind: crate::cpu::CoreType::Performance };
        let layout = [p(0, 0), p(1, 1), p(2, 40), p(3, 41)];
        assert_eq!(whea_line_with(msg, &layout), "Hardware error, corrected: Processor Core, internal parity error on P-core 1 (CPUs 2 and 3)");
    }

    /// Finding text without the trailing local time, which depends on the runner's time zone.
    fn undated(found: &[String]) -> Vec<String> {
        found.iter().map(|f| f.rsplit_once(" (").map_or(f.as_str(), |(a, _)| a).to_string()).collect()
    }

    fn check(kind: Kind) -> Check {
        Check { id: "c".into(), name: "C".into(), group: "G".into(), note: String::new(), fix: None, fix_admin: None, kind }
    }

    fn eval(kind: Kind, snap: Result<Snapshot, String>, programs: &[&str]) -> (Status, String, Vec<String>) {
        let ctx = Ctx { snap: &snap, programs: programs.iter().map(|p| p.to_string()).collect() };
        let e = evaluate(&check(kind), &ctx);
        (e.status, e.detail, e.items)
    }

    fn task(name: &str, state: &str) -> Task {
        Task { name: name.into(), state: state.into(), path: "\\".into(), run: String::new() }
    }

    fn apps(names: &[&str]) -> Vec<Appx> {
        names.iter().map(|n| Appx { name: n.to_string(), is_framework: false }).collect()
    }

    #[test]
    fn wake_owner_used_when_no_context_and_input_devices_skipped() {
        let w = |source: &str, owner: &str, context: &str| Wake { time: String::new(), source: source.into(), owner: owner.into(), context: context.into() };
        let found = wake_findings(&[w("HID Keyboard Device", "", ""), w("Lid", "", ""), w("  ", "", ""), w("", "app.exe", "  ")]);
        assert_eq!(found, ["PC woke from sleep (): Windows didn't record why", "PC woke itself from sleep (): wake timer set by app.exe"]);
        assert!(wake_findings(&[]).is_empty());
    }

    #[test]
    fn stop_codes_read_in_any_width_or_not_at_all() {
        let bsod = |msg: &str| Crash { source: "Microsoft-Windows-WER-SystemErrorReporting".into(), id: 1001, msg: msg.into(), ..Default::default() };
        let found = crash_findings(&[bsod("The bugcheck was: 0x0000000000000124 (0x0, 0x0)."), bsod("Der Fehler war: 0x000000fe (0x8)."), bsod("rebooted from a bugcheck.")]);
        assert_eq!(undated(&found), ["Blue screen: stop code 0x124 WHEA_UNCORRECTABLE_ERROR", "Blue screen: stop code 0xFE", "Blue screen: stop code not recorded"]);
    }

    #[test]
    fn crash_edge_cases() {
        let ev =
            |source: &str, id: u32, data: &[&str], msg: &str, time: &str| Crash { time: time.into(), source: source.into(), id, data: data.iter().map(|d| d.to_string()).collect(), msg: msg.into() };
        let found = crash_findings(&[
            // No bugcheck data at all is still an unclean shutdown.
            ev("Microsoft-Windows-Kernel-Power", 41, &[], "", ""),
            ev("Display", 4101, &[], "Der Anzeigetreiber nvlddmkm reagiert nicht mehr.", ""),
            ev("Application Error", 1000, &["Game.exe", "1", "0", "GAME.EXE"], "", "2026-12-30T10:00:00Z"),
            ev("Application Error", 1000, &["game.exe", "1", "0", "game.exe"], "", "2026-12-30T11:00:00Z"),
            ev("Microsoft-Windows-Kernel-Power", 42, &[], "", ""),
            ev("Application Error", 1001, &["x.exe"], "", ""),
        ]);
        assert_eq!(found.len(), 3);
        assert!(found[0].starts_with("Unexpected shutdown"));
        assert!(found[1].starts_with("Graphics driver stopped responding and recovered: unknown"));
        // Grouped case-insensitively under the first name seen, with the latest time.
        assert_eq!(found[2], format!("App crashed 2 times: Game.exe ({})", local_time("2026-12-30T11:00:00Z")));
        assert!(crash_findings(&[]).is_empty());
    }

    #[test]
    fn whea_kinds_and_missing_fields() {
        let fatal = "A fatal hardware error has occurred.\nReported by component: Memory\nError Type: Uncorrectable ECC\nProcessor APIC ID: n/a";
        assert_eq!(whea_line_with(fatal, &[]), "Hardware error, fatal: Memory, uncorrectable ecc (APIC ID n/a)");
        assert_eq!(whea_line_with("Something Odd happened.", &[]), "Hardware error, logged: something odd happened.");
        assert_eq!(whea_line_with("", &[]), "Hardware error, logged: ");
    }

    #[test]
    fn whea_counts_need_the_same_line_and_minute() {
        let l = |line: &str, when: &str| (line.to_string(), when.to_string());
        let found = whea_findings(&[l("A", "01 Jan 14:27"), l("B", "01 Jan 14:27"), l("A", "01 Jan 14:27"), l("A", "01 Jan 14:27")]);
        assert_eq!(found, ["A (01 Jan 14:27, 3 times)", "B (01 Jan 14:27)"]);
        assert!(whea_findings(&[]).is_empty());
    }

    #[test]
    fn driver_versions_compare_as_numbers() {
        let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<std::collections::BTreeMap<_, _>>();
        let before = m(&[("A", "1.9"), ("B", "10.0"), ("C", "5.1")]);
        let now = m(&[("A", "1.10"), ("B", "9.0"), ("C", "5.1")]);
        assert_eq!(driver_findings(&before, &now), ["Driver updated: A 1.9 → 1.10", "Driver rolled back: B 10.0 → 9.0"]);
        assert!(driver_findings(&now, &now).is_empty());
    }

    #[test]
    fn disks_gone_or_unknown_before_are_not_reported() {
        let before = std::collections::BTreeMap::from([("A".to_string(), "Healthy".to_string())]);
        assert!(disk_findings(&before, &[]).is_empty());
        assert!(disk_findings(&Default::default(), &[crate::maint::Disk { name: "A".into(), health: "Unhealthy".into() }]).is_empty());
    }

    #[test]
    fn update_titles_worth_reporting() {
        assert!(worth_reporting("ABC-1"));
        assert!(worth_reporting("9mv0b5hzvk9z-lowercase is not a Store id"));
        assert!(worth_reporting("Mise à jour cumulative 2026-11 pour Windows 11"));
        assert!(!worth_reporting("9NBLGGH4NNS1-Microsoft.DesktopAppInstaller"));
    }

    #[test]
    fn updates_join_a_report_within_three_hours() {
        let t = Time::local(2026, 12, 2, 4, 0, 0);
        let mut reports = vec![];
        file_updates(&mut reports, &[(t, "A".into()), (t + Dur::minutes(180), "B".into()), (t + Dur::minutes(361), "C".into())]);
        assert_eq!(reports.iter().map(|r| r.titles.clone()).collect::<Vec<_>>(), [vec!["A", "B"], vec!["C"]]);
        // A closed report takes nothing more, even within the window.
        reports[1].done = true;
        file_updates(&mut reports, &[(t + Dur::minutes(362), "D".into())]);
        assert_eq!(reports.len(), 3);
        file_updates(&mut reports, &[]);
        assert_eq!(reports.len(), 3);
    }

    #[test]
    fn only_the_newest_twenty_reports_are_kept() {
        let t = Time::local(2026, 12, 2, 4, 0, 0);
        let mut reports = vec![];
        let updates: Vec<(Time, String)> = (0..25).map(|i| (t + Dur::days(i), format!("U{i}"))).collect();
        file_updates(&mut reports, &updates);
        assert_eq!(reports.len(), 20);
        assert_eq!(reports[0].titles, ["U5"]);
        assert_eq!(reports[19].titles, ["U24"]);
    }

    #[test]
    fn report_closing_times() {
        let t = Time::local(2026, 12, 2, 4, 0, 0);
        let open = || vec![UpdateReport { installed: t, titles: vec!["A".into()], found: vec![], done: false, dismissed: false }];
        let booted = t - Dur::days(1);
        // No restart needed: an hour after the install.
        assert!(close_reports(&mut open(), &[], booted, false, t + Dur::minutes(59)).is_empty());
        assert_eq!(close_reports(&mut open(), &[], booted, false, t + Dur::minutes(60)).len(), 1);
        // Restart pending and none yet: given up after 3 days.
        assert!(close_reports(&mut open(), &[], booted, true, t + Dur::hours(71)).is_empty());
        assert_eq!(close_reports(&mut open(), &[], booted, true, t + Dur::days(3)).len(), 1);
        // A closed report collects nothing more and isn't closed twice.
        let mut r = open();
        r[0].done = true;
        assert!(close_reports(&mut r, &["x".into()], t + Dur::hours(1), false, t + Dur::hours(2)).is_empty());
        assert!(r[0].found.is_empty());
    }

    #[test]
    fn report_titles() {
        let r = |titles: &[&str]| UpdateReport { installed: Time::local(2026, 12, 2, 4, 0, 0), titles: titles.iter().map(|t| t.to_string()).collect(), found: vec![], done: false, dismissed: false };
        assert_eq!(report_title(&r(&[])), "Windows update");
        assert_eq!(report_title(&r(&["KB1"])), "KB1");
        assert_eq!(report_title(&r(&["KB1", "KB2", "KB3"])), "KB1 and 2 more");
    }

    #[test]
    fn expected_values_match_by_type() {
        assert!(matches_expected(&RegVal::Int(0), &Expected::Bool(false)));
        assert!(matches_expected(&RegVal::Int(2), &Expected::Bool(true)));
        assert!(!matches_expected(&RegVal::Int(1), &Expected::Int(2)));
        assert!(matches_expected(&RegVal::Text("Deny".into()), &Expected::Text("deny".into())));
        assert!(matches_expected(&RegVal::Text(" 1 ".into()), &Expected::Int(1)));
        assert!(!matches_expected(&RegVal::Bin(vec![1]), &Expected::Int(1)));
    }

    #[test]
    fn registry_bytes_convert() {
        assert!(matches!(convert(&[1, 0, 0, 0], REG_DWORD), RegVal::Int(1)));
        assert!(matches!(convert(&[0xff, 0xff, 0xff, 0xff], REG_DWORD), RegVal::Int(4294967295)));
        assert!(matches!(convert(&[1, 0], REG_DWORD), RegVal::Bin(_)));
        assert!(matches!(convert(&[0, 0, 0, 0, 0, 1, 0, 0], REG_QWORD), RegVal::Int(0x100_0000_0000)));
        assert!(matches!(convert(&[b'h', 0, b'i', 0, 0, 0], REG_SZ), RegVal::Text(t) if t == "hi"));
        assert_eq!(RegVal::Bin(vec![0x0a, 0xff]).to_string(), "0a ff");
    }

    #[test]
    fn task_globs_are_whole_name_and_case_insensitive() {
        let re = glob_to_regex("Microsoft*Update?");
        assert!(re.is_match("microsoft edge updateA"));
        assert!(!re.is_match("Microsoft Edge Update"));
        assert!(!re.is_match("xMicrosoft Edge UpdateA"));
        assert!(!glob_to_regex("a.b").is_match("axb"));
        assert!(glob_to_regex("(x)").is_match("(X)"));
    }

    #[test]
    fn base64_encoding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(encoded_command("a"), "YQA=");
    }

    #[test]
    fn snapshot_json_parses_with_parts_missing() {
        let json = r#"{"appx":[{"Name":"Microsoft.WindowsStore","IsFramework":false},{"Name":"Microsoft.VCLibs"}],"tasks":[{"Name":"T","State":"Ready"}],"do_mode":null,"do_error":"not supported","events":[],"crashes":[{"Time":"2026-12-30T21:00:00+05:30","Source":"Display","Id":4101,"Data":[],"Msg":"x"}],"disks":[{"Name":"NVMe"}],"wakes":[{"Time":"t","Source":"Power Button"}]}"#;
        let s: Snapshot = serde_json::from_str(json).unwrap();
        assert_eq!(s.appx.as_ref().unwrap().len(), 2);
        assert!(!s.appx.as_ref().unwrap()[1].is_framework);
        assert_eq!(s.tasks.as_ref().unwrap()[0].path, "");
        assert!(s.do_mode.is_none() && s.procs.is_none() && s.whea.is_none());
        assert!(s.events.as_ref().unwrap().is_empty());
        assert_eq!(s.crashes.as_ref().unwrap()[0].id, 4101);
        assert_eq!(s.disks.as_ref().unwrap()[0].health, "");
        assert_eq!(s.wakes.as_ref().unwrap()[0].owner, "");
        assert!(serde_json::from_str::<Snapshot>("{}").is_ok());
        let (status, detail, _) = eval(Kind::DeliveryOptimization { expected: "Simple".into() }, Ok(s), &[]);
        assert_eq!((status, detail.as_str()), (Status::CantCheck, "could not read mode: not supported"));
    }

    #[test]
    fn task_checks() {
        let snap = |tasks: Vec<Task>| Ok(Snapshot { tasks: Some(tasks), ..Default::default() });
        let disabled = || Kind::TaskDisabled { task: "Foo*".into(), path: None };
        assert_eq!(eval(disabled(), snap(vec![task("FooA", "Disabled"), task("FooB", "Ready")]), &[]).0, Status::Changed);
        assert_eq!(eval(disabled(), snap(vec![task("FooA", "Disabled"), task("Bar", "Ready")]), &[]).0, Status::Ok);
        assert_eq!(eval(disabled(), snap(vec![task("Bar", "Disabled")]), &[]).0, Status::CantCheck);
        let mut other = task("FooA", "Ready");
        other.path = r"\Other\".into();
        let mut mine = task("FooA", "Disabled");
        mine.path = r"\Acme\".into();
        let in_folder = || Kind::TaskDisabled { task: "FooA".into(), path: Some(r"\acme\".into()) };
        assert_eq!(eval(in_folder(), snap(vec![other.clone(), mine]), &[]).0, Status::Ok, "a task of the same name elsewhere doesn't count");
        assert_eq!(eval(in_folder(), snap(vec![other]), &[]).0, Status::CantCheck);
        let absent = || Kind::TasksAbsent { task: "Foo*".into() };
        assert_eq!(eval(absent(), snap(vec![task("Bar", "Ready")]), &[]).0, Status::Ok);
        assert_eq!(eval(absent(), snap(vec![task("FooA", "Disabled"), task("FooB", "Ready")]), &[]), (Status::Changed, "back: FooA, FooB".into(), vec!["FooA".into(), "FooB".into()]));
    }

    #[test]
    fn snapshot_failures_are_cant_check() {
        let kind = || Kind::TaskDisabled { task: "x".into(), path: None };
        assert_eq!(eval(kind(), Err("PowerShell snapshot unreadable".into()), &[]), (Status::CantCheck, "could not list tasks: PowerShell snapshot unreadable".into(), vec![]));
        let errored = Snapshot { tasks_error: Some("Access is denied".into()), ..Default::default() };
        assert_eq!(eval(kind(), Ok(errored), &[]).1, "could not list tasks: Access is denied");
        assert_eq!(eval(kind(), Ok(Snapshot::default()), &[]).1, "could not list tasks: not returned");
        assert_eq!(eval(Kind::ProcessAbsent { process: "x".into() }, Ok(Snapshot::default()), &[]).0, Status::CantCheck);
    }

    #[test]
    fn delivery_optimization_and_process_checks() {
        let snap = || Ok(Snapshot { do_mode: Some("simple".into()), procs: Some(vec!["OneDrive".into()]), ..Default::default() });
        assert_eq!(eval(Kind::DeliveryOptimization { expected: "Simple".into() }, snap(), &[]).0, Status::Ok);
        assert_eq!(eval(Kind::DeliveryOptimization { expected: "HttpOnly".into() }, snap(), &[]), (Status::Changed, "expected HttpOnly, now simple".into(), vec![]));
        assert_eq!(eval(Kind::ProcessAbsent { process: "onedrive".into() }, snap(), &[]).0, Status::Changed);
        assert_eq!(eval(Kind::ProcessAbsent { process: "OneDrive.exe".into() }, snap(), &[]).0, Status::Ok);
    }

    #[test]
    fn store_app_and_program_checks() {
        let mut list = apps(&["A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "Microsoft.Copilot", "Microsoft.Copilot"]);
        let snap = |a: Vec<Appx>| Ok(Snapshot { appx: Some(a), ..Default::default() });
        let kind = |p: &str| Kind::StoreAppsAbsent { pattern: p.into() };
        assert_eq!(eval(kind(r"Microsoft\.Copilot"), snap(list.clone()), &[]), (Status::Changed, "back: Microsoft.Copilot".into(), vec!["Microsoft.Copilot".into()]));
        assert_eq!(eval(kind("Teams"), snap(list.clone()), &[]).0, Status::Ok);
        assert_eq!(eval(kind(r"^microsoft\.copilot$"), snap(list.clone()), &[]).0, Status::Changed, "package names match whatever the case");
        // A short list means Get-AppxPackage failed quietly; "none installed" would be a guess.
        list.truncate(9);
        assert_eq!(eval(kind("Teams"), snap(list), &[]), (Status::CantCheck, "only 9 Store apps listed".into(), vec![]));
        assert!(eval(kind("("), Err("x".into()), &[]).1.starts_with("bad pattern"));

        let programs = ["P1", "P2", "P3", "P4", "P5", "P6", "P7", "P8", "P9", "McAfee LiveSafe"];
        let kind = |p: &str| Kind::ProgramsAbsent { pattern: p.into() };
        assert_eq!(eval(kind("McAfee"), Ok(Snapshot::default()), &programs).2, ["McAfee LiveSafe"]);
        assert_eq!(eval(kind("Norton"), Ok(Snapshot::default()), &programs).0, Status::Ok);
        assert_eq!(eval(kind("Norton"), Ok(Snapshot::default()), &programs[..9]).0, Status::CantCheck);
        assert!(eval(kind("["), Ok(Snapshot::default()), &programs).1.starts_with("bad pattern"));
    }

    #[test]
    fn json_flag_checks() {
        let dir = std::env::temp_dir().join(format!("argus-test-checks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, "\u{feff}{\"a\":{\"on\":true,\"n\":3,\"s\":\"x\"}}").unwrap();
        std::fs::write(dir.join("bad.json"), "{nope").unwrap();
        let path = file.to_string_lossy().to_string();
        let kind = |pointer: &str, expected: Expected| Kind::JsonFlag { file: path.clone(), pointer: pointer.into(), expected };
        let results = [
            eval(kind("/a/on", Expected::Bool(true)), Ok(Snapshot::default()), &[]),
            eval(kind("/a/n", Expected::Int(3)), Ok(Snapshot::default()), &[]),
            eval(kind("/a/s", Expected::Text("x".into())), Ok(Snapshot::default()), &[]),
            eval(kind("/a/on", Expected::Bool(false)), Ok(Snapshot::default()), &[]),
            eval(kind("/a/n", Expected::Bool(true)), Ok(Snapshot::default()), &[]),
            eval(kind("/a/gone", Expected::Bool(true)), Ok(Snapshot::default()), &[]),
            eval(Kind::JsonFlag { file: dir.join("missing.json").to_string_lossy().into(), pointer: "/a".into(), expected: Expected::Bool(true) }, Ok(Snapshot::default()), &[]),
            eval(Kind::JsonFlag { file: dir.join("bad.json").to_string_lossy().into(), pointer: "/a".into(), expected: Expected::Bool(true) }, Ok(Snapshot::default()), &[]),
        ];
        std::fs::remove_dir_all(&dir).unwrap();
        let statuses: Vec<Status> = results.iter().map(|r| r.0).collect();
        let (ok, ch, cant) = (Status::Ok, Status::Changed, Status::CantCheck);
        assert_eq!(statuses, [ok, ok, ok, ch, ch, cant, cant, cant]);
        assert_eq!(results[3].1, "expected false, now true");
        assert_eq!(results[7].1, "settings file unreadable");
    }

    /// A throwaway HKCU key, deleted when dropped even if the test fails.
    struct TestKey(String, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn registry_checks_read_real_values() {
        let key = TestKey(format!(r"Software\argus-test-{}-checks", std::process::id()), crate::fix::registry_test_lock());
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&key.0).unwrap();
        k.set_value("Dword", &1u32).unwrap();
        k.set_value("Qword", &(1u64 << 40)).unwrap();
        k.set_value("Text", &"Hello").unwrap();
        k.set_raw_value("Off", &winreg::RegValue { bytes: vec![3u8, 0, 0].into(), vtype: REG_BINARY }).unwrap();
        k.set_raw_value("On", &winreg::RegValue { bytes: vec![2u8, 0, 0].into(), vtype: REG_BINARY }).unwrap();
        let path = format!(r"HKCU\{}", key.0);

        assert!(matches!(reg_read(&path, "Dword"), Some(RegVal::Int(1))));
        assert!(matches!(reg_read(&format!(r"HKEY_CURRENT_USER\{}", key.0), "Qword"), Some(RegVal::Int(0x100_0000_0000))));
        assert!(matches!(reg_read(&format!(r"HKCU:\{}", key.0), "Text"), Some(RegVal::Text(t)) if t == "Hello"));
        let kind = |value: &str| Kind::Registry { path: path.clone(), value: value.into(), expected: Expected::Int(0) };
        assert_eq!(current_expected(&kind("Dword")), Some(("expected", toml::Value::Integer(1))));
        assert_eq!(current_expected(&kind("Text")), Some(("expected", toml::Value::String("Hello".into()))));
        assert_eq!(current_expected(&kind("Off")), None, "binary values can't be expected");
        assert_eq!(current_expected(&kind("Missing")), None);
        assert!(reg_read(&path, "Missing").is_none());
        assert!(reg_read(&format!(r"HKXX\{}", key.0), "Dword").is_none());
        // StartupApproved: an odd first byte means turned off; no entry means on.
        assert!(!approved_enabled(&path, "Off"));
        assert!(approved_enabled(&path, "On"));
        assert!(approved_enabled(&path, "Missing"));

        let reg = |value: &str, expected: Expected| eval(Kind::Registry { path: path.clone(), value: value.into(), expected }, Ok(Snapshot::default()), &[]);
        assert_eq!(reg("Dword", Expected::Bool(true)).0, Status::Ok);
        assert_eq!(reg("Text", Expected::Text("hello".into())).0, Status::Ok);
        assert_eq!(reg("Dword", Expected::Int(0)), (Status::Changed, "expected 0, now 1".into(), vec![]));
        assert_eq!(reg("Missing", Expected::Int(0)), (Status::Changed, "expected 0, now not set".into(), vec![]));
        let absent = |value: &str| eval(Kind::RegistryAbsent { path: path.clone(), value: value.into() }, Ok(Snapshot::default()), &[]);
        assert_eq!(absent("Missing").0, Status::Ok);
        assert_eq!(absent("Text"), (Status::Changed, "present again: Hello".into(), vec![]));

        // Accessibility Flags are text; 510 has the shortcut bit (4) on, 506 has it off.
        k.set_value("FlagsOn", &"510").unwrap();
        k.set_value("FlagsOff", &"506").unwrap();
        let bits = |value: &str| eval(Kind::RegistryBitsOff { path: path.clone(), value: value.into(), mask: 4 }, Ok(Snapshot::default()), &[]);
        assert_eq!(bits("FlagsOff"), (Status::Ok, "off (506)".into(), vec![]));
        assert_eq!(bits("FlagsOn"), (Status::Changed, "on again (510)".into(), vec![]));
        assert_eq!(bits("Dword").0, Status::Ok, "a DWORD 1 has bit 4 off");
        assert_eq!(bits("Missing").0, Status::Changed);
        assert_eq!(bits("Text").0, Status::CantCheck);

        // Its Fix clears only that bit and keeps the value text.
        let c = Check {
            id: "b".into(),
            name: "B".into(),
            group: String::new(),
            note: String::new(),
            fix: None,
            fix_admin: None,
            kind: Kind::RegistryBitsOff { path: path.clone(), value: "FlagsOn".into(), mask: 4 },
        };
        let r = CheckResult { id: "b".into(), status: Status::Changed, detail: "on again (510)".into(), items: vec![], since: crate::time::Time::now() };
        let Some(crate::fix::Plan { action: crate::fix::Action::Script { script, admin: false }, .. }) = crate::fix::plan(&c, &r) else { panic!("a script without admin") };
        assert!(crate::fix::run_wrapped(&script).starts_with("OK"), "{script}");
        assert!(matches!(reg_read(&path, "FlagsOn"), Some(RegVal::Text(t)) if t == "506"));
    }

    #[test]
    fn missing_things_are_cant_check() {
        let none = || Ok(Snapshot::default());
        assert_eq!(eval(Kind::Service { service: "argus-no-such-service".into(), start: "Disabled".into() }, none(), &[]).0, Status::CantCheck);
        assert_eq!(eval(Kind::DiskFree { drive: "argus-no-drive:".into(), min_gb: 1 }, none(), &[]).0, Status::CantCheck);
        assert_eq!(eval(Kind::KnownFolder { value: "argus-no-such-folder".into(), expected: "x".into() }, none(), &[]).0, Status::CantCheck);
    }

    #[test]
    fn a_name_ending_in_a_colon_gets_no_second_one() {
        assert_eq!(labeled("Enough free space on C:", "30 GB free, below 50 GB"), "Enough free space on C: (30 GB free, below 50 GB)");
        assert_eq!(labeled("OneDrive not running", "running"), "OneDrive not running: running");
    }

    #[test]
    fn disk_free_against_the_minimum() {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let free = |min_gb| eval(Kind::DiskFree { drive: drive.clone(), min_gb }, Ok(Snapshot::default()), &[]).0;
        assert_eq!(free(0), Status::Ok);
        assert_eq!(free(1 << 40), Status::Changed);
    }

    #[test]
    fn removed_apps_coming_back() {
        let ev = |msg: &str| Event { time: "2026-12-30T21:00:00+05:30".into(), msg: msg.into() };
        let evts = [
            ev("Deployment Register operation with target volume C: on Package Microsoft.Copilot_1.0.0.0_x64__8wekyb3d8bbwe from:  (AppxManifest.xml)  finished successfully."),
            ev("Deployment Register operation with target volume C: on Package Microsoft.Copilot_1.0.0.0_x64__8wekyb3d8bbwe from:  (AppxManifest.xml)  finished successfully."),
            ev("Deployment Stage operation with target volume C: on Package Microsoft.Copilot_1.0.0.0_x64__8wekyb3d8bbwe."),
            ev("Deployment Provision operation on Package MSTeams_1.0_x64__8wekyb3d8bbwe:"),
            ev("Deployment Remove operation on Package MSTeams_1.0_x64__8wekyb3d8bbwe."),
            ev("Deployment Deprovision operation on Package MSTeams_1.0_x64__8wekyb3d8bbwe."),
            ev("Deployment Register operation with target volume C: on Package Microsoft.Photos_1.0_x64__8wekyb3d8bbwe."),
            ev("Bereitstellungsvorgang Register für Paket Microsoft.Copilot_1.0 abgeschlossen."),
        ];
        let found = removed_app_findings(&evts, r"Microsoft\.Copilot|MSTeams").unwrap();
        assert_eq!(
            undated(&found),
            [
                "Removed app installed by Windows/Store: Microsoft.Copilot",
                "Removed app downloaded by Windows/Store: Microsoft.Copilot",
                "Removed app added to the default apps by Windows/Store: MSTeams",
            ]
        );
        // An empty pattern would match everything; it means nothing is watched.
        assert_eq!(removed_app_findings(&evts, ""), Some(vec![]));
        assert_eq!(removed_app_findings(&evts, "("), None);
    }

    #[test]
    fn new_startup_entries_and_apps() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        // First run: everything is new, so nothing is reported.
        assert!(new_startup_and_apps(&[], &[], &s(&["A"]), Some(&s(&["X"]))).is_empty());
        assert_eq!(new_startup_and_apps(&s(&["A"]), &s(&["X"]), &s(&["A", "B"]), Some(&s(&["X", "Y"]))), ["New app set to start with Windows: B", "New Store app installed: Y"]);
        // Store apps that couldn't be listed this run aren't compared.
        assert_eq!(new_startup_and_apps(&s(&["A"]), &s(&["X"]), &s(&["A"]), None), Vec::<String>::new());
    }

    #[test]
    fn status_changes_notify_unless_muted() {
        let r = |id: &str, status: Status| CheckResult { id: id.into(), status, detail: "d".into(), items: vec![], since: Time::local(2026, 12, 1, 0, 0, 0) };
        let st = AppState {
            results: vec![r("a", Status::Ok), r("b", Status::Changed), r("c", Status::CantCheck), r("d", Status::Ok), r("e", Status::Changed)],
            muted: vec!["d".into(), "g".into()],
            ..Default::default()
        };
        let now = [r("a", Status::Changed), r("b", Status::Changed), r("c", Status::Ok), r("d", Status::Changed), r("e", Status::CantCheck), r("f", Status::Ok), r("g", Status::CantCheck)];
        let mut o = Outcome::default();
        let t = transitions(&now, &st, &|id: &str| id.to_uppercase(), &mut o);
        assert_eq!(o.new_issues, ["A: d"]);
        assert_eq!(o.open_issues, ["A: d", "B: d"]);
        assert_eq!(o.new_cant, ["E: d"]);
        // Muted checks are still logged.
        assert_eq!(t.changed, ["A: d", "D: d"]);
        assert_eq!(t.cant, ["E: d", "G: d"]);
        // A check seen for the first time as fine isn't "back to normal".
        assert_eq!(t.resolved, ["C: back to normal (d)"]);
    }

    #[test]
    fn daily_reminder_timing() {
        let now = Time::local(2026, 12, 2, 12, 0, 0);
        let open = Outcome { open_issues: vec!["x".into()], ..Default::default() };
        assert!(remind_due(&open, None, now));
        assert!(!remind_due(&open, Some(now - Dur::hours(23)), now));
        assert!(remind_due(&open, Some(now - Dur::hours(24)), now));
        // Nothing open, or new issues already being notified: no reminder.
        assert!(!remind_due(&Outcome::default(), None, now));
        let fresh = Outcome { new_issues: vec!["x".into()], open_issues: vec!["x".into()], ..Default::default() };
        assert!(!remind_due(&fresh, None, now));
    }

    #[test]
    fn heartbeat_every_thirty_days() {
        let now = Time::local(2026, 12, 2, 12, 0, 0);
        assert!(heartbeat_due(None, now));
        assert!(!heartbeat_due(Some(now - Dur::days(29)), now));
        assert!(heartbeat_due(Some(now - Dur::days(30)), now));
    }

    #[test]
    fn this_pc_has_a_fixed_c_drive_and_tasks() {
        assert!(fixed_drives().contains(&"C:".to_string()), "{:?}", fixed_drives());
        let tasks = task_list().unwrap();
        assert!(tasks.iter().any(|t| t.path.starts_with("\\Microsoft\\")), "{}", tasks.len());
    }
}
