//! When the PC started, slept, woke, shut down and was signed into, from Windows' event logs.
//!
//! The System log needs no admin. Sign-ins with unlocks and failed attempts are in the Security
//! log, which only administrators can read, so that part runs as a confirmed admin script whose
//! output lines are read back with `parse`.

use crate::time::{Dur, Time};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Start,
    /// Windows shut down or restarted; the detail says which and who asked, when known.
    Stop,
    /// Windows started again without shutting down cleanly (a crash, power loss or held power button).
    Unclean,
    Sleep,
    Hibernate,
    Wake,
    SignIn,
    SignOut,
    Unlock,
    FailedSignIn,
    /// A shutdown or restart request; folded into the `Stop` that follows it.
    Request,
}

impl Kind {
    fn from_tag(s: &str) -> Option<Kind> {
        Some(match s {
            "start" => Kind::Start,
            "stop" => Kind::Stop,
            "unclean" => Kind::Unclean,
            "sleep" => Kind::Sleep,
            "hibernate" => Kind::Hibernate,
            "wake" => Kind::Wake,
            "signin" => Kind::SignIn,
            "signout" => Kind::SignOut,
            "unlock" => Kind::Unlock,
            "failed" => Kind::FailedSignIn,
            "request" => Kind::Request,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Start => "Started",
            Kind::Stop => "Shut down",
            Kind::Unclean => "Started after an unclean stop",
            Kind::Sleep => "Went to sleep",
            Kind::Hibernate => "Hibernated",
            Kind::Wake => "Woke up",
            Kind::SignIn => "Signed in",
            Kind::SignOut => "Signed out",
            Kind::Unlock => "Unlocked",
            Kind::FailedSignIn => "Failed sign-in",
            Kind::Request => "Shutdown requested",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub time: Time,
    pub kind: Kind,
    pub detail: String,
}

/// Reads lines of `time<TAB>tag<TAB>detail`, skipping anything else, and folds each shutdown
/// request into the stop that follows it. Newest first.
pub fn parse(lines: &[String]) -> Vec<Event> {
    let mut events: Vec<Event> = lines
        .iter()
        .filter_map(|l| {
            let mut parts = l.trim_end_matches('\r').splitn(3, '\t');
            let time = Time::parse(parts.next()?)?;
            let kind = Kind::from_tag(parts.next()?)?;
            Some(Event { time, kind, detail: parts.next().unwrap_or("").trim().to_string() })
        })
        .collect();
    events.sort_by_key(|e| e.time);
    // An admin account's unlock is logged twice, once per sign-in session; keep one.
    events.dedup_by(|b, a| a.kind == b.kind && a.detail == b.detail && b.time - a.time <= Dur::seconds(2));
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    let mut request: Option<Event> = None;
    for e in events {
        match e.kind {
            // Windows logs its own request as SYSTEM right after the person's; keep the person's.
            Kind::Request => {
                let keep = request.as_ref().is_some_and(|r| e.time - r.time <= Dur::minutes(5) && !r.detail.contains(SYSTEM));
                if !keep {
                    request = Some(e);
                }
            }
            Kind::Stop => {
                let mut e = e;
                // A request more than a few minutes before the stop belonged to something else.
                if let Some(r) = request.take().filter(|r| e.time - r.time <= Dur::minutes(5)) {
                    e.detail = r.detail;
                }
                out.push(e);
            }
            _ => out.push(e),
        }
    }
    out.reverse();
    out
}

const SYSTEM: &str = "NT AUTHORITY";

/// The System log part, which needs no admin.
pub fn read(days: i64) -> Result<Vec<Event>, String> {
    let script = SYSTEM_PS.replace("__DAYS__", &days.to_string());
    let out = crate::checks::powershell()
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &crate::checks::encoded_command(&script)])
        .output()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    Ok(parse(&lines))
}

/// The Security log part: interactive sign-ins, unlocks and failed attempts. Run as admin.
pub fn admin_script(days: i64) -> String {
    SECURITY_PS.replace("__DAYS__", &days.to_string())
}

const SYSTEM_PS: &str = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
$since = (Get-Date).AddDays(-__DAYS__)
function Short($u) { $u -replace "^$([regex]::Escape($env:COMPUTERNAME))\\", '' }
function Name($sid) { try { Short (New-Object Security.Principal.SecurityIdentifier $sid).Translate([Security.Principal.NTAccount]).Value } catch { $sid } }
function Out($t, $tag, $detail) { "{0}`t{1}`t{2}" -f ([datetime]$t).ToUniversalTime().ToString('o'), $tag, $detail }
$filters = @(
  @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-General'; Id = 12, 13; StartTime = $since },
  @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Kernel-Power'; Id = 41; StartTime = $since },
  @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Power-Troubleshooter'; Id = 1; StartTime = $since },
  @{ LogName = 'System'; ProviderName = 'Microsoft-Windows-Winlogon'; Id = 7001, 7002; StartTime = $since },
  @{ LogName = 'System'; ProviderName = 'User32'; Id = 1074; StartTime = $since }
)
foreach ($f in $filters) {
  foreach ($e in @(Get-WinEvent -FilterHashtable $f -ErrorAction SilentlyContinue)) {
    $d = @{}; foreach ($x in ([xml]$e.ToXml()).Event.EventData.Data) { $d[$x.Name] = $x.'#text' }
    switch ("$($e.ProviderName)/$($e.Id)") {
      'Microsoft-Windows-Kernel-General/12' { Out $e.TimeCreated 'start' '' }
      'Microsoft-Windows-Kernel-General/13' { Out $e.TimeCreated 'stop' '' }
      'Microsoft-Windows-Kernel-Power/41' { Out $e.TimeCreated 'unclean' '' }
      'Microsoft-Windows-Power-Troubleshooter/1' {
        $hib = ($d['TargetState'] -eq '5') -or ([int64]$d['HiberPagesWritten'] -gt 0)
        Out $d['SleepTime'] ($(if ($hib) { 'hibernate' } else { 'sleep' })) ''
        Out $d['WakeTime'] 'wake' $d['WakeSourceText']
      }
      'Microsoft-Windows-Winlogon/7001' { Out $e.TimeCreated 'signin' (Name $d['UserSid']) }
      'Microsoft-Windows-Winlogon/7002' { Out $e.TimeCreated 'signout' (Name $d['UserSid']) }
      'User32/1074' {
        $what = if ($d['param5'] -match 'restart') { 'restart' } else { 'shut down' }
        $by = ($d['param1'] -replace ' \(.*\)$', '') | Split-Path -Leaf
        $by = switch -regex ($by) { '^StartMenuExperienceHost' { 'the Start menu' } '^explorer' { 'Explorer' } '^winlogon' { 'Windows' } default { $by } }
        Out $e.TimeCreated 'request' ("{0}, asked by {1} for {2}" -f $what, $by, (Short $d['param7']))
      }
    }
  }
}
"#;

const SECURITY_PS: &str = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
$since = (Get-Date).AddDays(-__DAYS__)
function Out($t, $tag, $detail) { "{0}`t{1}`t{2}" -f ([datetime]$t).ToUniversalTime().ToString('o'), $tag, $detail }
# 2 = at the keyboard, 7 = unlock, 11 = at the keyboard with cached credentials.
$types = '2', '7', '11'
$n = 0
# Filtered by the event log service itself: Windows logs thousands of service and network sign-ins a day,
# and unpacking each one only to skip it is what made this slow.
$ms = [int64]((Get-Date) - $since).TotalMilliseconds
$xpath = "*[System[(EventID=4624 or EventID=4625) and TimeCreated[timediff(@SystemTime) <= $ms]]] and *[EventData[Data[@Name='LogonType']='2' or Data[@Name='LogonType']='7' or Data[@Name='LogonType']='11']]"
foreach ($e in @(Get-WinEvent -LogName Security -FilterXPath $xpath -ErrorAction SilentlyContinue)) {
  $d = @{}; foreach ($x in ([xml]$e.ToXml()).Event.EventData.Data) { $d[$x.Name] = $x.'#text' }
  if ($types -notcontains $d['LogonType']) { continue }
  # Windows' own window manager and font host sign in too; they aren't people.
  if ($d['TargetDomainName'] -in 'Window Manager', 'Font Driver Host') { continue }
  $dom = $d['TargetDomainName']; $name = $d['TargetUserName']
  $user = if (-not $name -or $name -eq '-') { 'no account name given' } elseif ($dom -and $dom -ne '-' -and $dom -ne $env:COMPUTERNAME -and $dom -ne 'MicrosoftAccount') { "$dom\$name" } else { $name }
  if ($e.Id -eq 4625) {
    # The sub-status is the specific reason when there is one.
    $code = if ($d['SubStatus'] -and $d['SubStatus'] -ne '0x0') { $d['SubStatus'] } else { $d['Status'] }
    $why = switch ("$code".ToLower()) {
      '0xc000006a' { 'wrong password or PIN' } '0xc0000064' { 'no such account' } '0xc0000234' { 'account locked out' }
      '0xc0000072' { 'account turned off' } '0xc000006f' { 'outside allowed sign-in hours' } '0xc0000071' { 'password expired' }
      '0xc0000193' { 'account expired' } '0xc0000133' { 'clock out of sync' } '0xc000015b' { 'not allowed to sign in this way' }
      default { "Windows code $code" } }
    Out $e.TimeCreated 'failed' "$($user): $why"; $n++
  }
  elseif ($d['LogonType'] -eq '7') { Out $e.TimeCreated 'unlock' $user; $n++ }
}
"Read $n sign-in events from the Security log."
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_security_query_is_one_the_event_log_accepts() {
        // The Security log needs admin, so the same query runs against the System log, where it finds nothing;
        // a malformed query fails with "invalid" instead of "no events".
        let script = admin_script(1).replace("-LogName Security", "-LogName System").replace("-FilterXPath $xpath -ErrorAction SilentlyContinue", "-FilterXPath $xpath -ErrorAction Stop");
        let text = crate::fix::run_wrapped(&script);
        assert!(text.contains("No events were found") || text.contains("Read 0 sign-in events"), "{text}");
        assert!(!text.to_lowercase().contains("invalid"), "{text}");
    }

