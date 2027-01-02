use crate::checks::{run_key, startup_folder};
use crate::config::{self, Check, Expected, Kind};
use crate::state::{self, CheckResult};
use crate::time::Time;

#[derive(Clone, Debug)]
pub enum Action {
    Script { script: String, admin: bool },
    Open { target: String },
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub summary: String,
    pub action: Action,
}

pub(crate) fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The hive's short name in capitals and the rest of the path, however the hive was written
/// (`HKEY_CURRENT_USER\`, `hkcu:\`, `HKCU\`); PowerShell only has drives for the short names.
fn split_hive(reg: &str) -> (String, String) {
    let p = reg.replace(":\\", "\\");
    let (hive, rest) = p.split_once('\\').unwrap_or((&p, ""));
    let hive = match hive.to_ascii_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" => "HKLM".to_string(),
        "HKEY_CURRENT_USER" => "HKCU".to_string(),
        "HKEY_USERS" => "HKU".to_string(),
        h => h.to_string(),
    };
    (hive, rest.to_string())
}

fn ps_path(reg: &str) -> String {
    let (hive, rest) = split_hive(reg);
    format!("{hive}:\\{rest}")
}

/// Whether changing a registry path needs admin: all of HKLM, and the Policies branch of HKCU, which
/// Windows lets an account read but not change.
pub fn reg_needs_admin(path: &str) -> bool {
    let (hive, rest) = split_hive(path);
    // HKU is other accounts' settings, such as the sign-in screen's under .DEFAULT.
    hive == "HKLM" || hive == "HKU" || (hive == "HKCU" && rest.to_ascii_uppercase().starts_with(r"SOFTWARE\POLICIES"))
}

/// Removes Store apps for every account and from the default apps new accounts get. Needs admin.
pub fn remove_store_apps_script(names: &[String]) -> String {
    let names = names.iter().map(|n| q(n)).collect::<Vec<_>>().join(", ");
    format!(
        // Each app on its own, and the default-apps step apart from the removal, so one refusal doesn't undo the report of the rest.
        "$failed = @()\nforeach ($n in @({names})) {{\n    try {{\n        Get-AppxPackage -AllUsers -Name $n | Remove-AppxPackage -AllUsers\n    }} catch {{\n        $failed += \"${{n}}: $($_.Exception.Message)\"\n        continue\n    }}\n    try {{\n        Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers | Out-Null\n        \"removed $n\"\n    }} catch {{\n        \"removed $n, but not from the default apps for new accounts: $($_.Exception.Message)\"\n    }}\n}}\nif ($failed) {{ throw ('not removed: ' + ($failed -join '; ')) }}"
    )
}

/// Check ids can hold a full path (leftover-C:\\Users\\...), which isn't a valid file name.
fn file_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect()
}

fn disable_approved(approved: &str, name: &str) -> String {
    format!(
        "$path = {p}\nif (-not (Test-Path -LiteralPath $path)) {{ New-Item -Path $path -Force | Out-Null }}\n# 03 = disabled (same as switching it off in Task Manager > Startup apps)\nNew-ItemProperty -LiteralPath $path -Name {n} -Value ([byte[]](3,0,0,0,0,0,0,0,0,0,0,0)) -PropertyType Binary -Force | Out-Null",
        p = q(&ps_path(approved)),
        n = q(name)
    )
}

