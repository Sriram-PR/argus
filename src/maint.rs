use crate::checks::{encoded_command, reg_read, RegVal};
use chrono::{DateTime, Local};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Defender {
    pub rtp: bool,
    pub sig_version: String,
    pub sig_updated: Option<DateTime<Local>>,
    pub quick: Option<DateTime<Local>>,
    pub full: Option<DateTime<Local>>,
    pub detections: usize,
}

#[derive(Debug, Clone)]
pub struct Driver {
    pub class: String,
    pub name: String,
    pub provider: String,
    pub version: String,
    pub date: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Info {
    pub defender: Option<Defender>,
    pub defender_error: Option<String>,
}

const INFO_PS: &str = r#"
$ErrorActionPreference = 'Stop'
function d($t) { if ($t) { ([datetime]$t).ToString('o') } else { $null } }
$r = @{}
try {
  $s = Get-MpComputerStatus
  $r.defender = @{ rtp = [bool]$s.RealTimeProtectionEnabled; sig_version = "$($s.AntivirusSignatureVersion)"; sig_updated = (d $s.AntivirusSignatureLastUpdated); quick = (d $s.QuickScanEndTime); full = (d $s.FullScanEndTime); detections = @(Get-MpThreatDetection).Count }
} catch { $r.defender_error = $_.Exception.Message }
$r | ConvertTo-Json -Depth 4 -Compress
"#;

pub fn powershell_json<T: serde::de::DeserializeOwned>(script: &str, limit: std::time::Duration) -> Result<T, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = crate::checks::powershell()
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded_command(script)])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;
    // Read on other threads so a full pipe can't block the child while we wait for it.
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    let end = std::time::Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(200)),
            _ => {
                let _ = child.kill();
                return Err(format!("no answer after {} minutes, gave up", limit.as_secs() / 60));
            }
        }
    }
    let text = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    serde_json::from_str(text.trim().trim_start_matches('\u{feff}'))
        .map_err(|e| format!("unreadable result ({e}); {}", err.lines().find(|l| !l.trim().is_empty()).unwrap_or("")))
}

pub fn info() -> Result<Info, String> { powershell_json(INFO_PS, std::time::Duration::from_secs(120)) }

pub fn hardware_errors() -> Result<usize, String> {
    powershell_json(
        "ConvertTo-Json @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WHEA-Logger'; StartTime = (Get-Date).AddDays(-30) } -ErrorAction SilentlyContinue).Count",
        std::time::Duration::from_secs(60),
    )
}

/// A physical disk and the health Windows reports for it, readable without admin.
#[derive(serde::Deserialize, Clone, Debug)]
pub struct Disk {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Health", default)]
    pub health: String,
}

/// From the device class keys: no admin needed, and far quicker than WMI. Unplugged devices keep their entry.
pub fn drivers() -> Vec<Driver> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(classes) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\Class", KEY_READ) else { return vec![] };
    let mut out: Vec<Driver> = vec![];
    for guid in classes.enum_keys().flatten() {
        let Ok(ck) = classes.open_subkey_with_flags(&guid, KEY_READ) else { continue };
        let class: String = ck.get_value("Class").unwrap_or_default();
        for sub in ck.enum_keys().flatten().filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit())) {
            let Ok(k) = ck.open_subkey_with_flags(&sub, KEY_READ) else { continue };
            let (Ok(version), Ok(provider)) = (k.get_value::<String, _>("DriverVersion"), k.get_value::<String, _>("ProviderName")) else { continue };
            if provider.to_ascii_lowercase().starts_with("microsoft") {
                continue;
            }
            let name: String = k.get_value("DriverDesc").unwrap_or_default();
            // Stored as M-D-YYYY.
            let date = k.get_value::<String, _>("DriverDate").ok().and_then(|d| {
                let p: Vec<&str> = d.split('-').collect();
                (p.len() == 3).then(|| format!("{}-{:0>2}-{:0>2}", p[2], p[0], p[1]))
            });
            out.push(Driver { class: class.clone(), name, provider, version, date });
        }
    }
    out.sort_by(|a, b| (a.class.to_lowercase(), &a.name, &a.version).cmp(&(b.class.to_lowercase(), &b.name, &b.version)));
    out.dedup_by(|a, b| a.class == b.class && a.name == b.name && a.version == b.version);
    out
}