    #[test]
    fn reads_lines_newest_first_and_skips_others() {
        let e = parse(&lines(&[
            "2026-12-31T10:00:00Z\tstart\t",
            "Read 3 sign-in events from the Security log.",
            "2026-12-31T12:00:00Z\twake\tUSB controller",
            "2026-12-31T11:00:00Z\tsleep\t",
            "not a time\tstart\t",
            "2026-12-31T13:00:00Z\tsomething\t",
        ]));
        assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::Wake, Kind::Sleep, Kind::Start]);
        assert_eq!(e[0].detail, "USB controller");
    }

    #[test]
    fn folds_a_recent_request_into_the_stop() {
        let e = parse(&lines(&["2026-12-31T22:25:22Z\trequest\trestart, asked by Start for PC\\me", "2026-12-31T22:25:47Z\tstop\t"]));
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, Kind::Stop);
        assert_eq!(e[0].detail, "restart, asked by Start for PC\\me");
    }

    #[test]
    fn the_person_s_request_wins_over_windows_own() {
        let e = parse(&lines(&[
            "2026-12-30T11:03:48Z\trequest\tshut down, asked by Explorer for me",
            "2026-12-30T11:03:49Z\trequest\tshut down, asked by Windows for NT AUTHORITY\\SYSTEM",
            "2026-12-30T11:03:53Z\tstop\t",
        ]));
        assert_eq!(e[0].detail, "shut down, asked by Explorer for me");
    }

    #[test]
    fn the_same_unlock_twice_counts_once() {
        let e = parse(&lines(&["2027-01-01T03:10:11.0194892Z\tunlock\tme@example.com", "2027-01-01T03:10:11.0194740Z\tunlock\tme@example.com", "2027-01-01T04:10:11Z\tunlock\tme@example.com"]));
        assert_eq!(e.len(), 2);
    }

    #[test]
    fn missing_detail_and_carriage_returns() {
        let e = parse(&lines(&["2026-12-31T10:00:00Z\tstart\r", "2026-12-31T11:00:00Z\twake\tPower button\r", "", "2026-12-31T12:00:00Z"]));
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].kind, e[0].detail.as_str()), (Kind::Wake, "Power button"));
        assert_eq!((e[1].kind, e[1].detail.as_str()), (Kind::Start, ""));
        assert!(parse(&[]).is_empty());
    }

    #[test]
    fn every_tag_the_scripts_print_is_read() {
        let tags = ["start", "stop", "unclean", "sleep", "hibernate", "wake", "signin", "signout", "unlock", "failed"];
        let input: Vec<String> = tags.iter().enumerate().map(|(i, t)| format!("2026-12-31T10:{i:02}:00Z\t{t}\tx")).collect();
        assert_eq!(parse(&input).len(), tags.len());
        for t in tags.iter().chain(["request"].iter()) {
            assert!(SYSTEM_PS.contains(&format!("'{t}'")) || SECURITY_PS.contains(&format!("'{t}'")), "no script prints {t}");
        }
    }

    #[test]
    fn the_request_is_folded_past_a_sign_out() {
        // Shutting down signs the person out between the request and the stop.
        let e = parse(&lines(&["2026-12-31T22:25:22Z\trequest\tshut down, asked by Explorer for me", "2026-12-31T22:25:30Z\tsignout\tme", "2026-12-31T22:25:47Z\tstop\t"]));
        assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![Kind::Stop, Kind::SignOut]);
        assert_eq!(e[0].detail, "shut down, asked by Explorer for me");
    }

    #[test]
    fn windows_request_first_then_the_person_s() {
        let e = parse(&lines(&[
            "2026-12-30T11:03:48Z\trequest\trestart, asked by Windows for NT AUTHORITY\\SYSTEM",
            "2026-12-30T11:03:49Z\trequest\trestart, asked by the Start menu for me",
            "2026-12-30T11:03:53Z\tstop\t",
        ]));
        assert_eq!(e[0].detail, "restart, asked by the Start menu for me");
    }

    #[test]
    fn a_request_is_used_once() {
        let e = parse(&lines(&["2026-12-31T10:00:00Z\trequest\trestart, asked by x for y", "2026-12-31T10:01:00Z\tstop\t", "2026-12-31T10:03:00Z\tstart\t", "2026-12-31T10:04:00Z\tstop\t"]));
        assert_eq!(e.iter().filter(|e| e.kind == Kind::Stop).map(|e| e.detail.as_str()).collect::<Vec<_>>(), ["", "restart, asked by x for y"]);
    }

    #[test]
    fn unlocks_by_different_people_or_seconds_apart_all_count() {
        let e = parse(&lines(&[
            "2027-01-01T03:10:11Z\tunlock\tme",
            "2027-01-01T03:10:11Z\tunlock\tyou",
            "2027-01-01T03:20:11Z\tunlock\tme",
            "2027-01-01T03:20:14Z\tunlock\tme",
            "2027-01-01T03:20:14Z\tfailed\tme: wrong password or PIN",
            "2027-01-01T03:30:00Z\tunlock\tme",
            "2027-01-01T03:30:02Z\tunlock\tme",
        ]));
        assert_eq!(e.len(), 6, "only the last two, 2 seconds apart, are one unlock");
    }

    #[test]
    fn admin_script_uses_the_days_and_parses() {
        let script = admin_script(7);
        assert!(script.contains("AddDays(-7)") && !script.contains("__DAYS__"));
        assert_eq!(crate::maint::ps_syntax_errors(&script), Vec::<String>::new());
        assert_eq!(crate::maint::ps_syntax_errors(&SYSTEM_PS.replace("__DAYS__", "7")), Vec::<String>::new());
    }

    #[test]
    fn an_old_request_is_not_folded() {
        let e = parse(&lines(&["2026-12-31T20:00:00Z\trequest\trestart, asked by x for y", "2026-12-31T22:00:00Z\tstop\t"]));
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].detail, "");
    }
}