pub fn plan(check: &Check, result: &CheckResult) -> Option<Plan> {
    if let Some(custom) = check.fix.as_ref().filter(|f| !f.trim().is_empty()) {
        if custom.trim().eq_ignore_ascii_case("none") {
            return None;
        }
        return Some(Plan { summary: "Runs the fix script written for this check.".into(), action: Action::Script { script: custom.clone(), admin: check.fix_admin.unwrap_or(true) } });
    }
    let script = |s: String, admin: bool| Action::Script { script: s, admin: check.fix_admin.unwrap_or(admin) };
    let p = match &check.kind {
        Kind::Registry { path, value, expected } => {
            let (val, ty) = match expected {
                Expected::Int(i) => (i.to_string(), "DWord"),
                Expected::Bool(b) => ((*b as i32).to_string(), "DWord"),
                Expected::Text(t) => (q(t), "String"),
            };
            Plan {
                summary: format!("Sets {value} back to {expected}."),
                action: script(
                    format!(
                        "$path = {p}\nif (-not (Test-Path -LiteralPath $path)) {{ New-Item -Path $path -Force | Out-Null }}\nNew-ItemProperty -LiteralPath $path -Name {n} -Value {val} -PropertyType {ty} -Force | Out-Null",
                        p = q(&ps_path(path)),
                        n = q(value)
                    ),
                    reg_needs_admin(path),
                ),
            }
        }
        Kind::RegistryBitsOff { path, value, mask } => Plan {
            summary: format!("Turns bit {mask} of {value} off again, keeping its other bits as they are."),
            action: script(
                format!(
                    "$path = {p}\n$now = (Get-ItemProperty -LiteralPath $path -Name {n} -ErrorAction Stop).{n2}\n$new = ([int]\"$now\") -band (-bnot {mask})\nif ($now -is [string]) {{ $new = \"$new\" }}\nSet-ItemProperty -LiteralPath $path -Name {n} -Value $new",
                    p = q(&ps_path(path)),
                    n = q(value),
                    n2 = q(value),
                ),
                reg_needs_admin(path),
            ),
        },
        Kind::RegistryAbsent { path, value } => Plan {
            summary: format!("Deletes the registry value {value}."),
            action: script(format!("Remove-ItemProperty -LiteralPath {} -Name {}", q(&ps_path(path)), q(value)), reg_needs_admin(path)),
        },
        Kind::StartupRun { value, .. } | Kind::StartupFolder { file: value, .. } if result.detail.starts_with("moved to ") => {
            let e = crate::startup::moved(value)?;
            Plan {
                summary: format!("Turns off '{}' in {}, where the app moved its startup entry (it stays installed). The check follows it there.", e.name, e.place.describe()),
                action: script(crate::startup::switch_script(&e, false), e.admin()),
            }
        }
        Kind::StartupRun { hive, value } => {
            let (_, approved) = run_key(hive);
            Plan { summary: format!("Turns off '{value}' starting with Windows (it stays installed)."), action: script(disable_approved(&approved, value), reg_needs_admin(&approved)) }
        }
        Kind::StartupFolder { scope, file } => {
            let (_, approved) = startup_folder(scope);
            Plan { summary: format!("Turns off '{file}' starting with Windows (the shortcut stays)."), action: script(disable_approved(&approved, file), reg_needs_admin(&approved)) }
        }
        Kind::TaskDisabled { task, path } => Plan {
            summary: format!("Disables the scheduled task '{task}' (it isn't deleted)."),
            action: script(
                match path {
                    Some(p) => format!("Get-ScheduledTask -TaskPath {} -TaskName {} | Disable-ScheduledTask | Out-Null", q(p), q(task)),
                    None => format!("Get-ScheduledTask -TaskName {} | Disable-ScheduledTask | Out-Null", q(task)),
                },
                true,
            ),
        },
        Kind::Service { service, start } => Plan {
            summary: format!("Sets the {service} service to start {start}. It doesn't start or stop it now; the new start type applies from the next restart."),
            action: script(format!("Set-Service -Name {} -StartupType {}", q(service), q(start)), true),
        },
        Kind::DeliveryOptimization { .. } => Plan {
            summary: "Opens Settings > Windows Update > Delivery Optimization. Turn off 'Allow downloads from other devices'.".into(),
            action: Action::Open { target: "ms-settings:delivery-optimization".into() },
        },
        Kind::StoreAppsAbsent { .. } => {
            if result.items.is_empty() {
                return None;
            }
            Plan { summary: format!("Removes {} for all accounts and from the default apps for new accounts.", result.items.join(", ")), action: script(remove_store_apps_script(&result.items), true) }
        }
        Kind::ProgramsAbsent { .. } => {
            Plan { summary: format!("Opens Settings > Apps > Installed apps so you can uninstall: {}.", result.items.join(", ")), action: Action::Open { target: "ms-settings:appsfeatures".into() } }
        }
        Kind::ProcessAbsent { process } => Plan {
            summary: format!("Closes {process}.exe (it doesn't uninstall it)."),
            action: script(
                format!("Stop-Process -Name {p} -Force -ErrorAction SilentlyContinue\nif (Get-Process -Name {p} -ErrorAction SilentlyContinue) {{ throw 'it is still running' }}", p = q(process)),
                false,
            ),
        },
        Kind::DiskFree { drive, .. } => Plan { summary: format!("Opens Settings > System > Storage to see what's using {drive}."), action: Action::Open { target: "ms-settings:storagesense".into() } },
        Kind::TasksAbsent { .. } | Kind::KnownFolder { .. } | Kind::JsonFlag { .. } => return None,
    };
    Some(p)
}

