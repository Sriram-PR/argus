use crate::checks::{run_key, startup_folder};
use crate::config::{self, Check, Expected, Kind};
use crate::state::{self, CheckResult};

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

fn q(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn ps_path(reg: &str) -> String {
    let p = reg.replace(":\\", "\\");
    let (hive, rest) = p.split_once('\\').unwrap_or((&p, ""));
    format!("{}:\\{}", hive.to_ascii_uppercase(), rest)
}

fn is_hklm(path: &str) -> bool { path.to_ascii_uppercase().starts_with("HKLM") }

/// Check ids can hold a full path (leftover-C:\\Users\\...), which isn't a valid file name.
fn file_id(id: &str) -> String { id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect() }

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
        return Some(Plan {
            summary: "Runs the fix written in checks.toml for this check.".into(),
            action: Action::Script { script: custom.clone(), admin: check.fix_admin.unwrap_or(true) },
        });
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
                    is_hklm(path),
                ),
            }
        }
        Kind::RegistryAbsent { path, value } => Plan {
            summary: format!("Deletes the registry value {value}."),
            action: script(format!("Remove-ItemProperty -Path {} -Name {}", q(&ps_path(path)), q(value)), is_hklm(path)),
        },
        Kind::StartupRun { hive, value } => {
            let (_, approved) = run_key(hive);
            Plan { summary: format!("Turns off '{value}' starting with Windows (it stays installed)."), action: script(disable_approved(&approved, value), is_hklm(&approved)) }
        }
        Kind::StartupFolder { scope, file } => {
            let (_, approved) = startup_folder(scope);
            Plan { summary: format!("Turns off '{file}' starting with Windows (the shortcut stays)."), action: script(disable_approved(&approved, file), is_hklm(&approved)) }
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
            let names = result.items.iter().map(|n| q(n)).collect::<Vec<_>>().join(", ");
            Plan {
                summary: format!("Removes {} for all accounts and from the default apps for new accounts.", result.items.join(", ")),
                action: script(
                    format!(
                        "foreach ($n in @({names})) {{\n    Get-AppxPackage -AllUsers -Name $n | Remove-AppxPackage -AllUsers\n    Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq $n | Remove-AppxProvisionedPackage -Online -AllUsers | Out-Null\n    \"removed $n\"\n}}"
                    ),
                    true,
                ),
            }
        }
        Kind::ProgramsAbsent { .. } => Plan {
            summary: format!("Opens Settings > Apps > Installed apps so you can uninstall: {}.", result.items.join(", ")),
            action: Action::Open { target: "ms-settings:appsfeatures".into() },
        },
        Kind::ProcessAbsent { process } => Plan {
            summary: format!("Closes {process}.exe (it doesn't uninstall it)."),
            action: script(format!("Stop-Process -Name {} -Force", q(process)), false),
        },
        Kind::DiskFree { drive, .. } => Plan {
            summary: format!("Opens Settings > System > Storage to see what's using {drive}."),
            action: Action::Open { target: "ms-settings:storagesense".into() },
        },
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

