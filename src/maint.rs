use crate::checks::{encoded_command, reg_read, RegVal};
use crate::time::{Dur, Time};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Defender {
    pub rtp: bool,
    pub sig_version: String,
    /// When Microsoft published this definitions version (Defender's "last updated").
    pub sig_updated: Option<Time>,
    /// When this PC installed the current version, from Defender's own log.
    #[serde(default)]
    pub sig_installed: Option<Time>,
    pub quick: Option<Time>,
    pub full: Option<Time>,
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
  # Event 2000 is "security intelligence updated"; the newest one is when the current version arrived.
  $installed = $null
  try { $installed = (Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-Windows Defender/Operational'; Id = 2000 } -MaxEvents 1 -ErrorAction Stop).TimeCreated } catch {}
  $r.defender = @{ rtp = [bool]$s.RealTimeProtectionEnabled; sig_version = "$($s.AntivirusSignatureVersion)"; sig_updated = (d $s.AntivirusSignatureLastUpdated); sig_installed = (d $installed); quick = (d $s.QuickScanEndTime); full = (d $s.FullScanEndTime); detections = @(Get-MpThreatDetection).Count }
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
    serde_json::from_str(text.trim().trim_start_matches('\u{feff}')).map_err(|e| format!("unreadable result ({e}); {}", err.lines().find(|l| !l.trim().is_empty()).unwrap_or("")))
}

pub fn info() -> Result<Info, String> {
    powershell_json(INFO_PS, std::time::Duration::from_secs(120))
}

/// When each hardware error Windows logged in the last 30 days happened.
pub fn hardware_errors() -> Result<Vec<Time>, String> {
    let times: Vec<String> = powershell_json(
        "ConvertTo-Json -InputObject @(Get-WinEvent -FilterHashtable @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-WHEA-Logger'; StartTime = (Get-Date).AddDays(-30) } -ErrorAction SilentlyContinue | ForEach-Object { $_.TimeCreated.ToUniversalTime().ToString('o') })",
        std::time::Duration::from_secs(60),
    )?;
    Ok(times.iter().filter_map(|t| Time::parse(t)).collect())
}

/// How many hardware errors there were, and how many came after `last_check` (not in Findings yet).
/// `short` leaves out where the new ones will appear, for narrow places.
pub fn hardware_summary(times: &[Time], last_check: Option<Time>, short: bool) -> String {
    let n = times.len();
    if n == 0 {
        return "No hardware errors in 30 days".into();
    }
    let total = format!("{n} corrected error{} in 30 days", if n == 1 { "" } else { "s" });
    match last_check.map(|c| times.iter().filter(|t| **t > c).count()) {
        Some(new) if new > 0 && short => format!("{total}, {new} since the last check"),
        Some(new) if new > 0 => format!("{total}  ·  {new} since the last check, in Findings after the next one"),
        _ => total,
    }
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
    vec![
        // Windows treats a missing value as on.
        GamingSetting { name: "Game Mode", on: Some(dword(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled") != Some(0)), page: "ms-settings:gaming-gamemode" },
        // Windows 11 has no single Game Bar switch; this is the controller button that opens it. Recording is a tweak.
        GamingSetting { name: "Xbox Game Bar controller button", on: dword(r"HKCU\Software\Microsoft\GameBar", "UseNexusForGameBarEnabled").map(|v| v != 0), page: "ms-settings:gaming-gamebar" },
        GamingSetting {
            name: "Hardware-accelerated GPU scheduling",
            on: dword(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode").map(|v| v == 2),
            page: "ms-settings:display-advancedgraphics",
        },
    ]
}

#[derive(Debug, Clone, Default)]
pub struct Pause {
    pub start: Option<Time>,
    pub end: Option<Time>,
}

impl Pause {
    pub fn active(&self) -> bool {
        self.end.is_some_and(|e| e > Time::now())
    }
}

fn reg_time(name: &str) -> Option<Time> {
    match reg_read(r"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", name)? {
        RegVal::Text(t) => Time::parse(&t),
        _ => None,
    }
}

pub fn pause() -> Pause {
    Pause { start: reg_time("PauseUpdatesStartTime"), end: reg_time("PauseUpdatesExpiryTime") }
}

/// How long `pause_script` pauses for: the longest Windows Settings offers.
pub const PAUSE_DAYS: i64 = 35;

/// Pauses Windows Update from now until `PAUSE_DAYS` from now, by writing the same six values Windows
/// Settings writes when you pause (all updates, feature updates and quality updates). Needs admin.
pub fn pause_script() -> String {
    format!(
        "$k = 'HKLM:\\SOFTWARE\\Microsoft\\WindowsUpdate\\UX\\Settings'\n$now = (Get-Date).ToUniversalTime()\n$start = $now.ToString('yyyy-MM-ddTHH:mm:ssZ')\n$end = $now.AddDays({PAUSE_DAYS}).ToString('yyyy-MM-ddTHH:mm:ssZ')\nforeach ($n in 'PauseUpdatesStartTime', 'PauseFeatureUpdatesStartTime', 'PauseQualityUpdatesStartTime') {{ Set-ItemProperty -LiteralPath $k -Name $n -Value $start -Type String }}\nforeach ($n in 'PauseUpdatesExpiryTime', 'PauseFeatureUpdatesEndTime', 'PauseQualityUpdatesEndTime') {{ Set-ItemProperty -LiteralPath $k -Name $n -Value $end -Type String }}\n\"paused until $($now.AddDays({PAUSE_DAYS}).ToLocalTime().ToString('dd MMM yyyy HH:mm'))\""
    )
}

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

pub fn quick_scan_script() -> String {
    "Start-MpScan -ScanType QuickScan\n'quick scan finished'".into()
}
pub fn full_scan_script() -> String {
    "Start-MpScan -ScanType FullScan\n'full scan finished'".into()
}
pub fn definitions_script() -> String {
    "$before = (Get-MpComputerStatus).AntivirusSignatureVersion\nUpdate-MpSignature\n$after = (Get-MpComputerStatus).AntivirusSignatureVersion\nif ($after -eq $before) { \"already the newest ($after)\" } else { \"updated from $before to $after\" }".into()
}

/// Warns once per pause: from 3 days before it ends, or within a week after if that was missed.
pub fn pause_notice(end: Time, now: Time, warned_for: Option<Time>) -> Option<String> {
    let left = end - now;
    if warned_for == Some(end) || left > Dur::days(3) || left < Dur::days(-7) {
        return None;
    }
    let when = end.format("%a %d %b %H:%M");
    Some(if left > Dur::ZERO { format!("Windows Update pause ends {when}") } else { format!("Windows Update pause ended {when}") })
}

#[cfg(test)]
mod tests {
    #[test]
    fn pause_script_writes_all_six_values_35_days_apart() {
        // Run against a throwaway key under HKCU instead of the real one under HKLM.
        let key = format!(r"HKCU:\Software\argus-pause-test-{}", std::process::id());
        let script = pause_script().replace(r"HKLM:\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", &key);
        let read = "foreach ($n in 'PauseUpdatesStartTime','PauseFeatureUpdatesStartTime','PauseQualityUpdatesStartTime','PauseUpdatesExpiryTime','PauseFeatureUpdatesEndTime','PauseQualityUpdatesEndTime') { (Get-ItemProperty -LiteralPath $k).$n }";
        let full = format!("New-Item -Path '{key}' -Force | Out-Null\n{script}\n{read}\nRemove-Item -LiteralPath '{key}' -Recurse -Force");
        let out = crate::checks::powershell().args(["-NoProfile", "-NonInteractive", "-Command", &full]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        assert!(lines[0].starts_with("paused until "), "{text}");
        let times: Vec<Time> = lines[1..].iter().map(|l| Time::parse(l).unwrap_or_else(|| panic!("not a time: {l}"))).collect();
        assert_eq!(times.len(), 6);
        assert!(times[..3].iter().all(|t| *t == times[0]) && times[3..].iter().all(|t| *t == times[3]));
        assert_eq!((times[3] - times[0]).num_days(), PAUSE_DAYS);
    }

    #[test]
    fn hardware_summary_counts_errors_after_the_last_check() {
        let t = |s: &str| Time::parse(s).unwrap();
        let times = [t("2027-01-01T03:27:20Z"), t("2027-01-01T03:37:36Z"), t("2026-12-28T11:06:45Z")];
        assert_eq!(hardware_summary(&[], None, false), "No hardware errors in 30 days");
        assert_eq!(hardware_summary(&times, Some(t("2027-01-01T03:30:00Z")), true), "3 corrected errors in 30 days, 1 since the last check");
        assert_eq!(hardware_summary(&times, Some(t("2027-01-01T04:00:00Z")), false), "3 corrected errors in 30 days");
    }

    use super::*;
    use crate::time::{Dur, Time};

    fn at(d: i8, h: i8) -> Time {
        Time::local(2027, 1, d, h, 0, 0)
    }

    #[test]
    fn quiet_until_three_days_before() {
        assert_eq!(pause_notice(at(20, 12), at(17, 11), None), None);
        assert!(pause_notice(at(20, 12), at(17, 12), None).is_some_and(|t| t.contains("ends")));
    }

    #[test]
    fn once_per_pause() {
        let end = at(20, 12);
        assert_eq!(pause_notice(end, at(19, 0), Some(end)), None);
        assert!(pause_notice(end, at(19, 0), Some(end - Dur::days(35))).is_some());
    }

    #[test]
    fn ended_pause_is_reported_for_a_week() {
        assert!(pause_notice(at(10, 12), at(12, 0), None).is_some_and(|t| t.contains("ended")));
        assert_eq!(pause_notice(at(1, 12), at(9, 0), None), None);
    }
}
