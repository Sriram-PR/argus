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

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ps_path(reg: &str) -> String {
    let p = reg.replace(":\\", "\\");
    let (hive, rest) = p.split_once('\\').unwrap_or((&p, ""));
    format!("{}:\\{}", hive.to_ascii_uppercase(), rest)
}

/// Whether changing a registry path needs admin: all of HKLM, and the Policies branch of HKCU, which
/// Windows lets an account read but not change.
pub fn reg_needs_admin(path: &str) -> bool {
    let p = path.to_ascii_uppercase().replace("HKEY_LOCAL_MACHINE", "HKLM").replace("HKEY_CURRENT_USER", "HKCU");
    p.starts_with("HKLM") || p.starts_with(r"HKCU\SOFTWARE\POLICIES")
}

/// Removes Store apps for every account and from the default apps new accounts get. Needs admin.
pub fn remove_store_apps_script(names: &[String]) -> String {
    let names = names.iter().map(|n| q(n)).collect::<Vec<_>>().join(", ");
    format!(
        "foreach ($n in @({names})) {{\n    Get-AppxPackage -AllUsers -Name $n | Remove-AppxPackage -AllUsers\n    Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers | Out-Null\n    \"removed $n\"\n}}"
    )
}

/// Check ids can hold a full path (leftover-C:\\Users\\...), which isn't a valid file name.
fn file_id(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect()
}

fn disable_approved(approved: &str, name: &str) -> String {
    format!(
        "$path = {p}\nif (-not (Test-Path $path)) {{ New-Item -Path $path -Force | Out-Null }}\n# 03 = disabled (same as switching it off in Task Manager > Startup apps)\nNew-ItemProperty -Path $path -Name {n} -Value ([byte[]](3,0,0,0,0,0,0,0,0,0,0,0)) -PropertyType Binary -Force | Out-Null",
        p = q(&ps_path(approved)),
        n = q(name)
    )
}

