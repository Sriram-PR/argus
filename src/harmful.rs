//! Settings that tuning tools and guides often change, which make Windows slower, less safe or use more power,
//! with a fix that puts back Windows' default. Each is read without admin, except the boot options.
use crate::checks::{self, RegVal};
use crate::fix::q;
use crate::optimize::{self, Power};

#[derive(Default)]
pub struct Found {
    pub id: &'static str,
    /// Tells apart entries of the same kind, such as which program, for Ignore; empty when there's one.
    pub key: String,
    /// A Settings or Windows Security page to open instead of a script, for what Windows wants changed there.
    pub open: Option<&'static str>,
    pub title: String,
    /// What is set now and why it's worth undoing.
    pub detail: String,
    pub fix: String,
    pub admin: bool,
    /// When the fix takes effect, if not at once.
    pub when: Option<&'static str>,
}

const RESTART: &str = "Takes effect after a restart.";
const KERNEL: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel";
const MEMORY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const SYSTEM_PROFILE: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const DEFENDER: &str = r"HKLM\SOFTWARE\Microsoft\Windows Defender";
const DEFENDER_POLICY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender";
const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
/// Minimum processor state, in the processor settings.
const MIN_CPU: Power = Power { subgroup: "54533251-82be-4824-96c1-47b60b740d00", setting: "893dee8e-2bef-41e0-89c6-b55d0929964c", dc: 5, names: &[] };

fn int(path: &str, name: &str) -> Option<u64> {
    match checks::reg_read(path, name)? {
        RegVal::Int(n) => Some(n as u64),
        RegVal::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

fn ps(path: &str) -> String {
    let (hive, rest) = path.split_once('\\').unwrap_or((path, ""));
    q(&format!("{hive}:\\{rest}"))
}

fn remove(path: &str, names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("Remove-ItemProperty -LiteralPath {} -Name {} -ErrorAction SilentlyContinue\nWrite-Output {}", ps(path), q(n), q(&format!("{n}: removed"))))
        .collect::<Vec<_>>()
        .join("\n")
}

fn set(path: &str, name: &str, value: u32) -> String {
    format!("New-ItemProperty -LiteralPath {} -Name {} -Value {value} -PropertyType DWord -Force | Out-Null\nWrite-Output {}", ps(path), q(name), q(&format!("{name} = {value}")))
}

pub fn has_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // 128 means no battery, 255 unknown.
    unsafe { GetSystemPowerStatus(&mut s) != 0 && s.BatteryFlag != 128 && s.BatteryFlag != 255 }
}

/// What this PC has now, as registry reads and the active power plan.
pub struct Reading {
    pub spectre_override: Option<u64>,
    pub global_timer: Option<u64>,
    pub sysmain_start: Option<u64>,
    pub battery: bool,
    pub min_cpu_dc: Option<u32>,
    pub scheme: Option<String>,
    pub scheme_name: String,
    pub mouse_queue: Option<u64>,
    pub keyboard_queue: Option<u64>,
    pub responsiveness: Option<u64>,
    pub pua: Option<u64>,
    pub pua_policy: Option<u64>,
    pub sehop_off: Option<u64>,
}