pub struct GamingSetting {
    pub name: &'static str,
    pub on: Option<bool>,
    pub page: &'static str,
}

fn dword(path: &str, name: &str) -> Option<i64> {
    match reg_read(path, name)? {
        RegVal::Int(i) => Some(i),
        _ => None,
    }
}

pub fn gaming() -> Vec<GamingSetting> {
    let dvr = dword(r"HKCU\System\GameConfigStore", "GameDVR_Enabled");
    let capture = dword(r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled");
    vec![
        // Windows treats a missing value as on.
        GamingSetting { name: "Game Mode", on: Some(dword(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled") != Some(0)), page: "ms-settings:gaming-gamemode" },
        GamingSetting {
            name: "Game Bar recording",
            on: (dvr.is_some() || capture.is_some()).then(|| dvr == Some(1) || capture == Some(1)),
            page: "ms-settings:gaming-gamedvr",
        },
        GamingSetting {
            name: "Hardware-accelerated GPU scheduling",
            on: dword(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode").map(|v| v == 2),
            page: "ms-settings:display-advancedgraphics",
        },
    ]
}

#[derive(Debug, Clone, Default)]
pub struct Pause {
    pub start: Option<DateTime<Local>>,
    pub end: Option<DateTime<Local>>,
}

impl Pause {
    pub fn active(&self) -> bool { self.end.is_some_and(|e| e > Local::now()) }
}

fn reg_time(name: &str) -> Option<DateTime<Local>> {
    match reg_read(r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", name)? {
        RegVal::Text(t) => DateTime::parse_from_rfc3339(&t).ok().map(|d| d.with_timezone(&Local)),
        _ => None,
    }
}

pub fn pause() -> Pause { Pause { start: reg_time("PauseUpdatesStartTime"), end: reg_time("PauseUpdatesExpiryTime") } }

pub fn install_mode() -> String {
    let au = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
    if matches!(reg_read(au, "NoAutoUpdate"), Some(RegVal::Int(1))) {
        return "automatic updates turned off by policy".into();
    }
    match reg_read(au, "AUOptions") {
        Some(RegVal::Int(2)) => "notify before downloading (policy)".into(),
        Some(RegVal::Int(3)) => "download automatically, notify before installing (policy)".into(),
        Some(RegVal::Int(4)) => "download and install automatically (policy)".into(),
        Some(RegVal::Int(n)) => format!("policy option {n}"),
        _ => "Windows default (download and install automatically)".into(),
    }
}

pub fn quick_scan_script() -> String { "Start-MpScan -ScanType QuickScan\n'quick scan finished'".into() }
pub fn full_scan_script() -> String { "Start-MpScan -ScanType FullScan\n'full scan finished'".into() }
pub fn definitions_script() -> String { "Update-MpSignature\n\"definitions now $((Get-MpComputerStatus).AntivirusSignatureVersion)\"".into() }


/// Warns once per pause: from 3 days before it ends, or within a week after if that was missed.
pub fn pause_notice(end: DateTime<Local>, now: DateTime<Local>, warned_for: Option<DateTime<Local>>) -> Option<String> {
    let left = end - now;
    if warned_for == Some(end) || left > chrono::Duration::days(3) || left < chrono::Duration::days(-7) {
        return None;
    }
    let when = end.format("%a %d %b %H:%M");
    Some(if left > chrono::Duration::zero() { format!("Windows Update pause ends {when}") } else { format!("Windows Update pause ended {when}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn at(d: u32, h: u32) -> DateTime<Local> { Local.with_ymd_and_hms(2027, 1, d, h, 0, 0).unwrap() }

    #[test]
    fn quiet_until_three_days_before() {
        assert_eq!(pause_notice(at(20, 12), at(17, 11), None), None);
        assert!(pause_notice(at(20, 12), at(17, 12), None).is_some_and(|t| t.contains("ends")));
    }

    #[test]
    fn once_per_pause() {
        let end = at(20, 12);
        assert_eq!(pause_notice(end, at(19, 0), Some(end)), None);
        assert!(pause_notice(end, at(19, 0), Some(end - Duration::days(35))).is_some());
    }

    #[test]
    fn ended_pause_is_reported_for_a_week() {
        assert!(pause_notice(at(10, 12), at(12, 0), None).is_some_and(|t| t.contains("ended")));
        assert_eq!(pause_notice(at(1, 12), at(9, 0), None), None);
    }
}