pub fn plan(check: &Check, result: &CheckResult) -> Option<Plan> {
    if let Some(custom) = &check.fix {
        if custom.trim().eq_ignore_ascii_case("none") {
            return None;
        }
        return Some(Plan { summary: "Runs the fix written in checks.toml for this check.".into(), action: Action::Script { script: custom.clone(), admin: check.fix_admin.unwrap_or(true) } });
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
                        "$path = {p}\nif (-not (Test-Path $path)) {{ New-Item -Path $path -Force | Out-Null }}\nNew-ItemProperty -Path $path -Name {n} -Value {val} -PropertyType {ty} -Force | Out-Null",
                        p = q(&ps_path(path)),
                        n = q(value)
                    ),
                    reg_needs_admin(path),
                ),
            }
        }
        Kind::RegistryAbsent { path, value } => {
            Plan { summary: format!("Deletes the registry value {value}."), action: script(format!("Remove-ItemProperty -Path {} -Name {}", q(&ps_path(path)), q(value)), reg_needs_admin(path)) }
        }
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
        Kind::TaskDisabled { task } => Plan {
            summary: format!("Disables the scheduled task '{task}' (it isn't deleted)."),
            action: script(format!("Get-ScheduledTask -TaskName {} | Disable-ScheduledTask | Out-Null", q(task)), true),
        },
        Kind::Service { service, start } => Plan {
            summary: format!("Sets the {service} service to start {start}. It doesn't start or stop it now."),
            action: script(format!("Set-Service -Name {} -StartupType {}", q(service), start), true),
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
        Kind::ProcessAbsent { process } => Plan { summary: format!("Closes {process}.exe (it doesn't uninstall it)."), action: script(format!("Stop-Process -Name {} -Force", q(process)), false) },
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
        script += &format!("\n# {name}\ntry {{\n    & {{\n{body}\n    }} | Out-Null\n    \"fixed: \" + {n}\n}} catch {{\n    $failed += {n} + ': ' + $_.Exception.Message\n}}\n", n = q(name));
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
        "# {kind}: {name}\n# Confirmed in argus on {now}\n$ErrorActionPreference = 'Stop'\n$stream = {stream}\n$out = {out}\n$lines = New-Object System.Collections.Generic.List[string]\n# Live output for argus to show. argus reads this file while it grows, so open it shared and retry; a line that still can't be written only misses the live view, never fails the script.\nfunction Write-Live($t) {{\n    for ($i = 0; $i -lt 5; $i++) {{\n        try {{ $f = [IO.File]::Open($stream, 'Append', 'Write', 'ReadWrite'); $b = [Text.Encoding]::UTF8.GetBytes($t + \"`n\"); $f.Write($b, 0, $b.Length); $f.Close(); return }} catch {{ Start-Sleep -Milliseconds 40 }}\n    }}\n}}\ntry {{\n    & {{\n{script}\n    }} 2>&1 | Out-String -Stream | ForEach-Object {{\n        $t = $_.TrimEnd()\n        if ($t) {{ $lines.Add($t); Write-Live $t }}\n    }}\n    \"OK`n\" + ($lines -join \"`n\") | Out-File -FilePath $out -Encoding utf8\n}} catch {{\n    \"FAILED: $($_.Exception.Message)\" | Out-File -FilePath $out -Encoding utf8\n}}\n",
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
            let text =
                std::fs::read(&out).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_else(|_| "FAILED: the script produced no result file".into());
            let first = text.lines().next().unwrap_or("").to_string();
            state::log(kind, format!("{name}: {first} (fixes\\{})", ps1.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            if first == "OK" {
                Ok(text)
            } else {
                Err(text)
            }
        }
    }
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
    use crate::state::Status;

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

    #[test]
    fn policies_under_hkcu_need_admin() {
        assert!(reg_needs_admin(r"HKCU\Software\Policies\Microsoft\Windows\Explorer"));
        assert!(reg_needs_admin(r"HKEY_CURRENT_USER\SOFTWARE\Policies\X"));
        assert!(reg_needs_admin(r"HKLM\SOFTWARE\X"));
        assert!(!reg_needs_admin(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"));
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
    }

    #[test]
    fn names_cannot_break_out_of_the_header_comment() {
        let w = wrapper("FIX", "Delete C:\\x\nWrite-Output pwned", "Get-Date", "s", "o");
        assert!(w.lines().any(|l| l == "# FIX: Delete C:\\x Write-Output pwned"), "{w}");
        assert!(!w.lines().any(|l| l.trim() == "Write-Output pwned"), "{w}");
    }

    #[test]
    fn wrapper_streams_output_and_keeps_the_result() {
        let dir = std::env::temp_dir().join(format!("argus-wrap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ps1, stream, out) = (dir.join("t.ps1"), dir.join("t.output"), dir.join("t.log"));
        let script = "Write-Output 'one'\n[int]40 + 2\nWrite-Output 'two'";
        let body = wrapper("TEST", "t", script, &stream.display().to_string(), &out.display().to_string());
        std::fs::write(&ps1, [&[0xEF, 0xBB, 0xBF][..], body.as_bytes()].concat()).unwrap();
        crate::checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()]).status().unwrap();
        let mut lines = vec![];
        Tail { path: stream, offset: 0, partial: String::new() }.read(&mut |l| lines.push(l.to_string()));
        assert_eq!(lines, ["one", "42", "two"]);
        let result = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).trim_start_matches('\u{feff}').trim().to_string();
        assert_eq!(result.lines().collect::<Vec<_>>(), ["OK", "one", "42", "two"]);
        let _ = std::fs::remove_dir_all(&dir);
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
        let result = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).trim_start_matches('\u{feff}').trim().to_string();
        assert_eq!(result.lines().collect::<Vec<_>>(), ["OK", "done"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn script_names_are_valid_file_names() {
        assert_eq!(file_id(r"leftover-C:\Users\me\.kube"), "leftover-C__Users_me__kube");
    }
}