pub fn read() -> Reading {
    let scheme = optimize::active_scheme();
    let scheme_name = scheme
        .as_deref()
        .and_then(|s| match checks::reg_read(&format!(r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{s}"), "FriendlyName") {
            Some(RegVal::Text(t)) => Some(t),
            _ => None,
        })
        .unwrap_or_default();
    Reading {
        spectre_override: int(MEMORY, "FeatureSettingsOverride"),
        global_timer: int(KERNEL, "GlobalTimerResolutionRequests"),
        sysmain_start: int(r"HKLM\SYSTEM\CurrentControlSet\Services\SysMain", "Start"),
        battery: has_battery(),
        min_cpu_dc: optimize::power_dc(&MIN_CPU),
        scheme,
        scheme_name,
        mouse_queue: int(r"HKLM\SYSTEM\CurrentControlSet\Services\mouclass\Parameters", "MouseDataQueueSize"),
        keyboard_queue: int(r"HKLM\SYSTEM\CurrentControlSet\Services\kbdclass\Parameters", "KeyboardDataQueueSize"),
        responsiveness: int(SYSTEM_PROFILE, "SystemResponsiveness"),
        pua: int(DEFENDER, "PUAProtection"),
        pua_policy: int(DEFENDER_POLICY, "PUAProtection"),
        sehop_off: int(KERNEL, "DisableExceptionChainValidation"),
    }
}

impl Found {
    /// What Ignore remembers.
    pub fn ignore_key(&self) -> String {
        if self.key.is_empty() {
            self.id.to_string()
        } else {
            format!("{}:{}", self.id, self.key)
        }
    }
}

pub fn scan() -> Vec<Found> {
    let mut out = found(&read());
    let hosts = std::fs::read(hosts_path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    out.extend(more(&|p: &str, n: &str| checks::reg_read(p, n), &hosts, has_battery()));
    out.extend(debuggers().into_iter().filter_map(|(exe, dbg)| debugger_found(&exe, &dbg, |p| std::path::Path::new(p).exists())));
    out.extend(unquoted_services().into_iter().map(|(name, path)| unquoted_found(&name, &path, |p| std::path::Path::new(p).exists())));
    out
}

fn hosts_path() -> String {
    format!(r"{}\System32\drivers\etc\hosts", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

/// A number, or a number kept as text, as tools write both.
fn num(v: Option<RegVal>) -> Option<u64> {
    match v? {
        RegVal::Int(n) => Some(n as u64),
        RegVal::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

fn text(v: Option<RegVal>) -> Option<String> {
    match v? {
        RegVal::Text(t) => Some(t),
        _ => None,
    }
}

const POLICIES: &str = r"HKLM\SOFTWARE\Policies\Microsoft";
const DEFENDER_POL: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender";

/// Domains Windows Update, activation and Microsoft Defender need, which a hosts file entry would cut off.
pub const NEEDED_DOMAINS: &[&str] = &[
    "windowsupdate.com",
    "update.microsoft.com",
    "delivery.mp.microsoft.com",
    "do.dsp.mp.microsoft.com",
    "licensing.mp.microsoft.com",
    "sls.microsoft.com",
    "wdcp.microsoft.com",
    "wdcpalt.microsoft.com",
    "wd.microsoft.com",
    "definitionupdates.microsoft.com",
    "smartscreen.microsoft.com",
    "smartscreen-prod.microsoft.com",
    "checkappexec.microsoft.com",
    "urs.microsoft.com",
];

/// Host names in the hosts file that send a domain Windows needs elsewhere.
pub fn blocked_hosts(hosts: &str) -> Vec<String> {
    let mut out = vec![];
    for line in hosts.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut parts = line.split_whitespace();
        if parts.next().is_none() {
            continue;
        }
        for host in parts {
            let h = host.trim_end_matches('.').to_ascii_lowercase();
            if NEEDED_DOMAINS.iter().any(|d| h == *d || h.ends_with(&format!(".{d}"))) && !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

/// Removes the hosts lines naming those domains, keeping a copy first and the file's attributes as they were.
fn hosts_fix(hosts: &[String]) -> String {
    let names = hosts.iter().map(|h| q(h)).collect::<Vec<_>>().join(", ");
    format!(
        "$f = Join-Path $env:SystemRoot 'System32\\drivers\\etc\\hosts'\n$names = @({names})\nCopy-Item -LiteralPath $f -Destination \"$f.argus-bak\" -Force\n$item = Get-Item -LiteralPath $f -Force\n$attrs = $item.Attributes\n$item.Attributes = 'Normal'\ntry {{\n    $kept = @(Get-Content -LiteralPath $f | Where-Object {{ $line = ($_ -split '#')[0]; -not (@($line -split '\\s+' | Select-Object -Skip 1 | Where-Object {{ $names -contains $_.TrimEnd('.').ToLower() }}).Count) }})\n    Set-Content -LiteralPath $f -Value $kept -Encoding ASCII\n}} finally {{ (Get-Item -LiteralPath $f -Force).Attributes = $attrs }}\nipconfig /flushdns | Out-Null\nWrite-Output ('Removed the lines for ' + ($names -join ', ') + '; the old file is hosts.argus-bak')"
    )
}

fn ps_path(path: &str) -> String {
    let (hive, rest) = path.split_once('\\').unwrap_or((path, ""));
    q(&format!("{hive}:\\{rest}"))
}

fn remove_each(values: &[(String, String)]) -> String {
    values
        .iter()
        .map(|(p, n)| format!("Remove-ItemProperty -LiteralPath {} -Name {} -ErrorAction SilentlyContinue\nWrite-Output {}", ps_path(p), q(n), q(&format!("{n}: removed"))))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sets services back to how Windows starts them, with sc.exe, which also knows delayed start.
fn services_fix(services: &[(&str, &str)]) -> String {
    services
        .iter()
        .map(|(name, start)| {
            format!("sc.exe config {name} start= {start} | Out-Null\nif ($LASTEXITCODE) {{ throw \"sc.exe couldn't change {name}: exit code $LASTEXITCODE\" }}\nWrite-Output '{name}: {start}'")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rest of what tools leave, read through `get` so it can be tested without a real registry.
pub fn more(get: &dyn Fn(&str, &str) -> Option<RegVal>, hosts: &str, battery: bool) -> Vec<Found> {
    let mut out = vec![];
    let is = |p: &str, n: &str, v: u64| num(get(p, n)) == Some(v);

    if is(&format!(r"{POLICIES}\Windows\AppCompat"), "DisableEngine", 1) {
        out.push(Found {
            id: "appcompat",
            title: "Windows' compatibility fixes for older apps are off".into(),
            detail: "The Turn off Application Compatibility Engine policy is set. Microsoft warns that older apps and installers may then fail, and some protections for them aren't applied.".into(),
            fix: remove_each(&[(format!(r"{POLICIES}\Windows\AppCompat"), "DisableEngine".into())]),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }

    let hvci = r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity";
    if is(hvci, "Enabled", 0) || is(r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard", "EnableVirtualizationBasedSecurity", 0) {
        out.push(Found {
            id: "memory-integrity",
            title: "Memory integrity is off".into(),
            detail: "Memory integrity stops malicious drivers reaching Windows' core. Some tuning tools turn it off for games. Windows Security turns it back on after checking your drivers are compatible, then asks for a restart.".into(),
            open: Some("windowsdefender://coreisolation"),
            ..Default::default()
        });
    }

    let zone: Vec<(String, String)> = [r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments"]
        .iter()
        .filter(|p| is(p, "SaveZoneInformation", 1))
        .map(|p| (p.to_string(), "SaveZoneInformation".to_string()))
        .collect();
    if !zone.is_empty() {
        out.push(Found {
            id: "zone-info",
            title: "Downloads aren't marked as coming from the internet".into(),
            detail: "SaveZoneInformation is 1, so files you download lose the mark SmartScreen and Office's Protected View look for, and open without their warnings.".into(),
            admin: zone.iter().any(|(p, _)| p.starts_with("HKLM")),
            fix: remove_each(&zone),
            ..Default::default()
        });
    }

    let mut smart = vec![];
    if is(&format!(r"{POLICIES}\Windows\System"), "EnableSmartScreen", 0) {
        smart.push((format!(r"{POLICIES}\Windows\System"), "EnableSmartScreen".to_string()));
        smart.push((format!(r"{POLICIES}\Windows\System"), "ShellSmartScreenLevel".to_string()));
    }
    if text(get(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer", "SmartScreenEnabled")).is_some_and(|t| t.trim().eq_ignore_ascii_case("off")) {
        smart.push((r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer".into(), "SmartScreenEnabled".into()));
    }
    for hive in ["HKLM", "HKCU"] {
        let p = format!(r"{hive}\SOFTWARE\Policies\Microsoft\Edge");
        if is(&p, "SmartScreenEnabled", 0) {
            smart.push((p, "SmartScreenEnabled".into()));
        }
    }
    if !smart.is_empty() {
        out.push(Found {
            id: "smartscreen",
            title: "SmartScreen is turned off".into(),
            detail: "SmartScreen warns before you run unrecognised apps and downloads, and blocks known malicious sites in Edge. Removing these values puts Windows' own setting back in charge."
                .into(),
            admin: smart.iter().any(|(p, _)| p.starts_with("HKLM")),
            fix: remove_each(&smart),
            ..Default::default()
        });
    }

    let sr = format!(r"{POLICIES}\Windows NT\SystemRestore");
    if is(&sr, "DisableSR", 1) || is(&sr, "DisableConfig", 1) {
        out.push(Found {
            id: "system-restore",
            title: "System Restore is turned off by policy".into(),
            detail: "No restore points are made, including the ones argus offers before a change. After this is removed, turn System Protection back on for drive C: in System Restore's settings."
                .into(),
            fix: remove_each(&[(sr.clone(), "DisableSR".into()), (sr, "DisableConfig".into())]),
            admin: true,
            ..Default::default()
        });
    }

    if is(&format!(r"{POLICIES}\WindowsStore"), "AutoDownload", 2) {
        out.push(Found {
            id: "store-updates",
            title: "Store apps don't update on their own".into(),
            detail: "The Store's automatic updates are off by policy, so apps such as Gaming Services, the Xbox app and App Installer (winget) stop getting fixes. If you turned this off on purpose, Ignore it.".into(),
            fix: remove_each(&[(format!(r"{POLICIES}\WindowsStore"), "AutoDownload".into())]),
            admin: true,
            ..Default::default()
        });
    }

    let svc = |name: &str| num(get(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"), "Start"));
    let xbox: Vec<&str> = ["XblAuthManager", "XblGameSave", "XboxNetApiSvc", "XboxGipSvc"].into_iter().filter(|s| svc(s) == Some(4)).collect();
    if !xbox.is_empty() {
        out.push(Found {
            id: "xbox-services",
            title: "Xbox services are disabled".into(),
            detail: format!(
                "{} disabled. Game Pass and Xbox sign-in, cloud saves, Xbox networking and Xbox controllers and accessories need them. Windows starts them only when needed.",
                xbox.join(", ")
            ),
            fix: services_fix(&xbox.iter().map(|s| (*s, "demand")).collect::<Vec<_>>()),
            admin: true,
            ..Default::default()
        });
    }

    let spynet = format!(r"{DEFENDER_POL}\Spynet");
    let rtp = format!(r"{DEFENDER_POL}\Real-Time Protection");
    let mut off = vec![];
    let mut values = vec![];
    for (p, n, v, what) in [
        (spynet.as_str(), "SpynetReporting", 0, "cloud protection"),
        (spynet.as_str(), "DisableBlockAtFirstSeen", 1, "Block at First Sight"),
        (rtp.as_str(), "DisableRealtimeMonitoring", 1, "real-time protection"),
        (DEFENDER_POL, "DisableAntiSpyware", 1, "Defender itself"),
    ] {
        if is(p, n, v) {
            off.push(what);
            values.push((p.to_string(), n.to_string()));
        }
    }
    if !off.is_empty() {
        let tamper = num(get(r"HKLM\SOFTWARE\Microsoft\Windows Defender\Features", "TamperProtection")) == Some(5);
        out.push(Found {
            id: "defender-policy",
            title: "Microsoft Defender protections are turned off by policy".into(),
            detail: format!(
                "Policies turn off {}.{} Removing them puts Defender's own settings back in charge.",
                off.join(", "),
                if tamper { " Tamper Protection is on, so Defender is ignoring most of them for now." } else { "" }
            ),
            fix: remove_each(&values),
            admin: true,
            ..Default::default()
        });
    }

    let desktop = r"HKCU\Control Panel\Desktop";
    if is(desktop, "AutoEndTasks", 1) {
        out.push(Found {
            id: "auto-end-tasks",
            title: "Apps are closed at shutdown without asking to save".into(),
            detail: "AutoEndTasks is 1, so when you shut down or restart, Windows closes apps that are still open without giving them a chance to save your work.".into(),
            fix: remove_each(&[(desktop.into(), "AutoEndTasks".into())]),
            ..Default::default()
        });
    }

    let prefetch = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    if is(prefetch, "EnablePrefetcher", 0) {
        out.push(Found {
            id: "prefetch",
            title: "Prefetch is off".into(),
            detail: "Prefetch remembers what Windows and your apps load, so they start faster next time. EnablePrefetcher is 0; Windows' default is 3.".into(),
            fix: format!("New-ItemProperty -LiteralPath {} -Name EnablePrefetcher -Value 3 -PropertyType DWord -Force | Out-Null\nWrite-Output 'EnablePrefetcher = 3'", ps_path(prefetch)),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }

    // Each with the start type Windows gives it; sensors only matter on a laptop or tablet.
    let mut wanted: Vec<(&str, &str, &str)> = vec![
        ("WSearch", "delayed-auto", "search in Start, Settings and File Explorer"),
        ("WerSvc", "demand", "error reporting"),
        ("WdiServiceHost", "demand", "troubleshooters"),
        ("WdiSystemHost", "demand", "troubleshooters"),
        ("PcaSvc", "delayed-auto", "help for older apps"),
    ];
    if battery {
        wanted.extend([
            ("SensorService", "demand", "screen rotation and auto-brightness"),
            ("SensrSvc", "demand", "screen rotation and auto-brightness"),
            ("SensorDataService", "demand", "screen rotation and auto-brightness"),
        ]);
    }
    let disabled: Vec<&(&str, &str, &str)> = wanted.iter().filter(|(n, _, _)| svc(n) == Some(4)).collect();
    if !disabled.is_empty() {
        let mut uses: Vec<&str> = disabled.iter().map(|d| d.2).collect();
        uses.dedup();
        out.push(Found {
            id: "services",
            title: "Windows services other tools turn off are disabled".into(),
            detail: format!("{} disabled, which {} need.", disabled.iter().map(|d| d.0).collect::<Vec<_>>().join(", "), uses.join(", ")),
            fix: services_fix(&disabled.iter().map(|d| (d.0, d.1)).collect::<Vec<_>>()),
            admin: true,
            ..Default::default()
        });
    }

    let wer: Vec<(String, String)> = [format!(r"{POLICIES}\Windows\Windows Error Reporting"), r"HKLM\SOFTWARE\Microsoft\Windows\Windows Error Reporting".to_string()]
        .into_iter()
        .filter(|p| is(p, "Disabled", 1))
        .map(|p| (p, "Disabled".to_string()))
        .collect();
    if !wer.is_empty() {
        out.push(Found {
            id: "error-reporting",
            title: "Windows Error Reporting is turned off".into(),
            detail: "Crash reports aren't collected, so app makers and Microsoft don't hear about the crashes you have and fixes take longer. If you turned this off on purpose, Ignore it.".into(),
            fix: remove_each(&wer),
            admin: true,
            ..Default::default()
        });
    }

    let blocked = blocked_hosts(hosts);
    if !blocked.is_empty() {
        out.push(Found {
            id: "hosts",
            title: "The hosts file blocks sites Windows needs".into(),
            detail: format!("It sends {} elsewhere, which can silently stop Windows Update, activation or Microsoft Defender working.", blocked.join(", ")),
            fix: hosts_fix(&blocked),
            admin: true,
            ..Default::default()
        });
    }

    let mut locks = vec![];
    for hive in ["HKCU", "HKLM"] {
        let system = format!(r"{hive}\Software\Microsoft\Windows\CurrentVersion\Policies\System");
        let explorer = format!(r"{hive}\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer");
        let cmd = format!(r"{hive}\Software\Policies\Microsoft\Windows\System");
        for (p, n, what) in [
            (&system, "DisableTaskMgr", "Task Manager"),
            (&system, "DisableRegistryTools", "Registry Editor"),
            (&cmd, "DisableCMD", "Command Prompt"),
            (&explorer, "NoRun", "the Run box"),
            (&explorer, "NoControlPanel", "Control Panel and Settings"),
            (&explorer, "NoFolderOptions", "Folder Options"),
            (&explorer, "NoViewContextMenu", "right-click menus"),
        ] {
            if num(get(p, n)).is_some_and(|v| v >= 1) {
                locks.push((p.clone(), n.to_string(), what));
            }
        }
    }
    if !locks.is_empty() {
        let mut whats: Vec<&str> = locks.iter().map(|l| l.2).collect();
        whats.dedup();
        out.push(Found {
            id: "lockdown",
            title: "Parts of Windows are blocked by policy".into(),
            detail: format!("{} blocked. Adware and some tools set these to stop you undoing them; a school, work or parental-control setup can too.", whats.join(", ")),
            admin: locks.iter().any(|l| l.0.starts_with("HKLM")),
            fix: remove_each(&locks.iter().map(|l| (l.0.clone(), l.1.clone())).collect::<Vec<_>>()),
            when: Some("Takes effect after Explorer restarts or you sign in again."),
            ..Default::default()
        });
    }

    let fw = r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
    let fw_pol = format!(r"{POLICIES}\WindowsFirewall");
    let profiles: Vec<&str> = [("DomainProfile", "work domain"), ("StandardProfile", "private"), ("PublicProfile", "public")]
        .into_iter()
        .filter(|(p, _)| is(&format!(r"{fw}\{p}"), "EnableFirewall", 0) || is(&format!(r"{fw_pol}\{p}"), "EnableFirewall", 0))
        .map(|(_, w)| w)
        .collect();
    if !profiles.is_empty() {
        let pol: Vec<(String, String)> = ["DomainProfile", "StandardProfile", "PublicProfile"].iter().map(|p| (format!(r"{fw_pol}\{p}"), "EnableFirewall".to_string())).collect();
        out.push(Found {
            id: "firewall",
            title: "Windows Firewall is off".into(),
            detail: format!("It's off for {} networks. Ignore this if another firewall, say from your antivirus, is protecting the PC.", profiles.join(", ")),
            fix: format!("{}\nSet-NetFirewallProfile -Profile Domain, Private, Public -Enabled True\nWrite-Output 'Windows Firewall: on'", remove_each(&pol)),
            admin: true,
            ..Default::default()
        });
    }
    out
}

const IFEO: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";

/// Programs with a Debugger set under Image File Execution Options, with what it is.
fn debuggers() -> Vec<(String, String)> {
    let mut out = vec![];
    for root in [IFEO.to_string(), IFEO.replace(r"SOFTWARE\", r"SOFTWARE\WOW6432Node\")] {
        let Some(k) = checks::open_key(&root) else { continue };
        for exe in k.enum_keys().flatten() {
            if let Ok(d) = k.open_subkey(&exe).and_then(|s| s.get_value::<String, _>("Debugger")) {
                if !d.trim().is_empty() {
                    out.push((exe, d));
                }
            }
        }
    }
    out
}

/// Windows' security, update and system programs, which nothing ordinary has reason to redirect.
const GUARDED: &[&str] = &[
    "msmpeng.exe",
    "mpcmdrun.exe",
    "msseces.exe",
    "smartscreen.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "securityhealthhost.exe",
    "wuauclt.exe",
    "usoclient.exe",
    "musnotification.exe",
    "musnotificationux.exe",
    "mrt.exe",
    "compattelrunner.exe",
    "devicecensus.exe",
    "explorer.exe",
    "regedit.exe",
    "cmd.exe",
    "powershell.exe",
    "mmc.exe",
    "msconfig.exe",
    "rstrui.exe",
    "sethc.exe",
    "utilman.exe",
];

/// Whether a Debugger entry is one to flag: it blocks or replaces one of Windows' own programs, runs taskkill, or
/// points at nothing. Process Explorer and System Informer replacing Task Manager, and real debuggers, are left alone.
fn debugger_found(exe: &str, debugger: &str, exists: impl Fn(&str) -> bool) -> Option<Found> {
    let d = debugger.trim();
    let program = if let Some(rest) = d.strip_prefix('"') { rest.split('"').next().unwrap_or("") } else { d.split_whitespace().next().unwrap_or("") };
    let expanded = expand(program);
    let name = std::path::Path::new(&expanded).file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let exe_l = exe.to_ascii_lowercase();
    let known_tool = ["procexp.exe", "procexp64.exe", "procexp64a.exe", "systeminformer.exe", "processhacker.exe", "vsjitdebugger.exe", "windbg.exe", "windbgx.exe"].contains(&name.as_str());
    let kills = name == "taskkill.exe" || name == "taskkill";
    let missing = expanded.contains('\\') && !exists(&expanded);
    let guarded = GUARDED.contains(&exe_l.as_str()) || (exe_l == "taskmgr.exe" && !known_tool);
    if known_tool && !kills && !missing {
        return None;
    }
    if !(kills || missing || guarded) {
        return None;
    }
    let why = if kills {
        "which closes it as soon as it starts, so it never runs".to_string()
    } else if missing {
        format!("and {program} doesn't exist, so it never runs")
    } else {
        format!("so {program} runs instead")
    };
    Some(Found {
        id: "debugger",
        key: exe_l.clone(),
        title: format!("{exe} is blocked or redirected"),
        detail: format!(
            "Image File Execution Options sets a debugger for {exe}, {why}. Tools use this to block programs, and malware to hide; MITRE lists it as an attack technique. Removing it lets {exe} run normally again."
        ),
        fix: format!(
            "Remove-ItemProperty -LiteralPath {} -Name Debugger -ErrorAction SilentlyContinue\nRemove-ItemProperty -LiteralPath {} -Name Debugger -ErrorAction SilentlyContinue\nWrite-Output {}",
            ps_path(&format!(r"{IFEO}\{exe}")),
            ps_path(&format!(r"{}\{exe}", IFEO.replace(r"SOFTWARE\", r"SOFTWARE\WOW6432Node\"))),
            q(&format!("{exe}: debugger removed"))
        ),
        admin: true,
        ..Default::default()
    })
}

fn expand(p: &str) -> String {
    let mut out = p.to_string();
    for var in ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "SystemDrive"] {
        if let Ok(v) = std::env::var(var) {
            let pat = format!("%{var}%");
            if let Some(i) = out.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
                out.replace_range(i..i + pat.len(), &v);
            }
        }
    }
    out
}

/// A service's program path up to `.exe` when it has a space and no quotes: Windows then tries each
/// space as the end of the path, so `C:\Program Files\A B\x.exe` first tries `C:\Program.exe`.
pub fn unquoted(image: &str) -> Option<&str> {
    let image = image.trim();
    if image.starts_with('"') {
        return None;
    }
    let end = image.to_ascii_lowercase().find(".exe")? + 4;
    let exe = &image[..end];
    exe.contains(' ').then_some(exe)
}

/// The paths Windows would try before the real one.
pub fn candidates(exe: &str) -> Vec<String> {
    exe.match_indices(' ').map(|(i, _)| format!("{}.exe", &exe[..i])).collect()
}

/// Services run by Windows as programs (not drivers) with such a path.
fn unquoted_services() -> Vec<(String, String)> {
    let Some(root) = checks::open_key(r"HKLM\SYSTEM\CurrentControlSet\Services") else { return vec![] };
    let mut out = vec![];
    for name in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey(&name) else { continue };
        // 0x10 and 0x20: a service in its own process or a shared one; drivers are loaded by the kernel, not from this path.
        let Ok(kind) = k.get_value::<u32, _>("Type") else { continue };
        if kind & 0x30 == 0 {
            continue;
        }
        let Ok(image) = k.get_value::<String, _>("ImagePath") else { continue };
        if let Some(exe) = unquoted(&image) {
            out.push((name, exe.to_string()));
        }
    }
    out
}

fn unquoted_found(name: &str, exe: &str, exists: impl Fn(&str) -> bool) -> Found {
    let taken: Vec<String> = candidates(exe).into_iter().filter(|c| exists(c)).collect();
    let detail = if taken.is_empty() {
        let all = candidates(exe);
        let places = match all.len() {
            1 => all[0].clone(),
            n => format!("{} or {} other place{} along the path", all[0], n - 1, if n == 2 { "" } else { "s" }),
        };
        format!(
            "{exe} has spaces but no quotes, so Windows would run a program at {places} instead, if one were put there. Windows' usual folder permissions stop ordinary accounts doing that, so it's a flaw for the app's maker to fix: update or reinstall the app."
        )
    } else {
        format!("{exe} has spaces but no quotes, and a program is already at {}, which Windows runs instead when the service starts. Check what that file is.", taken.join(" and "))
    };
    Found { id: "unquoted", key: name.to_ascii_lowercase(), title: format!("The {name} service's path isn't quoted"), detail, admin: true, ..Default::default() }
}

pub fn found(r: &Reading) -> Vec<Found> {
    let mut out = vec![];
    // Bits 0 and 1 turn off the Spectre variant 2 and Meltdown protections; Microsoft's other documented values leave them clear.
    if let Some(n) = r.spectre_override.filter(|n| n & 3 != 0) {
        out.push(Found {
            id: "spectre",
            title: "CPU security protections are turned off".into(),
            detail: format!("FeatureSettingsOverride is {n}, which turns off Windows' protection against Spectre and Meltdown, CPU flaws that let a program or a web page read other programs' memory. Any speed gain on recent CPUs is small."),
            fix: remove(MEMORY, &["FeatureSettingsOverride", "FeatureSettingsOverrideMask"]),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    if r.global_timer == Some(1) {
        out.push(Found {
            id: "global-timer",
            title: "The system-wide timer setting is on".into(),
            detail: "GlobalTimerResolutionRequests brings back the old behaviour where one app asking for a finer timer keeps the whole PC at it. Microsoft says finer timers stop the CPU saving power; since 2020 Windows gives each app its own.".into(),
            fix: remove(KERNEL, &["GlobalTimerResolutionRequests"]),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    if r.sysmain_start == Some(4) {
        out.push(Found {
            id: "sysmain",
            title: "SysMain is disabled".into(),
            detail: "SysMain keeps the apps you use often ready in memory so they open faster. Microsoft advises against disabling it, and tests find no speed gain from doing so.".into(),
            fix: "Set-Service -Name SysMain -StartupType Automatic\nStart-Service -Name SysMain\nWrite-Output 'SysMain: automatic and running'".into(),
            admin: true,
            when: None,
            ..Default::default()
        });
    }
    if r.battery && r.min_cpu_dc == Some(100) {
        out.push(Found {
            id: "min-cpu",
            title: "The CPU never slows down on battery".into(),
            detail: "The power plan's minimum processor state on battery is 100%, so the CPU stays at full speed even when idle, costing battery and heat. Windows' plans use 5%.".into(),
            fix: format!(
                "powercfg /setdcvalueindex SCHEME_CURRENT {} {} 5\nif ($LASTEXITCODE) {{ throw \"powercfg stopped with exit code $LASTEXITCODE\" }}\npowercfg /setactive SCHEME_CURRENT\nWrite-Output 'Minimum processor state on battery: 5%'",
                MIN_CPU.subgroup, MIN_CPU.setting
            ),
            admin: false,
            when: None,
            ..Default::default()
        });
    }
    let ultimate = r.scheme.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(ULTIMATE)) || r.scheme_name.contains("Ultimate Performance");
    if r.battery && ultimate {
        out.push(Found {
            id: "ultimate",
            title: "Ultimate Performance is the power plan on a PC with a battery".into(),
            detail:
                "Microsoft made this plan for workstations; it keeps the hardware from saving power, which drains a battery and adds heat. Balanced still gives full speed when something needs it."
                    .into(),
            fix: format!("powercfg /setactive {BALANCED}\nif ($LASTEXITCODE) {{ throw \"powercfg stopped with exit code $LASTEXITCODE\" }}\nWrite-Output 'Power plan: Balanced'"),
            admin: false,
            when: None,
            ..Default::default()
        });
    }
    // Windows' default is 100 input events; lower values can drop clicks and key presses.
    let low = |v: Option<u64>| v.filter(|n| *n < 100);
    if let Some(n) = low(r.mouse_queue) {
        out.push(Found {
            id: "mouse-queue",
            title: "The mouse input buffer is smaller than Windows' default".into(),
            detail: format!("MouseDataQueueSize is {n}, below Windows' 100. Microsoft only documents raising it; set low, clicks and movement can be lost."),
            fix: remove(r"HKLM\SYSTEM\CurrentControlSet\Services\mouclass\Parameters", &["MouseDataQueueSize"]),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    if let Some(n) = low(r.keyboard_queue) {
        out.push(Found {
            id: "keyboard-queue",
            title: "The keyboard input buffer is smaller than Windows' default".into(),
            detail: format!("KeyboardDataQueueSize is {n}, below Windows' 100. Microsoft only documents raising it; set low, key presses can be lost."),
            fix: set(r"HKLM\SYSTEM\CurrentControlSet\Services\kbdclass\Parameters", "KeyboardDataQueueSize", 100),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    if r.responsiveness == Some(100) {
        out.push(Found {
            id: "responsiveness",
            title: "Multimedia scheduling is turned off".into(),
            detail: "SystemResponsiveness is 100, which Microsoft documents as turning off the scheduler that keeps audio and video smooth while the PC is busy. Lower values than Windows' 20 make no difference, as Windows treats them as 20.".into(),
            fix: set(SYSTEM_PROFILE, "SystemResponsiveness", 20),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    if r.pua_policy == Some(0) || (r.pua_policy.is_none() && matches!(r.pua, Some(0 | 2))) {
        out.push(Found {
            id: "pua",
            title: "Potentially unwanted app blocking is off".into(),
            detail: "Microsoft Defender isn't blocking adware, bundled toolbars and similar unwanted apps, which it does on a new Windows. Only matters if Defender is your antivirus.".into(),
            fix: format!(
                "{}\nSet-MpPreference -PUAProtection Enabled\nif ((Get-MpPreference).PUAProtection -ne 1) {{ throw 'Microsoft Defender did not keep the change. It needs to be the active antivirus.' }}\nWrite-Output 'Potentially unwanted app blocking: on'",
                remove(DEFENDER_POLICY, &["PUAProtection"])
            ),
            admin: true,
            when: None,
            ..Default::default()
        });
    }
    if r.sehop_off == Some(1) {
        out.push(Found {
            id: "sehop",
            title: "Exception chain validation (SEHOP) is off".into(),
            detail: "SEHOP stops a kind of attack on 32-bit programs and is on by default in Windows 11. DisableExceptionChainValidation turns it off.".into(),
            fix: remove(KERNEL, &["DisableExceptionChainValidation"]),
            admin: true,
            when: Some(RESTART),
            ..Default::default()
        });
    }
    out
}

/// Boot options Microsoft documents as for debugging only, which guides set to change the PC's timer.
pub const BOOT_OPTIONS: [&str; 4] = ["useplatformclock", "useplatformtick", "disabledynamictick", "tscsyncpolicy"];

/// Reading boot options needs admin, so checking and removing them is one script the user runs.
pub fn boot_script() -> String {
    let names = BOOT_OPTIONS.iter().map(|n| q(n)).collect::<Vec<_>>().join(", ");
    format!(
        "$out = bcdedit /enum '{{current}}'\nif ($LASTEXITCODE) {{ throw \"bcdedit stopped with exit code $LASTEXITCODE\" }}\n$found = @(foreach ($n in @({names})) {{ if ($out | Select-String -Pattern \"^$n\\s\" -Quiet) {{ $n }} }})\nif (-not $found) {{ Write-Output 'None of the debugging-only timer options are set.' }}\nforeach ($n in $found) {{\n    bcdedit /deletevalue '{{current}}' $n | Out-Null\n    if ($LASTEXITCODE) {{ throw \"bcdedit couldn't remove ${{n}}: exit code $LASTEXITCODE\" }}\n    Write-Output \"Removed $n; takes effect after a restart.\"\n}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    type Reg = std::collections::HashMap<(String, String), RegVal>;

    fn reg(values: &[(&str, &str, RegVal)]) -> Reg {
        values.iter().map(|(p, n, v)| ((p.to_ascii_lowercase(), n.to_ascii_lowercase()), v.clone())).collect()
    }

    fn more_ids(r: &Reg, hosts: &str, battery: bool) -> Vec<&'static str> {
        more(&|p: &str, n: &str| r.get(&(p.to_ascii_lowercase(), n.to_ascii_lowercase())).cloned(), hosts, battery).iter().map(|f| f.id).collect()
    }

    fn all_more(r: &Reg, hosts: &str) -> Vec<Found> {
        more(&|p: &str, n: &str| r.get(&(p.to_ascii_lowercase(), n.to_ascii_lowercase())).cloned(), hosts, true)
    }

    const DOCKER_HOSTS: &str = "# Added by Docker Desktop\r\n192.168.1.5 host.docker.internal\r\n127.0.0.1 kubernetes.docker.internal\r\n# End of section\r\n";

    #[test]
    fn a_clean_pc_finds_nothing_more() {
        // Values set to their harmless state, as this PC has some: 0 means not blocked.
        let r = reg(&[
            (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\System", "DisableTaskMgr", RegVal::Int(0)),
            (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer", "NoClose", RegVal::Int(0)),
            (r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard", "EnableVirtualizationBasedSecurity", RegVal::Int(1)),
            (r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", "ScanWithAntiVirus", RegVal::Int(3)),
            (r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\PublicProfile", "EnableFirewall", RegVal::Int(1)),
            (r"HKLM\SYSTEM\CurrentControlSet\Services\WSearch", "Start", RegVal::Int(2)),
            (r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters", "EnablePrefetcher", RegVal::Int(3)),
        ]);
        assert!(more_ids(&r, DOCKER_HOSTS, true).is_empty(), "{:?}", more_ids(&r, DOCKER_HOSTS, true));
    }

    #[test]
    fn each_leftover_is_found() {
        let p = r"HKLM\SOFTWARE\Policies\Microsoft";
        type Case<'a> = (Vec<(String, &'a str, RegVal)>, &'a str);
        let cases: Vec<Case> = vec![
            (vec![(format!(r"{p}\Windows\AppCompat"), "DisableEngine", RegVal::Int(1))], "appcompat"),
            (vec![(r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity".into(), "Enabled", RegVal::Int(0))], "memory-integrity"),
            (vec![(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments".into(), "SaveZoneInformation", RegVal::Int(1))], "zone-info"),
            (vec![(format!(r"{p}\Windows\System"), "EnableSmartScreen", RegVal::Int(0))], "smartscreen"),
            (vec![(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer".into(), "SmartScreenEnabled", RegVal::Text("Off".into()))], "smartscreen"),
            (vec![(format!(r"{p}\Windows NT\SystemRestore"), "DisableSR", RegVal::Int(1))], "system-restore"),
            (vec![(format!(r"{p}\WindowsStore"), "AutoDownload", RegVal::Int(2))], "store-updates"),
            (vec![(r"HKLM\SYSTEM\CurrentControlSet\Services\XboxGipSvc".into(), "Start", RegVal::Int(4))], "xbox-services"),
            (vec![(format!(r"{p}\Windows Defender\Spynet"), "SpynetReporting", RegVal::Int(0))], "defender-policy"),
            (vec![(r"HKCU\Control Panel\Desktop".into(), "AutoEndTasks", RegVal::Text("1".into()))], "auto-end-tasks"),
            (vec![(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters".into(), "EnablePrefetcher", RegVal::Int(0))], "prefetch"),
            (vec![(r"HKLM\SYSTEM\CurrentControlSet\Services\WSearch".into(), "Start", RegVal::Int(4))], "services"),
            (vec![(format!(r"{p}\Windows\Windows Error Reporting"), "Disabled", RegVal::Int(1))], "error-reporting"),
            (vec![(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\System".into(), "DisableTaskMgr", RegVal::Int(1))], "lockdown"),
            (vec![(r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\StandardProfile".into(), "EnableFirewall", RegVal::Int(0))], "firewall"),
        ];
        for (values, id) in cases {
            let r: Reg = values.iter().map(|(p, n, v)| ((p.to_ascii_lowercase(), n.to_ascii_lowercase()), v.clone())).collect();
            assert_eq!(more_ids(&r, "", true), [id], "{values:?}");
        }
        let sensors = reg(&[(r"HKLM\SYSTEM\CurrentControlSet\Services\SensorService", "Start", RegVal::Int(4))]);
        assert!(more_ids(&sensors, "", false).is_empty(), "sensors only matter with a battery");
        assert_eq!(more_ids(&sensors, "", true), ["services"]);
    }

    #[test]
    fn the_hosts_file_is_read_by_domain() {
        let hosts =
            "0.0.0.0 fe2.update.microsoft.com  # block updates\n127.0.0.1 wdcp.microsoft.com. other.example\n# 0.0.0.0 windowsupdate.com\n0.0.0.0 notwindowsupdate.com v10.events.data.microsoft.com\n";
        assert_eq!(blocked_hosts(hosts), ["fe2.update.microsoft.com", "wdcp.microsoft.com"]);
        assert!(blocked_hosts(DOCKER_HOSTS).is_empty());
        assert_eq!(more_ids(&Reg::new(), hosts, true), ["hosts"]);
    }

    #[test]
    fn the_hosts_fix_removes_only_those_lines_and_keeps_a_copy() {
        let dir = std::env::temp_dir().join(format!("argus-hosts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("hosts");
        std::fs::write(&f, "# comment\r\n192.168.1.5 host.docker.internal\r\n0.0.0.0 fe2.update.microsoft.com # blocked\r\n127.0.0.1 localhost\r\n").unwrap();
        let script = hosts_fix(&blocked_hosts(&std::fs::read_to_string(&f).unwrap()))
            .replace("Join-Path $env:SystemRoot 'System32\\drivers\\etc\\hosts'", &q(&f.display().to_string()))
            .replace("ipconfig /flushdns | Out-Null\n", "");
        let text = crate::fix::run_wrapped(&script);
        assert!(text.starts_with("OK"), "{text}\n{script}");
        let now = std::fs::read_to_string(&f).unwrap();
        assert!(!now.contains("update.microsoft.com") && now.contains("host.docker.internal") && now.contains("localhost") && now.contains("# comment"), "{now}");
        assert!(std::fs::read_to_string(dir.join("hosts.argus-bak")).unwrap().contains("update.microsoft.com"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debuggers_flag_blocks_and_redirects_but_not_real_tools() {
        let yes = |_: &str| true;
        assert!(debugger_found("MsMpEng.exe", "taskkill.exe", yes).is_some());
        assert!(debugger_found("CompatTelRunner.exe", r"%windir%\System32\taskkill.exe", yes).is_some());
        assert!(debugger_found("game.exe", r"C:\gone\nothing.exe", |_| false).is_some(), "points at nothing");
        assert!(debugger_found("sethc.exe", r"C:\Windows\System32\cmd.exe", yes).is_some(), "Windows' own program replaced");
        assert!(debugger_found("taskmgr.exe", r#""C:\Tools\procexp64.exe""#, yes).is_none(), "Process Explorer replacing Task Manager");
        assert!(debugger_found("taskmgr.exe", r"C:\Tools\SystemInformer.exe", yes).is_none());
        assert!(debugger_found("myapp.exe", r#""C:\Windows\System32\vsjitdebugger.exe""#, yes).is_none());
        assert!(debugger_found("myapp.exe", r"C:\Tools\dbg.exe -p", yes).is_none(), "a real debugger for an ordinary app");
        let f = debugger_found("MsMpEng.exe", "taskkill.exe", yes).unwrap();
        assert_eq!(f.ignore_key(), "debugger:msmpeng.exe");
    }

    #[test]
    fn more_fixes_are_valid_powershell() {
        let p = r"HKLM\SOFTWARE\Policies\Microsoft";
        let r = reg(&[
            (&format!(r"{p}\Windows\AppCompat"), "DisableEngine", RegVal::Int(1)),
            (r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Attachments", "SaveZoneInformation", RegVal::Int(1)),
            (&format!(r"{p}\Windows\System"), "EnableSmartScreen", RegVal::Int(0)),
            (&format!(r"{p}\Windows NT\SystemRestore"), "DisableConfig", RegVal::Int(1)),
            (&format!(r"{p}\WindowsStore"), "AutoDownload", RegVal::Int(2)),
            (r"HKLM\SYSTEM\CurrentControlSet\Services\XblAuthManager", "Start", RegVal::Int(4)),
            (&format!(r"{p}\Windows Defender\Real-Time Protection"), "DisableRealtimeMonitoring", RegVal::Int(1)),
            (r"HKCU\Control Panel\Desktop", "AutoEndTasks", RegVal::Text("1".into())),
            (r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters", "EnablePrefetcher", RegVal::Int(0)),
            (r"HKLM\SYSTEM\CurrentControlSet\Services\PcaSvc", "Start", RegVal::Int(4)),
            (&format!(r"{p}\Windows\Windows Error Reporting"), "Disabled", RegVal::Int(1)),
            (r"HKCU\Software\Policies\Microsoft\Windows\System", "DisableCMD", RegVal::Int(2)),
            (&format!(r"{p}\WindowsFirewall\PublicProfile"), "EnableFirewall", RegVal::Int(0)),
        ]);
        let mut scripts: Vec<String> = all_more(&r, "0.0.0.0 update.microsoft.com\n").into_iter().filter(|f| f.open.is_none()).map(|f| f.fix).collect();
        assert_eq!(scripts.len(), 14, "each one, plus the hosts file");
        scripts.push(debugger_found("MsMpEng.exe", "taskkill.exe", |_| true).unwrap().fix);
        for s in scripts {
            let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", q(&s));
            let text = crate::fix::run_wrapped(&check);
            assert!(text.starts_with("OK"), "{text}\n{s}");
        }
    }

    #[test]
    fn only_unquoted_paths_with_spaces_before_the_exe_count() {
        assert_eq!(unquoted(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\Upc.exe"), Some(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\Upc.exe"));
        assert_eq!(unquoted(r#""C:\Program Files\A\b.exe" -x"#), None);
        assert_eq!(unquoted(r"C:\Windows\system32\svchost.exe -k netsvcs -p"), None, "spaces only in the arguments");
        assert_eq!(unquoted(r"C:\Tools\a.EXE /run now"), None);
        assert_eq!(unquoted(r"\SystemRoot\System32\drivers\x.sys"), None);
        assert_eq!(candidates(r"C:\Program Files\A B\x.exe"), [r"C:\Program.exe", r"C:\Program Files\A.exe"]);
        let f = unquoted_found("Svc", r"C:\Program Files\A B\x.exe", |_| false);
        assert!(f.detail.contains(r"C:\Program.exe or 1 other place along the path") && f.fix.is_empty(), "{}", f.detail);
        let f = unquoted_found("Svc", r"C:\Program Files\A B\x.exe", |p| p == r"C:\Program.exe");
        assert!(f.detail.contains(r"already at C:\Program.exe"), "{}", f.detail);
    }

    fn clean() -> Reading {
        Reading {
            spectre_override: None,
            global_timer: None,
            sysmain_start: Some(2),
            battery: true,
            min_cpu_dc: Some(5),
            scheme: Some(BALANCED.into()),
            scheme_name: String::new(),
            mouse_queue: None,
            keyboard_queue: Some(100),
            responsiveness: Some(20),
            pua: Some(1),
            pua_policy: None,
            sehop_off: None,
        }
    }

    fn ids(r: &Reading) -> Vec<&'static str> {
        found(r).iter().map(|f| f.id).collect()
    }

    #[test]
    fn windows_defaults_find_nothing() {
        assert!(ids(&clean()).is_empty());
        // Microsoft's documented values that keep the protections on.
        for n in [0, 8, 64, 72, 8264, 0x800000, 0x802048, 16777280, 67108928] {
            assert!(ids(&Reading { spectre_override: Some(n), ..clean() }).is_empty(), "{n}");
        }
        assert!(ids(&Reading { responsiveness: Some(0), ..clean() }).is_empty(), "Windows treats it as 20");
        assert!(ids(&Reading { pua: None, ..clean() }).is_empty(), "not set means Windows' default");
    }

    #[test]
    fn each_harmful_value_is_found() {
        let cases: [(Reading, &str); 11] = [
            (Reading { spectre_override: Some(3), ..clean() }, "spectre"),
            (Reading { spectre_override: Some(1), ..clean() }, "spectre"),
            (Reading { global_timer: Some(1), ..clean() }, "global-timer"),
            (Reading { sysmain_start: Some(4), ..clean() }, "sysmain"),
            (Reading { min_cpu_dc: Some(100), ..clean() }, "min-cpu"),
            (Reading { scheme: Some("some-copy".into()), scheme_name: "@%SystemRoot%\\system32\\powrprof.dll,-18,Ultimate Performance".into(), ..clean() }, "ultimate"),
            (Reading { mouse_queue: Some(20), ..clean() }, "mouse-queue"),
            (Reading { keyboard_queue: Some(16), ..clean() }, "keyboard-queue"),
            (Reading { responsiveness: Some(100), ..clean() }, "responsiveness"),
            (Reading { pua: Some(0), ..clean() }, "pua"),
            (Reading { sehop_off: Some(1), ..clean() }, "sehop"),
        ];
        for (r, id) in cases {
            assert_eq!(ids(&r), [id]);
        }
        assert!(ids(&Reading { battery: false, min_cpu_dc: Some(100), scheme: Some(ULTIMATE.into()), ..clean() }).is_empty(), "a desktop may run these on purpose");
        assert_eq!(ids(&Reading { pua: Some(1), pua_policy: Some(0), ..clean() }), ["pua"]);
    }

    #[test]
    fn fixes_are_valid_powershell() {
        let all = Reading {
            spectre_override: Some(3),
            global_timer: Some(1),
            sysmain_start: Some(4),
            min_cpu_dc: Some(100),
            scheme: Some(ULTIMATE.into()),
            mouse_queue: Some(1),
            keyboard_queue: Some(1),
            responsiveness: Some(100),
            pua: Some(0),
            sehop_off: Some(1),
            ..clean()
        };
        let mut scripts: Vec<String> = found(&all).into_iter().map(|f| f.fix).collect();
        scripts.push(boot_script());
        for s in scripts {
            let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", q(&s));
            let text = crate::fix::run_wrapped(&check);
            assert!(text.starts_with("OK"), "{text}\n{s}");
        }
    }

    #[test]
    fn reading_this_pc_works() {
        let _ = scan();
    }
}
