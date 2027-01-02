//! Settings that tuning tools and guides often change, which make Windows slower, less safe or use more power,
//! with a fix that puts back Windows' default. Each is read without admin, except the boot options.
use crate::checks::{self, RegVal};
use crate::fix::q;
use crate::optimize::{self, Power};

pub struct Found {
    pub id: &'static str,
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
    names.iter().map(|n| format!("Remove-ItemProperty -LiteralPath {} -Name {} -ErrorAction SilentlyContinue\nWrite-Output {}", ps(path), q(n), q(&format!("{n}: removed")))).collect::<Vec<_>>().join("\n")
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

pub fn scan() -> Vec<Found> {
    let mut out = found(&read());
    out.extend(unquoted_services().into_iter().map(|(name, path)| unquoted_found(&name, &path, |p| std::path::Path::new(p).exists())));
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
    Found { id: "unquoted", title: format!("The {name} service's path isn't quoted"), detail, fix: String::new(), admin: true, when: None }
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
        });
    }
    let ultimate = r.scheme.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(ULTIMATE)) || r.scheme_name.contains("Ultimate Performance");
    if r.battery && ultimate {
        out.push(Found {
            id: "ultimate",
            title: "Ultimate Performance is the power plan on a PC with a battery".into(),
            detail: "Microsoft made this plan for workstations; it keeps the hardware from saving power, which drains a battery and adds heat. Balanced still gives full speed when something needs it.".into(),
            fix: format!("powercfg /setactive {BALANCED}\nif ($LASTEXITCODE) {{ throw \"powercfg stopped with exit code $LASTEXITCODE\" }}\nWrite-Output 'Power plan: Balanced'"),
            admin: false,
            when: None,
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