/// One script for every scripted fix, so there's one confirmation and at most one admin prompt.
/// Each fix runs on its own, so one failing doesn't stop the rest. Fixes that open Settings are left out.
pub fn combine(fixes: &[(String, Plan)]) -> Option<Plan> {
    let scripts: Vec<(&String, &String, bool)> = fixes
        .iter()
        .filter_map(|(name, p)| match &p.action {
            Action::Script { script, admin } => Some((name, script, *admin)),
            Action::Open { .. } => None,
        })
        .collect();
    if scripts.len() < 2 {
        return None;
    }
    let mut script = String::from("$failed = @()\n");
    for (name, body, _) in &scripts {
        // A program a fix ran failing isn't a PowerShell error, so its exit code is checked here, per fix.
        script += &format!(
            "\n# {name}\ntry {{\n    & {{\n{body}\n    }} | Out-Null\n    if ($global:LASTEXITCODE) {{ $c = $global:LASTEXITCODE; $global:LASTEXITCODE = 0; throw \"exit code $c\" }}\n    \"fixed: \" + {n}\n}} catch {{\n    $global:LASTEXITCODE = 0\n    $failed += {n} + ': ' + $_.Exception.Message\n}}\n",
            n = q(name)
        );
    }
    script += "\nif ($failed) { throw ($failed -join '; ') }";
    let names = scripts.iter().map(|(n, _, _)| n.as_str()).collect::<Vec<_>>().join(", ");
    Some(Plan { summary: format!("Runs {} fixes in one go: {names}.", scripts.len()), action: Action::Script { script, admin: scripts.iter().any(|s| s.2) } })
}

/// The script argus actually runs: the confirmed script, with each output line appended to `stream` as it
/// appears and the whole result written to `out` at the end.
fn wrapper(kind: &str, name: &str, script: &str, stream: &str, out: &str) -> String {
    // The name only goes in the script's header comment, so line breaks are all that need removing.
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!(
        "# {kind}: {name}\n# Confirmed in argus on {now}\n$ErrorActionPreference = 'Stop'\n$stream = {stream}\n$out = {out}\n$lines = New-Object System.Collections.Generic.List[string]\n# Live output for argus to show. argus reads this file while it grows, so open it shared and retry; a line that still can't be written only misses the live view, never fails the script.\nfunction Write-Live($t) {{\n    for ($i = 0; $i -lt 5; $i++) {{\n        try {{ $f = [IO.File]::Open($stream, 'Append', 'Write', 'ReadWrite'); $b = [Text.Encoding]::UTF8.GetBytes($t + \"`n\"); $f.Write($b, 0, $b.Length); $f.Close(); return }} catch {{ Start-Sleep -Milliseconds 40 }}\n    }}\n}}\ntry {{\n    & {{\n{script}\n    }} 2>&1 | Out-String -Stream | ForEach-Object {{\n        $t = $_.TrimEnd()\n        if ($t) {{ $lines.Add($t); Write-Live $t }}\n    }}\n    # A program the script ran (powercfg, winget, sc.exe...) failing isn't a PowerShell error on its own.\n    if ($global:LASTEXITCODE) {{ throw \"the last program it ran stopped with exit code $global:LASTEXITCODE\" }}\n    \"OK`n\" + ($lines -join \"`n\") | Out-File -LiteralPath $out -Encoding utf8\n}} catch {{\n    \"FAILED: $($_.Exception.Message)\" | Out-File -LiteralPath $out -Encoding utf8\n}}\n",
        now = Time::now().format("%Y-%m-%d %H:%M"),
        stream = q(stream),
        out = q(out),
    )
}

