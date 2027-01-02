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
            let date = k.get_value::<String, _>("DriverDate").ok().and_then(|d| driver_date(&d));
            out.push(Driver { class: class.clone(), name, provider, version, date });
        }
    }
    out.sort_by(|a, b| (a.class.to_lowercase(), &a.name, &a.version).cmp(&(b.class.to_lowercase(), &b.name, &b.version)));
    out.dedup_by(|a, b| a.class == b.class && a.name == b.name && a.version == b.version);
    out
}

/// The registry stores it as M-D-YYYY; this gives YYYY-MM-DD.
fn driver_date(d: &str) -> Option<String> {
    let p: Vec<&str> = d.split('-').collect();
    (p.len() == 3).then(|| format!("{}-{:0>2}-{:0>2}", p[2], p[0], p[1]))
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

    /// Whether pausing until `new_end` would move the end later, by at least half a day, so the
    /// button that does it can never shorten a pause.
    pub fn would_extend(&self, new_end: Time, now: Time) -> bool {
        match self.end {
            Some(end) if end > now => new_end - end >= Dur::hours(12),
            _ => true,
        }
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
    // The version reads only describe the result, so failing to read one never stops or fails the update.
    "$before = try { (Get-MpComputerStatus).AntivirusSignatureVersion } catch { $null }\nUpdate-MpSignature\n$after = try { (Get-MpComputerStatus).AntivirusSignatureVersion } catch { $null }\nif (-not $before -or -not $after) { 'definitions updated' } elseif ($after -eq $before) { \"already the newest ($after)\" } else { \"updated from $before to $after\" }".into()
}

/// Microsoft's repair sequence for Windows' own files: DISM restores the component store (from Windows Update), then
/// System File Checker replaces damaged files from it. Output goes to files, since both write to the console in ways
/// that trip a script (SFC in UTF-16), and each result is printed as one line for `repair_result`.
pub fn repair_script() -> String {
    r#"$dir = Join-Path $env:TEMP ('argus-repair-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    $d = Start-Process dism.exe -ArgumentList '/Online', '/Cleanup-Image', '/RestoreHealth' -NoNewWindow -Wait -PassThru -RedirectStandardOutput (Join-Path $dir 'dism.txt')
    "dism exit $($d.ExitCode)"
    $s = Start-Process sfc.exe -ArgumentList '/scannow' -NoNewWindow -Wait -PassThru -RedirectStandardOutput (Join-Path $dir 'sfc.txt')
    $t = [IO.File]::ReadAllText((Join-Path $dir 'sfc.txt'), [Text.Encoding]::Unicode) -replace "`0", ''
    $lines = @($t -split "`r?`n" | Where-Object { $_.Trim() })
    $line = @($lines | Where-Object { $_ -match 'Windows Resource Protection' }) | Select-Object -Last 1
    if (-not $line) { $line = $lines | Select-Object -Last 1 }
    "sfc: $line"
} finally {
    Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
}"#
    .into()
}