fn wrap_ps_streaming(kind: &str, name: &str, script: &str, stream: &std::path::Path, out: &std::path::Path) -> Vec<u8> {
    let body = format!(
        "# {kind}: {name}\n# Confirmed in argus on {now}\n$ErrorActionPreference = 'Stop'\n$stream = {stream}\n$out = {out}\nfunction _Emit($line) {{ Add-Content -Path $stream -Value $line -Encoding utf8 }}\n\"\" | Out-File -FilePath $stream -Encoding utf8\ntry {{\n    _Emit \">>> Starting: {safe_name}\"\n    & {{\n{script}\n    }} 2>&1 | ForEach-Object {{\n        $t = \"$_\".TrimEnd()\n        if ($t) {{ _Emit $t }}\n    }}\n    _Emit \">>> Done.\"\n    \"OK\" | Out-File -FilePath $out -Encoding utf8\n}} catch {{\n    $msg = $_.Exception.Message\n    _Emit \"ERROR: $msg\"\n    \"FAILED: $msg\" | Out-File -FilePath $out -Encoding utf8\n}}\n",
        now = chrono::Local::now().format("%Y-%m-%d %H:%M"),
        stream = q(&stream.display().to_string()),
        out = q(&out.display().to_string()),
        safe_name = name.replace('"', "'"),
    );
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

pub fn run_streaming(id: &str, name: &str, kind: &str, plan: &Plan, wait_minutes: u32, mut on_line: impl FnMut(String)) -> Result<String, String> {
    match &plan.action {
        Action::Open { target } => {
            std::process::Command::new("explorer.exe").arg(target).spawn().map_err(|e| e.to_string())?;
            let msg = format!("Opened {target}");
            on_line(msg.clone());
            state::log(kind, format!("{name}: opened {target}"));
            Ok(msg)
        }
        Action::Script { script, admin } => {
            let dir = config::fixes_dir();
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let fid = file_id(id);
            let ps1 = dir.join(format!("{fid}-{stamp}.ps1"));
            let stream = dir.join(format!("{fid}-{stamp}.stream.log"));
            let out = dir.join(format!("{fid}-{stamp}.log"));
            std::fs::write(&ps1, wrap_ps_streaming(kind, name, script, &stream, &out)).map_err(|e| e.to_string())?;

            let drain = |sent: &mut usize, cb: &mut dyn FnMut(String)| {
                if let Ok(bytes) = std::fs::read(&stream) {
                    let text = String::from_utf8_lossy(&bytes);
                    let text = text.trim_start_matches('\u{feff}');
                    let lines: Vec<&str> = text.lines().collect();
                    while *sent < lines.len() {
                        let line = lines[*sent].trim_end();
                        if !line.is_empty() {
                            cb(line.to_string());
                        }
                        *sent += 1;
                    }
                }
            };

            let mut sent = 0usize;
            if *admin {
                let args = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", ps1.display());
                run_elevated_poll("powershell.exe", &args, wait_minutes, || drain(&mut sent, &mut on_line))?;
            } else {
                let mut child = crate::checks::powershell()
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &ps1.display().to_string()])
                    .spawn()
                    .map_err(|e| e.to_string())?;
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_minutes as u64 * 60);
                loop {
                    drain(&mut sent, &mut on_line);
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if std::time::Instant::now() >= deadline => {
                            let _ = child.kill();
                            return Err("FAILED: script timed out".into());
                        }
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(200)),
                        Err(e) => return Err(e.to_string()),
                    }
                }
            }
            drain(&mut sent, &mut on_line);
            let _ = std::fs::remove_file(&stream);
            let text = std::fs::read(&out).map(|b| String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_else(|_| "FAILED: the script produced no result file".into());
            let first = text.lines().next().unwrap_or("").to_string();
            state::log(kind, format!("{name}: {first} (fixes\\{})", ps1.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            if first == "OK" { Ok(text) } else { Err(text) }
        }
    }
}

fn run_elevated_poll(file: &str, params: &str, wait_minutes: u32, mut tick: impl FnMut()) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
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
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_minutes as u64 * 60);
            loop {
                tick();
                if WaitForSingleObject(info.hProcess, 200) == WAIT_OBJECT_0 || std::time::Instant::now() >= deadline {
                    break;
                }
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
        CheckResult { id: "t".into(), status: Status::Changed, detail: String::new(), items: vec![], since: chrono::Local::now() }
    }

    fn script(c: &Check) -> (String, bool) {
        match plan(c, &result()).unwrap().action {
            Action::Script { script, admin } => (script, admin),
            Action::Open { .. } => panic!("expected a script"),
        }
    }

    #[test]
    fn registry_fix_quotes_and_picks_admin_by_hive() {
        let (s, admin) = script(&check(r#"kind = "registry"
path = "HKLM\\SOFTWARE\\It's"
value = "V"
expected = 2"#));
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
    fn script_names_are_valid_file_names() {
        assert_eq!(file_id(r"leftover-C:\Users\me\.kube"), "leftover-C__Users_me__kube");
    }
}