/// Reads lines added to the stream file since the last call; a line still being written waits for its newline.
struct Tail {
    path: std::path::PathBuf,
    offset: u64,
    partial: String,
}

impl Tail {
    fn read(&mut self, on_line: &mut dyn FnMut(&str)) {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut f) = std::fs::File::open(&self.path) else { return };
        if f.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        if f.read_to_end(&mut buf).is_err() || buf.is_empty() {
            return;
        }
        self.offset += buf.len() as u64;
        self.partial.push_str(&String::from_utf8_lossy(&buf));
        while let Some(i) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=i).collect();
            let line = line.trim_start_matches('\u{feff}').trim_end();
            if !line.is_empty() {
                on_line(line);
            }
        }
    }
}

/// Runs a confirmed plan, passing each line of output to `on_line` while it runs.
pub fn run(id: &str, name: &str, kind: &str, plan: &Plan, wait_minutes: u32, mut on_line: impl FnMut(&str)) -> Result<String, String> {
    match &plan.action {
        Action::Open { target } => {
            std::process::Command::new("explorer.exe").arg(target).spawn().map_err(|e| e.to_string())?;
            state::log(kind, format!("{name}: opened {target}"));
            Ok(format!("Opened {target}"))
        }
        Action::Script { script, admin } => {
            let dir = config::fixes_dir();
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let stamp = Time::now().format("%Y%m%d-%H%M%S");
            let file_id = file_id(id);
            let ps1 = dir.join(format!("{file_id}-{stamp}.ps1"));
            let out = dir.join(format!("{file_id}-{stamp}.log"));
            let stream = dir.join(format!("{file_id}-{stamp}.output"));
            let body = wrapper(kind, name, script, &stream.display().to_string(), &out.display().to_string());
            // UTF-8 with BOM so Windows PowerShell 5.1 reads non-ASCII text correctly.
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(body.as_bytes());
            std::fs::write(&ps1, bytes).map_err(|e| e.to_string())?;
            let mut tail = Tail { path: stream.clone(), offset: 0, partial: String::new() };
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_minutes as u64 * 60);
            if *admin {
                let args = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", ps1.display());
                run_elevated("powershell.exe", &args, deadline, || tail.read(&mut on_line))?;
            } else {
                let mut child = crate::checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()]).spawn().map_err(|e| e.to_string())?;
                while child.try_wait().map_err(|e| e.to_string())?.is_none() && std::time::Instant::now() < deadline {
                    tail.read(&mut on_line);
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
            tail.read(&mut on_line);
            let _ = std::fs::remove_file(&stream);
            let text = read_result(&out);
            let first = text.lines().next().unwrap_or("").to_string();
            state::log(kind, format!("{name}: {first} (fixes\\{})", ps1.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            outcome(text)
        }
    }
}

fn read_result(out: &std::path::Path) -> String {
    std::fs::read(out).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_else(|_| "FAILED: the script produced no result file".into())
}

/// Only a result whose first line is exactly OK counts as done; anything else, or nothing, is a failure.
fn outcome(text: String) -> Result<String, String> {
    if text.lines().next() == Some("OK") {
        Ok(text)
    } else {
        Err(text)
    }
}

/// Runs a script through the wrapper as `run` does for a fix without admin, in a temp folder, and returns
/// the result file's text. For tests of the scripts argus generates.
#[cfg(test)]
pub(crate) fn run_wrapped(script: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("argus-run-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    let (ps1, stream, out) = (dir.join("t.ps1"), dir.join("t.output"), dir.join("t.log"));
    let body = wrapper("TEST", "t", script, &stream.display().to_string(), &out.display().to_string());
    std::fs::write(&ps1, [&[0xEF, 0xBB, 0xBF][..], body.as_bytes()].concat()).unwrap();
    crate::checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()]).status().unwrap();
    let text = read_result(&out);
    let _ = std::fs::remove_dir_all(&dir);
    text
}