/// Microsoft's reset of Windows Update's components (Learn: "Reset Windows Update components manually"): stop BITS,
/// Windows Update and Cryptographic Services, set aside the download queue, the update database and downloads and
/// catroot2, then start the services again. Windows builds fresh ones; installed updates stay, the history list
/// in Settings starts empty. Everything is renamed with a dated .bak, not deleted. The optional steps that reset
/// the services' permissions or network settings are left out. Refuses while a restart is pending or Windows is
/// servicing, so nothing is pulled from under an update.
pub fn update_reset_script() -> String {
    r#"$pending = @('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired', 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') | Where-Object { Test-Path $_ }
if ($pending) { throw 'Windows is waiting for a restart to finish updating. Restart first, then try again if updates still fail.' }
if ((Get-Service TrustedInstaller).Status -eq 'Running' -or (Get-Process TiWorker -ErrorAction SilentlyContinue)) { throw 'Windows is installing or tidying up updates right now. Try again when that has finished.' }
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$services = 'bits', 'wuauserv', 'cryptsvc'
try {
    foreach ($s in $services) { Stop-Service -Name $s -Force -ErrorAction Stop }
    foreach ($s in $services) { (Get-Service $s).WaitForStatus('Stopped', '00:00:30') }
    $queue = Join-Path $env:ALLUSERSPROFILE 'Microsoft\Network\Downloader'
    Get-ChildItem -LiteralPath $queue -Filter 'qmgr*.dat' -Force -ErrorAction SilentlyContinue | ForEach-Object { Rename-Item -LiteralPath $_.FullName "$($_.Name).bak-$stamp" -ErrorAction Stop }
    foreach ($d in @((Join-Path $env:SystemRoot 'SoftwareDistribution\DataStore'), (Join-Path $env:SystemRoot 'SoftwareDistribution\Download'), (Join-Path $env:SystemRoot 'System32\catroot2'))) {
        if (Test-Path -LiteralPath $d) { Rename-Item -LiteralPath $d "$(Split-Path -Leaf $d).bak-$stamp" -ErrorAction Stop }
    }
} finally {
    foreach ($s in 'cryptsvc', 'bits', 'wuauserv') { Start-Service -Name $s -ErrorAction SilentlyContinue }
}
"set aside with .bak-$stamp""#
        .into()
}

