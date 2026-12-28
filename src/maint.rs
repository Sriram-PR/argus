use crate::checks::{encoded_command, reg_read, RegVal, CREATE_NO_WINDOW};
use chrono::{DateTime, Local};
use serde::Deserialize;
use std::os::windows::process::CommandExt;

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Defender {
    pub rtp: bool,
    pub sig_version: String,
    pub sig_updated: Option<DateTime<Local>>,
    pub quick: Option<DateTime<Local>>,
    pub full: Option<DateTime<Local>>,
    pub detections: usize,
}

#[derive(Deserialize, Debug, Clone)]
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
    pub drivers: Option<Vec<Driver>>,
    pub drivers_error: Option<String>,
}

const INFO_PS: &str = r#"
$ErrorActionPreference = 'Stop'
function d($t) { if ($t) { ([datetime]$t).ToString('o') } else { $null } }
$r = @{}
try {
  $s = Get-MpComputerStatus
  $r.defender = @{ rtp = [bool]$s.RealTimeProtectionEnabled; sig_version = "$($s.AntivirusSignatureVersion)"; sig_updated = (d $s.AntivirusSignatureLastUpdated); quick = (d $s.QuickScanEndTime); full = (d $s.FullScanEndTime); detections = @(Get-MpThreatDetection).Count }
} catch { $r.defender_error = $_.Exception.Message }
try {
  $r.drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object {
      $_.DeviceName -and $_.DriverProviderName -and $_.DriverProviderName -notmatch '^Microsoft' -and
      ($_.DeviceClass -in 'DISPLAY','NET','BLUETOOTH','MEDIA','SCSIADAPTER','HDC' -or ($_.DeviceClass -eq 'SYSTEM' -and $_.DriverDate -and $_.DriverDate.Year -gt 2000))
    } | Sort-Object DeviceClass, DeviceName -Unique | ForEach-Object {
      @{ class = "$($_.DeviceClass)"; name = "$($_.DeviceName)"; provider = "$($_.DriverProviderName)"; version = "$($_.DriverVersion)"; date = $(if ($_.DriverDate) { $_.DriverDate.ToString('yyyy-MM-dd') } else { $null }) }
    })
} catch { $r.drivers_error = $_.Exception.Message }
$r | ConvertTo-Json -Depth 4 -Compress
"#;

fn powershell_json<T: serde::de::DeserializeOwned>(script: &str, limit: std::time::Duration) -> Result<T, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded_command(script)])
        .creation_flags(CREATE_NO_WINDOW)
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

/// How Windows Update installs, from the group policy values the Settings app doesn't show.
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