/// Tests that create, delete or read keys under HKCU\Software take turns: PowerShell lists a key's
/// subkeys to look a path up, and fails if another test deletes one of them meanwhile.
#[cfg(test)]
pub(crate) fn registry_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts an elevated process and waits for it until `deadline`, calling `tick` a few times a second meanwhile.
fn run_elevated(file: &str, params: &str, deadline: std::time::Instant, mut tick: impl FnMut()) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let verb = state::wide("runas");
    let file = state::wide(file);
    let params = state::wide(params);
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            return Err("The admin prompt was declined or could not be shown. Nothing was changed.".into());
        }
        if !info.hProcess.is_null() {
            while WaitForSingleObject(info.hProcess, 150) == WAIT_TIMEOUT && std::time::Instant::now() < deadline {
                tick();
            }
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parses(script: &str) {
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e) {{ throw ($e -join '; ') }}", q(script));
        assert_eq!(run_wrapped(&check), "OK", "{script}");
    }

    #[test]
    fn store_app_removal_parses_and_combined_fixes_name_a_failing_program() {
        parses(&remove_store_apps_script(&["A.B".into(), "it's".into()]));
        let fixes = vec![
            ("Bad".to_string(), Plan { summary: String::new(), action: Action::Script { script: "cmd.exe /c exit 3".into(), admin: false } }),
            ("Good".to_string(), Plan { summary: String::new(), action: Action::Script { script: "'ok'".into(), admin: false } }),
        ];
        let text = run_wrapped(&match combine(&fixes).unwrap().action {
            Action::Script { script, .. } => script,
            Action::Open { .. } => unreachable!(),
        });
        assert!(text.starts_with("FAILED: Bad: exit code 3"), "{text}");
        assert!(!text.contains("Good:"), "the other fix still ran fine: {text}");
    }
    use crate::state::Status;
    use winreg::enums::HKEY_CURRENT_USER;

    fn check(toml: &str) -> Check {
        let c: config::Config = toml::from_str(&format!("[[check]]\nid = \"t\"\nname = \"T\"\n{toml}")).unwrap();
        c.checks.into_iter().next().unwrap()
    }

    fn result() -> CheckResult {
        CheckResult { id: "t".into(), status: Status::Changed, detail: String::new(), items: vec![], since: Time::now() }
    }

    fn script(c: &Check) -> (String, bool) {
        match plan(c, &result()).unwrap().action {
            Action::Script { script, admin } => (script, admin),
            Action::Open { .. } => panic!("expected a script"),
        }
    }

    /// A throwaway HKCU key, deleted when dropped.
    struct TestKey(String, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl TestKey {
        fn new(tag: &str) -> (TestKey, winreg::RegKey) {
            let lock = registry_test_lock();
            let sub = format!(r"Software\argus-test-{}-{tag}", std::process::id());
            let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(&sub).unwrap();
            (TestKey(sub, lock), key)
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = winreg::RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn a_program_that_fails_fails_the_script() {
        let out = run_wrapped("cmd /c exit 3");
        assert!(out.starts_with("FAILED") && out.contains("exit code 3"), "{out}");
        assert!(run_wrapped("cmd /c exit 0\nWrite-Output done").starts_with("OK"), "exit code 0 is fine");
    }

    #[test]
    fn admin_is_needed_for_hklm_and_hkcu_policies_only() {
        assert!(reg_needs_admin(r"HKCU\Software\Policies\Microsoft\Windows\Explorer"));
        assert!(reg_needs_admin(r"HKEY_CURRENT_USER\SOFTWARE\Policies\X"));
        assert!(reg_needs_admin(r"hkcu:\software\policies\X"));
        assert!(reg_needs_admin(r"HKLM\SOFTWARE\X"));
        assert!(reg_needs_admin(r"HKEY_LOCAL_MACHINE\SOFTWARE\X"));
        assert!(reg_needs_admin(r"HKLM:\SOFTWARE\X"));
        assert!(!reg_needs_admin(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"));
        assert!(!reg_needs_admin(r"HKEY_CURRENT_USER\Software\Classes\X"));
        assert!(!reg_needs_admin(r"HKCU\Software\X\Software\Policies"));
    }

    #[test]
    fn registry_fix_quotes_and_picks_admin_by_hive() {
        let (s, admin) = script(&check(
            r#"kind = "registry"
path = "HKLM\\SOFTWARE\\It's"
value = "V"
expected = 2"#,
        ));
        assert!(admin);
        assert!(s.contains("'HKLM:\\SOFTWARE\\It''s'") && s.contains("-Value 2 -PropertyType DWord"), "{s}");
        let (s, admin) = script(&check("kind = \"registry\"\npath = 'HKCU\\X'\nvalue = \"V\"\nexpected = \"a'b\""));
        assert!(!admin);
        assert!(s.contains("-Value 'a''b' -PropertyType String"), "{s}");
        let (s, admin) = script(&check("kind = \"registry\"\npath = 'HKEY_CURRENT_USER\\Software\\Policies\\X'\nvalue = \"V\"\nexpected = true"));
        assert!(admin);
        assert!(s.contains("'HKCU:\\Software\\Policies\\X'") && s.contains("-Value 1 -PropertyType DWord"), "{s}");
    }

    #[test]
    fn admin_follows_what_each_fix_changes() {
        let admin = |toml: &str| script(&check(toml)).1;
        assert!(!admin("kind = \"startup_run\"\nhive = \"HKCU\"\nvalue = \"X\""));
        assert!(admin("kind = \"startup_run\"\nhive = \"HKLM\"\nvalue = \"X\""));
        assert!(admin("kind = \"startup_run\"\nhive = \"HKLM32\"\nvalue = \"X\""));
        assert!(!admin("kind = \"startup_folder\"\nscope = \"user\"\nfile = \"X.lnk\""));
        assert!(admin("kind = \"startup_folder\"\nscope = \"all\"\nfile = \"X.lnk\""));
        assert!(admin("kind = \"registry_absent\"\npath = 'HKLM\\X'\nvalue = \"V\""));
        assert!(!admin("kind = \"registry_absent\"\npath = 'HKCU\\X'\nvalue = \"V\""));
        assert!(admin("kind = \"service\"\nservice = \"X\"\nstart = \"Manual\""));
        assert!(admin("kind = \"task_disabled\"\ntask = \"X\""));
        assert!(!admin("kind = \"process_absent\"\nprocess = \"x\""));
        assert!(!admin("kind = \"startup_run\"\nhive = \"HKLM\"\nvalue = \"X\"\nfix_admin = false"));
    }

    #[test]
    fn config_values_cannot_inject_commands() {
        let (s, _) = script(&check("kind = \"service\"\nservice = \"a'b\"\nstart = \"Manual; Remove-Item x\""));
        assert!(s.contains("-Name 'a''b' -StartupType 'Manual; Remove-Item x'"), "{s}");
        let (s, _) = script(&check("kind = \"startup_run\"\nhive = \"HKCU\"\nvalue = \"It's $(x)\""));
        assert!(s.contains("-Name 'It''s $(x)'"), "{s}");
        let (s, _) = script(&check("kind = \"process_absent\"\nprocess = \"x'; Remove-Item y; '\""));
        assert!(s.contains("-Name 'x''; Remove-Item y; '''"), "{s}");
    }

    // Brackets are wildcards to -Path: Test-Path missed the existing key, and New-Item -Force then replaced
    // it, deleting every other value in it.
    #[test]
    fn registry_fixes_keep_other_values_and_treat_names_literally() {
        let (t, parent) = TestKey::new("fix");
        let (key, _) = parent.create_subkey("It's [1] ü 日本").unwrap();
        key.set_value("Keep", &"other").unwrap();
        key.set_value("x*", &1u32).unwrap();
        key.set_value("x1", &1u32).unwrap();
        let path = format!(r"HKCU\{}\It's [1] ü 日本", t.0);
        let (s, admin) = script(&check(&format!("kind = \"registry\"\npath = \"{}\"\nvalue = \"V\"\nexpected = 5", path.replace('\\', "\\\\"))));
        assert!(!admin);
        for _ in 0..2 {
            assert_eq!(run_wrapped(&s), "OK");
            assert_eq!(key.get_value::<u32, _>("V").unwrap(), 5);
            assert_eq!(key.get_value::<String, _>("Keep").unwrap(), "other");
        }
        let (s, _) = script(&check(&format!("kind = \"registry_absent\"\npath = \"{}\"\nvalue = \"x*\"", path.replace('\\', "\\\\"))));
        assert_eq!(run_wrapped(&s), "OK");
        assert!(key.get_value::<u32, _>("x*").is_err());
        assert_eq!(key.get_value::<u32, _>("x1").unwrap(), 1, "only the value named exactly is deleted");
        let missing = format!(r"HKCU\{}\New", t.0);
        let (s, _) = script(&check(&format!("kind = \"registry\"\npath = '{missing}'\nvalue = \"V\"\nexpected = \"it's\"")));
        assert_eq!(run_wrapped(&s), "OK");
        assert_eq!(parent.open_subkey("New").unwrap().get_value::<String, _>("V").unwrap(), "it's", "a missing key is created");
    }

    #[test]
    fn custom_fix_runs_as_admin_unless_told_not_to() {
        assert!(plan(&check("kind = \"process_absent\"\nprocess = \"x\"\nfix = \"none\""), &result()).is_none());
        assert!(script(&check("kind = \"process_absent\"\nprocess = \"x\"\nfix = \"Get-Date\"")).1);
        assert!(!script(&check("kind = \"process_absent\"\nprocess = \"x\"\nfix = \"Get-Date\"\nfix_admin = false")).1);
    }

    #[test]
    fn combined_fix_needs_two_scripts_and_admin_if_any_does() {
        let s = |admin| Plan { summary: String::new(), action: Action::Script { script: "Get-Date".into(), admin } };
        let open = Plan { summary: String::new(), action: Action::Open { target: "ms-settings:".into() } };
        assert!(combine(&[("A".into(), s(false)), ("B".into(), open.clone())]).is_none());
        let p = combine(&[("A".into(), s(false)), ("It's".into(), s(true)), ("C".into(), open)]).unwrap();
        let Action::Script { script, admin } = p.action else { panic!("expected a script") };
        assert!(admin);
        assert!(script.contains("'It''s'") && !script.contains("# C\n"), "{script}");
        assert!(p.summary.starts_with("Runs 2 fixes"), "{}", p.summary);
        let Action::Script { admin, .. } = combine(&[("A".into(), s(false)), ("B".into(), s(false))]).unwrap().action else { panic!("expected a script") };
        assert!(!admin);
    }

    #[test]
    fn a_failing_fix_in_a_combined_run_does_not_stop_the_others() {
        let dir = std::env::temp_dir().join(format!("argus-combine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("ran");
        let s = |script: String| Plan { summary: String::new(), action: Action::Script { script, admin: false } };
        let second = format!("New-Item -ItemType File -Path {} | Out-Null", q(&marker.display().to_string()));
        let p = combine(&[("First's".into(), s("throw 'nope'".into())), ("Second".into(), s(second))]).unwrap();
        let Action::Script { script, .. } = p.action else { panic!("expected a script") };
        let text = run_wrapped(&script);
        assert!(text.starts_with("FAILED: First's: nope"), "{text}");
        assert!(!text.contains("Second"), "{text}");
        assert!(marker.exists(), "the second fix still ran");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_cannot_break_out_of_the_header_comment() {
        let w = wrapper("FIX", "Delete C:\\x\nWrite-Output pwned\r\nRemove-Item y", "Get-Date", "s", "o");
        assert!(w.lines().any(|l| l == "# FIX: Delete C:\\x Write-Output pwned  Remove-Item y"), "{w}");
        assert!(!w.lines().any(|l| l.trim() == "Write-Output pwned" || l.trim() == "Remove-Item y"), "{w}");
    }

    #[test]
    fn wrapper_streams_output_and_keeps_the_result() {
        // Characters a user folder name can have, and brackets, which -Path would read as a wildcard.
        let dir = std::env::temp_dir().join(format!("argus-wrap-{} O'Brien [ü 日本]", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ps1, stream, out) = (dir.join("t.ps1"), dir.join("t.output"), dir.join("t.log"));
        let script = "Write-Output 'one'\n[int]40 + 2\nWrite-Output 'two ü'";
        let body = wrapper("TEST", "t", script, &stream.display().to_string(), &out.display().to_string());
        std::fs::write(&ps1, [&[0xEF, 0xBB, 0xBF][..], body.as_bytes()].concat()).unwrap();
        crate::checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()]).status().unwrap();
        let mut lines = vec![];
        Tail { path: stream, offset: 0, partial: String::new() }.read(&mut |l| lines.push(l.to_string()));
        assert_eq!(lines, ["one", "42", "two ü"]);
        assert_eq!(read_result(&out).lines().collect::<Vec<_>>(), ["OK", "one", "42", "two ü"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failing_scripts_report_failed_with_the_message() {
        assert_eq!(run_wrapped("Write-Output 'partly'\nthrow 'boom'"), "FAILED: boom");
        assert_eq!(run_wrapped("Write-Error 'bad thing'\nWrite-Output 'after'"), "FAILED: bad thing");
        let missing = std::env::temp_dir().join(format!("argus-missing-{}", std::process::id()));
        let text = run_wrapped(&format!("Get-Item -LiteralPath {}\nWrite-Output 'after'", q(&missing.display().to_string())));
        assert!(text.starts_with("FAILED: ") && !text.contains("after"), "a non-terminating error stops the script: {text}");
    }

    #[test]
    fn only_an_ok_first_line_counts_as_done() {
        assert_eq!(outcome("OK\nline".into()), Ok("OK\nline".into()));
        assert_eq!(outcome("OK".into()), Ok("OK".into()));
        assert!(outcome("FAILED: x".into()).is_err());
        assert!(outcome("OKAY".into()).is_err());
        assert!(outcome("line\nOK".into()).is_err());
        assert!(outcome(String::new()).is_err());
        let gone = std::env::temp_dir().join(format!("argus-no-result-{}.log", std::process::id()));
        assert!(outcome(read_result(&gone)).unwrap_err().starts_with("FAILED"));
    }

    #[test]
    fn a_locked_live_output_file_does_not_fail_the_script() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("argus-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ps1, stream, out) = (dir.join("t.ps1"), dir.join("t.output"), dir.join("t.log"));
        let body = wrapper("TEST", "t", "Write-Output 'done'", &stream.display().to_string(), &out.display().to_string());
        std::fs::write(&ps1, [&[0xEF, 0xBB, 0xBF][..], body.as_bytes()].concat()).unwrap();
        // Held with no sharing at all, as another program reading it at the wrong moment might.
        let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(&stream).unwrap();
        crate::checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()]).status().unwrap();
        drop(lock);
        assert_eq!(read_result(&out).lines().collect::<Vec<_>>(), ["OK", "done"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_waits_for_a_whole_line() {
        let path = std::env::temp_dir().join(format!("argus-tail-{}.output", std::process::id()));
        std::fs::write(&path, "\u{feff}one\ntw").unwrap();
        let mut tail = Tail { path: path.clone(), offset: 0, partial: String::new() };
        let mut lines = vec![];
        tail.read(&mut |l| lines.push(l.to_string()));
        assert_eq!(lines, ["one"]);
        std::fs::write(&path, "\u{feff}one\ntwo\r\n\nthree\n").unwrap();
        tail.read(&mut |l| lines.push(l.to_string()));
        assert_eq!(lines, ["one", "two", "three"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn script_names_are_valid_file_names() {
        assert_eq!(file_id(r"leftover-C:\Users\me\.kube"), "leftover-C__Users_me__kube");
        assert_eq!(file_id("startup-ü/x"), "startup-__x");
        assert_eq!(file_id(&"a".repeat(100)).len(), 60);
    }
}