/// What the repair found, in a sentence, from the script's "dism exit N" and "sfc: <message>" lines.
pub fn repair_result(out: &str) -> String {
    let sfc = out.lines().find_map(|l| l.strip_prefix("sfc: ")).unwrap_or("").trim();
    let dism: Option<i64> = out.lines().find_map(|l| l.strip_prefix("dism exit ")).and_then(|c| c.trim().parse().ok());
    // System File Checker reports only in words, not exit codes; these are its four messages.
    let mut text = if sfc.contains("did not find any integrity violations") {
        "No damaged Windows files found.".to_string()
    } else if sfc.contains("successfully repaired") {
        "Damaged Windows files were repaired. Restart Windows to finish.".to_string()
    } else if sfc.contains("unable to fix some") {
        r"Some damaged files couldn't be repaired; the details are in C:\Windows\Logs\CBS\CBS.log.".to_string()
    } else if sfc.contains("could not perform the requested operation") {
        "System File Checker couldn't run; Microsoft suggests trying it in Safe Mode.".to_string()
    } else if sfc.is_empty() {
        "System File Checker gave no result.".to_string()
    } else {
        format!("System File Checker: {sfc}")
    };
    match dism {
        Some(0) | None => {}
        Some(3010) => text.push_str(" DISM needs a restart to finish."),
        Some(c) => text.push_str(&format!(" DISM couldn't finish (exit code {c}); it gets its repair files from Windows Update, so it needs the internet.")),
    }
    text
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

/// The parse errors PowerShell finds in a script, without running it.
#[cfg(test)]
pub(crate) fn ps_syntax_errors(script: &str) -> Vec<String> {
    let check = "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput($env:ARGUS_TEST_SCRIPT, [ref]$null, [ref]$e); $e | ForEach-Object { $_.Message }";
    let out = crate::checks::powershell().env("ARGUS_TEST_SCRIPT", script).args(["-NoProfile", "-NonInteractive", "-Command", check]).output().expect("PowerShell runs");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn update_reset_follows_microsoft_and_deletes_nothing() {
        let s = update_reset_script();
        for want in [
            "RebootRequired",
            "RebootPending",
            "TrustedInstaller",
            "'bits', 'wuauserv', 'cryptsvc'",
            r"SoftwareDistribution\DataStore",
            r"SoftwareDistribution\Download",
            r"System32\catroot2",
            "qmgr*.dat",
            "finally",
        ] {
            assert!(s.contains(want), "{want}: {s}");
        }
        assert!(!s.contains("Remove-Item") && !s.contains("sdset") && !s.contains("winsock"), "{s}");
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", crate::fix::q(&s));
        assert!(crate::fix::run_wrapped(&check).starts_with("OK"));
    }
    #[test]
    fn pausing_again_never_shortens_a_pause() {
        let now = Time::local(2027, 1, 1, 12, 0, 0);
        let new_end = now + Dur::days(PAUSE_DAYS);
        let pause = |end: Option<Time>| Pause { start: None, end };
        assert!(pause(None).would_extend(new_end, now));
        assert!(pause(Some(now - Dur::days(1))).would_extend(new_end, now), "an ended pause can start again");
        assert!(pause(Some(now + Dur::days(10))).would_extend(new_end, now));
        assert!(!pause(Some(now + Dur::days(PAUSE_DAYS))).would_extend(new_end, now), "same end");
        assert!(!pause(Some(now + Dur::days(40))).would_extend(new_end, now), "would shorten");
        assert!(!pause(Some(new_end - Dur::hours(11))).would_extend(new_end, now), "less than half a day later");
    }

    use super::*;
    use crate::time::{Dur, Time};

    fn at(d: i8, h: i8) -> Time {
        Time::local(2027, 1, d, h, 0, 0)
    }

    fn t(s: &str) -> Time {
        Time::parse(s).unwrap()
    }

    /// Deletes the throwaway key even if the test fails halfway.
    struct TestKey(String, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn pause_script_writes_all_six_values_35_days_apart() {
        // Run against a throwaway key under HKCU instead of the real one under HKLM.
        let guard = TestKey(format!(r"Software\argus-test-{}", std::process::id()), crate::fix::registry_test_lock());
        let key = format!(r"HKCU:\{}", guard.0);
        let script = pause_script().replace(r"HKLM:\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", &key);
        assert_ne!(script, pause_script(), "the script no longer names the key this test swaps out");
        let read = "foreach ($n in 'PauseUpdatesStartTime','PauseFeatureUpdatesStartTime','PauseQualityUpdatesStartTime','PauseUpdatesExpiryTime','PauseFeatureUpdatesEndTime','PauseQualityUpdatesEndTime') { (Get-ItemProperty -LiteralPath $k).$n }";
        let full = format!("New-Item -Path '{key}' -Force | Out-Null\n{script}\n{read}");
        let before = Time::now();
        let out = crate::checks::powershell().args(["-NoProfile", "-NonInteractive", "-Command", &full]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        assert!(lines.first().is_some_and(|l| l.starts_with("paused until ")), "{text}{}", String::from_utf8_lossy(&out.stderr));
        let times: Vec<Time> = lines[1..].iter().map(|l| Time::parse(l).unwrap_or_else(|| panic!("not a time: {l}"))).collect();
        assert_eq!(times.len(), 6);
        assert!(times[..3].iter().all(|t| *t == times[0]) && times[3..].iter().all(|t| *t == times[3]));
        assert_eq!((times[3] - times[0]).num_days(), PAUSE_DAYS);
        // Written as UTC, so the start is now and not hours off by the time zone.
        assert!((times[0] - before).num_minutes().abs() <= 1, "start {times:?} vs {before:?}");
    }

    #[test]
    fn hardware_summary_counts_errors_after_the_last_check() {
        let times = [t("2027-01-01T03:27:20Z"), t("2027-01-01T03:37:36Z"), t("2026-12-28T11:06:45Z")];
        assert_eq!(hardware_summary(&[], None, false), "No hardware errors in 30 days");
        assert_eq!(hardware_summary(&[], Some(t("2027-01-01T03:30:00Z")), false), "No hardware errors in 30 days");
        assert_eq!(hardware_summary(&times, Some(t("2027-01-01T03:30:00Z")), true), "3 corrected errors in 30 days, 1 since the last check");
        assert_eq!(hardware_summary(&times, Some(t("2027-01-01T03:30:00Z")), false), "3 corrected errors in 30 days  ·  1 since the last check, in Findings after the next one");
        assert_eq!(hardware_summary(&times, Some(t("2026-12-01T00:00:00Z")), true), "3 corrected errors in 30 days, 3 since the last check");
        assert_eq!(hardware_summary(&times, Some(t("2027-01-01T04:00:00Z")), false), "3 corrected errors in 30 days");
        assert_eq!(hardware_summary(&times, None, false), "3 corrected errors in 30 days", "never checked: nothing to call new");
    }

    #[test]
    fn hardware_summary_one_error_and_one_at_the_check_time() {
        let one = [t("2027-01-01T03:30:00Z")];
        assert_eq!(hardware_summary(&one, None, true), "1 corrected error in 30 days");
        // An error logged at the very moment of the last check was read by that check.
        assert_eq!(hardware_summary(&one, Some(t("2027-01-01T03:30:00Z")), true), "1 corrected error in 30 days");
        assert_eq!(hardware_summary(&one, Some(t("2027-01-01T03:29:59Z")), true), "1 corrected error in 30 days, 1 since the last check");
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
        assert!(pause_notice(at(10, 12), at(10, 12), None).is_some_and(|t| t.contains("ended")), "at the moment it ends");
        assert!(pause_notice(at(10, 12), at(17, 12), None).is_some(), "exactly a week after");
        assert_eq!(pause_notice(at(1, 12), at(9, 0), None), None);
    }

    #[test]
    fn driver_dates_become_year_first() {
        assert_eq!(driver_date("3-7-2024").as_deref(), Some("2024-03-07"));
        assert_eq!(driver_date("12-31-2023").as_deref(), Some("2023-12-31"));
        assert_eq!(driver_date("2024"), None);
        assert_eq!(driver_date(""), None);
    }

    #[test]
    fn drivers_leave_out_microsoft_and_repeats() {
        let list = drivers();
        assert!(list.iter().all(|d| !d.provider.to_ascii_lowercase().starts_with("microsoft")));
        assert!(list.windows(2).all(|w| !(w[0].class == w[1].class && w[0].name == w[1].name && w[0].version == w[1].version)));
        assert!(list.iter().filter_map(|d| d.date.as_deref()).all(|d| d.len() == 10 && d.as_bytes()[4] == b'-'), "dates are YYYY-MM-DD");
    }

    #[test]
    fn defender_result_reads() {
        // The shape INFO_PS prints, with the offsets and seven-digit fractions PowerShell's 'o' format gives.
        let on: Info = serde_json::from_str(
            r#"{"defender":{"rtp":true,"sig_version":"1.443.12.0","sig_updated":"2027-01-01T15:41:49.3880000+11:00","sig_installed":null,"quick":"2027-01-01T17:46:25.9282152+11:00","full":null,"detections":2}}"#,
        )
        .unwrap();
        let d = on.defender.unwrap();
        assert!(d.rtp && d.detections == 2 && d.full.is_none() && d.sig_installed.is_none());
        assert_eq!(d.sig_updated, Some(t("2027-01-01T04:41:49.388Z")));
        assert!(d.quick.is_some());
        let off: Info = serde_json::from_str(r#"{"defender_error":"Invalid class"}"#).unwrap();
        assert!(off.defender.is_none() && off.defender_error.as_deref() == Some("Invalid class"));
    }

    #[test]
    fn scripts_parse() {
        for script in [INFO_PS.to_string(), pause_script(), quick_scan_script(), full_scan_script(), definitions_script()] {
            assert_eq!(ps_syntax_errors(&script), Vec::<String>::new(), "{script}");
        }
        assert!(!ps_syntax_errors("if ($x {").is_empty(), "the check finds errors");
    }

    #[test]
    fn repair_results_read_sfc_and_dism() {
        let r = |o: &str| super::repair_result(o);
        assert_eq!(r("dism exit 0\nsfc: Windows Resource Protection did not find any integrity violations."), "No damaged Windows files found.");
        assert!(r("dism exit 0\nsfc: Windows Resource Protection found corrupt files and successfully repaired them.").contains("Restart Windows"));
        assert!(r("dism exit 0\nsfc: Windows Resource Protection found corrupt files but was unable to fix some of them.").contains("CBS.log"));
        assert!(r("dism exit 3010\nsfc: Windows Resource Protection did not find any integrity violations.").ends_with("DISM needs a restart to finish."));
        assert!(r("dism exit 1726\nsfc: x").contains("exit code 1726"));
        let check = format!(
            "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e) {{ throw ($e -join '; ') }}",
            crate::fix::q(&super::repair_script())
        );
        assert_eq!(crate::fix::run_wrapped(&check), "OK");
    }
}
