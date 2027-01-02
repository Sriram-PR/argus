//! Desktop programs from the Uninstall keys, and running one's own uninstaller.

use crate::autoruns::program_path;
use crate::checks::expand_env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// HKLM, 64-bit view.
    Machine,
    /// HKLM, 32-bit view (WOW6432Node).
    Machine32,
    /// HKCU: installed for this account only.
    User,
}

impl Scope {
    fn key_root(self) -> &'static str {
        match self {
            Scope::Machine => r"HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            Scope::Machine32 => r"HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            Scope::User => r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub file: String,
    pub args: String,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub key: String,
    pub scope: Scope,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The install folder, as the entry names it; often empty.
    pub location: String,
    pub size_kb: u64,
    /// None when the uninstaller the entry names isn't there.
    pub uninstall: Option<Command>,
}

impl Program {
    /// Per-machine installs need admin; per-user ones run as you, so the uninstaller sees your own account.
    pub fn admin(&self) -> bool {
        self.scope != Scope::User
    }

    pub fn reg_key(&self) -> String {
        format!(r"{}\{}", self.scope.key_root(), self.key)
    }

    pub fn id(&self) -> String {
        format!("uninstall-{:?}-{}", self.scope, self.key)
    }
}

/// The values of one Uninstall entry that decide whether it's listed and how it's removed.
#[derive(Default, Debug)]
pub struct Raw {
    pub key: String,
    pub name: String,
    pub system_component: bool,
    pub no_remove: bool,
    pub parent_key: bool,
    pub release_type: String,
    pub windows_installer: bool,
    pub uninstall: String,
    pub location: String,
}

/// What Settings > Apps and Programs and Features list: not Windows parts, not updates of another entry.
pub fn visible(r: &Raw) -> bool {
    let rt = r.release_type.to_ascii_lowercase();
    !r.name.trim().is_empty() && !r.system_component && !r.no_remove && !r.parent_key && !rt.contains("update") && !rt.contains("hotfix")
}

fn is_guid(s: &str) -> bool {
    s.len() == 38 && s.starts_with('{') && s.ends_with('}') && s[1..37].chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// The command that removes it. An MSI entry's own UninstallString is often `/I` (change), so it's
/// built from the product code instead; other entries use their UninstallString, interactively.
pub fn command(r: &Raw, exists: impl Fn(&str) -> bool) -> Option<Command> {
    if r.windows_installer && is_guid(&r.key) {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        return Some(Command { file: format!(r"{windir}\System32\msiexec.exe"), args: format!("/x{}", r.key) });
    }
    let line = expand_env(r.uninstall.trim());
    if line.is_empty() {
        return None;
    }
    let (file, args) = split_command(&line);
    exists(&file).then_some(Command { file, args })
}

/// Splits a command line into program and arguments the way the shell does, falling back to reading
/// a quoted path or the path up to `.exe` when the shell can't resolve it.
pub fn split_command(line: &str) -> (String, String) {
    if let Some(split) = shell_split(line) {
        return split;
    }
    let file = program_path(line);
    let rest = if let Some(r) = line.trim_start().strip_prefix('"') { r.split_once('"').map(|(_, a)| a).unwrap_or("") } else { line.trim_start().get(file.len()..).unwrap_or("") };
    (file, rest.trim().to_string())
}

fn shell_split(line: &str) -> Option<(String, String)> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHEvaluateSystemCommandTemplate;
    let wide = crate::state::wide(line);
    let (mut app, mut cmd, mut params) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    let hr = unsafe { SHEvaluateSystemCommandTemplate(wide.as_ptr(), &mut app, &mut cmd, &mut params) };
    let take = |p: *mut u16| -> String {
        if p.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
        let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) });
        unsafe { CoTaskMemFree(p as *const _) };
        s
    };
    let (app, _, params) = (take(app), take(cmd), take(params));
    (hr >= 0 && !app.is_empty()).then(|| (app, params.trim().to_string()))
}

pub fn list() -> Vec<Program> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    let mut out: Vec<Program> = vec![];
    for (hive, flag, scope) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, Scope::Machine), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, Scope::Machine32), (HKEY_CURRENT_USER, 0, Scope::User)] {
        let Ok(root) = winreg::RegKey::predef(hive).open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Uninstall", KEY_READ | flag) else { continue };
        for key in root.enum_keys().flatten() {
            let Ok(e) = root.open_subkey_with_flags(&key, KEY_READ | flag) else { continue };
            let s = |v: &str| e.get_value::<String, _>(v).unwrap_or_default();
            let n = |v: &str| e.get_value::<u32, _>(v).unwrap_or(0);
            let raw = Raw {
                key: key.clone(),
                name: s("DisplayName"),
                system_component: n("SystemComponent") == 1,
                no_remove: n("NoRemove") == 1,
                parent_key: !s("ParentKeyName").is_empty(),
                release_type: s("ReleaseType"),
                windows_installer: n("WindowsInstaller") == 1,
                uninstall: s("UninstallString"),
                location: s("InstallLocation"),
            };
            if !visible(&raw) {
                continue;
            }
            let uninstall = command(&raw, |f| std::path::Path::new(f).is_file());
            let location = expand_env(raw.location.trim()).trim_matches('"').trim_end_matches('\\').to_string();
            out.push(Program {
                key,
                scope,
                name: raw.name.trim().to_string(),
                publisher: s("Publisher").trim().to_string(),
                version: s("DisplayVersion").trim().to_string(),
                location,
                size_kb: n("EstimatedSize") as u64,
                uninstall,
            });
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Runs the uninstaller and waits for it and everything it starts (Start-Process -Wait follows the
/// process tree, which covers NSIS and Inno uninstallers that copy themselves to Temp and exit). Some
/// uninstallers leave a program open afterwards, like a browser on a survey page, so once the entry
/// has been gone for 5 seconds the uninstall counts as finished. Others hand over to a program that's
/// already running, like Steam asking to confirm, so after the uninstaller exits the entry gets 2 more
/// minutes to go. It fails if the entry is still there after that.
pub fn uninstall_script(p: &Program) -> Option<String> {
    let c = p.uninstall.as_ref()?;
    Some(uninstall_script_for(&p.name, &p.reg_key(), c, 120, false))
}

/// `hidden` starts the uninstaller without a window; only the tests' stand-in uninstallers use it.
fn uninstall_script_for(name: &str, key: &str, c: &Command, grace_secs: u32, hidden: bool) -> String {
    format!(
        "$name = {name}\n$key = {key}\n$run = [PowerShell]::Create().AddScript({{\n    param($f, $a)\n    $p = if ($a) {{ Start-Process -FilePath $f -ArgumentList $a -Wait -PassThru{style} }} else {{ Start-Process -FilePath $f -Wait -PassThru{style} }}\n    $p.ExitCode\n}}).AddArgument({file}).AddArgument({args})\n$h = $run.BeginInvoke()\n$goneSince = $null\nwhile (-not $h.IsCompleted) {{\n    Start-Sleep -Milliseconds 500\n    if (Test-Path -LiteralPath $key) {{ $goneSince = $null }} elseif (-not $goneSince) {{ $goneSince = Get-Date }} elseif (((Get-Date) - $goneSince).TotalSeconds -ge 5) {{ break }}\n}}\n$code = if ($h.IsCompleted) {{ $run.EndInvoke($h) | Select-Object -Last 1 }} else {{ $null }}\nif ((Test-Path -LiteralPath $key) -and -not $run.HadErrors -and $code -ne 1602) {{\n    \"Waiting up to {grace_label} for $name to go, in case its uninstaller handed over to another program\"\n    $until = (Get-Date).AddSeconds({grace_secs})\n    while ((Test-Path -LiteralPath $key) -and (Get-Date) -lt $until) {{ Start-Sleep -Milliseconds 500 }}\n}}\nif ($run.HadErrors) {{ throw \"the uninstaller didn't start: $($run.Streams.Error[0])\" }}\nif (Test-Path -LiteralPath $key) {{\n    if ($code -eq 1602) {{ throw \"$name is still installed: the uninstall was cancelled\" }}\n    throw \"$name is still installed: its uninstaller was cancelled or didn't finish (exit code $code)\"\n}}\nif ($code -eq 1641 -or $code -eq 3010) {{ \"removed $name; Windows needs a restart to finish\" }} else {{ \"removed $name\" }}",
        name = q(name),
        key = q(key),
        file = q(&c.file),
        args = q(&c.args),
        style = if hidden { " -WindowStyle Hidden" } else { "" },
        grace_label = if grace_secs % 60 == 0 { format!("{} minute{}", grace_secs / 60, if grace_secs == 60 { "" } else { "s" }) } else { format!("{grace_secs} seconds") },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str) -> Raw {
        Raw { key: "App".into(), name: name.into(), uninstall: r#""C:\Program Files\App\uninst.exe" /S"#.into(), ..Default::default() }
    }

    #[test]
    fn lists_what_settings_lists() {
        assert!(visible(&raw("App")));
        assert!(!visible(&raw("  ")), "no name");
        assert!(!visible(&Raw { system_component: true, ..raw("App") }));
        assert!(!visible(&Raw { no_remove: true, ..raw("App") }));
        assert!(!visible(&Raw { parent_key: true, ..raw("Update for App") }));
        for rt in ["Update", "Security Update", "Hotfix", "Update Rollup"] {
            assert!(!visible(&Raw { release_type: rt.into(), ..raw("App") }), "{rt}");
        }
    }

    #[test]
    fn msi_entries_remove_by_product_code() {
        let guid = "{12345678-ABCD-ef01-2345-6789ABCDEF01}";
        let r = Raw { key: guid.into(), windows_installer: true, uninstall: format!("MsiExec.exe /I{guid}"), ..raw("App") };
        let c = command(&r, |_| false).unwrap();
        assert!(c.file.to_ascii_lowercase().ends_with(r"\system32\msiexec.exe"));
        assert_eq!(c.args, format!("/x{guid}"), "/I would only open the change dialog");
        let not_guid = Raw { key: "App".into(), windows_installer: true, ..raw("App") };
        assert_eq!(command(&not_guid, |_| true).unwrap().file, r"C:\Program Files\App\uninst.exe");
        assert!(!is_guid("{12345678-ABCD-ef01-2345-6789ABCDEF0Z}"));
    }

    #[test]
    fn a_missing_uninstaller_is_not_offered() {
        assert!(command(&raw("App"), |_| false).is_none());
        assert!(command(&Raw { uninstall: String::new(), ..raw("App") }, |_| true).is_none());
        let c = command(&raw("App"), |f| f == r"C:\Program Files\App\uninst.exe").unwrap();
        assert_eq!(c.args, "/S");
    }

    #[test]
    fn commands_split_into_program_and_arguments() {
        let sys = std::env::var("SystemRoot").unwrap().to_ascii_lowercase();
        let (f, a) = split_command(r#""C:\Program Files\Nope App\un install.exe" /uninstall --x="a b""#);
        assert_eq!((f.as_str(), a.as_str()), (r"C:\Program Files\Nope App\un install.exe", r#"/uninstall --x="a b""#));
        let (f, a) = split_command(r"C:\Program Files\Nope App\uninst.exe /S");
        assert_eq!((f.as_str(), a.as_str()), (r"C:\Program Files\Nope App\uninst.exe", "/S"));
        let (f, a) = split_command(r"rundll32.exe dfshim.dll,ShArpMaintain App.application");
        assert_eq!((f.to_ascii_lowercase(), a.as_str()), (format!(r"{sys}\system32\rundll32.exe"), "dfshim.dll,ShArpMaintain App.application"));
        let (f, a) = split_command(r"C:\Nope\uninst.exe");
        assert_eq!((f.as_str(), a.as_str()), (r"C:\Nope\uninst.exe", ""));
    }

    /// A stand-in uninstaller, against a stand-in entry under HKCU\Software\argus-test.
    fn fake_key(tag: &str) -> String {
        format!(r"HKCU:\Software\argus-test {} {tag} O'Brien", std::process::id())
    }

    fn run_fake(tag: &str, body: &str, removes: bool) -> String {
        run_fake_with(tag, "", body, removes, 1)
    }

    /// `pre` runs before the uninstaller, outside its process tree; `grace` is how long the entry gets after it exits.
    fn run_fake_with(tag: &str, pre: &str, body: &str, removes: bool, grace: u32) -> String {
        let _reg = crate::fix::registry_test_lock();
        let key = fake_key(tag);
        let dir = std::env::temp_dir().join(format!("argus-uninst-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("un install.ps1");
        let remove = if removes { format!("Remove-Item -LiteralPath {} -Recurse\n", q(&key)) } else { String::new() };
        std::fs::write(&fake, format!("{remove}{body}")).unwrap();
        let ps = std::env::var("SystemRoot").unwrap() + r"\System32\WindowsPowerShell\v1.0\powershell.exe";
        let c = Command { file: ps, args: format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\"", fake.display()) };
        let script = format!("New-Item -Path {} -Force | Out-Null\n{pre}{}", q(&key), uninstall_script_for("App", &key, &c, grace, true));
        let out = crate::fix::run_wrapped(&script);
        let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(key.trim_start_matches(r"HKCU:\"));
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn the_real_uninstaller_keeps_its_window() {
        let c = Command { file: r"C:\x\uninst.exe".into(), args: String::new() };
        assert!(!uninstall_script_for("App", r"HKCU:\x", &c, 120, false).contains("WindowStyle"), "you follow the uninstaller's own window");
    }

    #[test]
    fn finished_when_the_entry_is_gone() {
        assert_eq!(run_fake("ok", "exit 0", true), "OK\nremoved App");
        assert_eq!(run_fake("reboot", "exit 3010", true), "OK\nremoved App; Windows needs a restart to finish");
    }

    #[test]
    fn fails_when_the_entry_stays() {
        assert_eq!(run_fake("cancel", "exit 1602", false), "FAILED: App is still installed: the uninstall was cancelled");
        assert_eq!(run_fake("fail", "exit 5", false), "FAILED: App is still installed: its uninstaller was cancelled or didn't finish (exit code 5)");
    }

    #[test]
    fn waits_for_what_the_uninstaller_starts() {
        // Like NSIS: the first process starts the real uninstaller and exits at once; the entry goes later.
        let key = fake_key("child");
        let child = format!("Start-Sleep 2; Remove-Item -LiteralPath {} -Recurse", q(&key).replace('\'', "''"));
        let body = format!("Start-Process powershell.exe -NoNewWindow -ArgumentList '-NoProfile', '-Command', '{child}'\nexit 0");
        assert_eq!(run_fake("child", &body, false), "OK\nremoved App");
    }

    #[test]
    fn waits_for_a_program_the_uninstaller_handed_over_to() {
        // Like Steam already running: the uninstaller exits at once and another program removes the entry later.
        let key = fake_key("handover");
        let later = format!("Start-Sleep 3; Remove-Item -LiteralPath {} -Recurse", q(&key));
        let pre = format!(
            "$si = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{{ ShowWindow = [uint16]0 }}\nInvoke-CimMethod Win32_Process -MethodName Create -Arguments @{{ CommandLine = 'powershell.exe -NoProfile -Command \"{}\"'; ProcessStartupInformation = $si }} | Out-Null\n",
            later.replace('\'', "''")
        );
        let out = run_fake_with("handover", &pre, "exit 0", false, 30);
        assert_eq!(out, "OK\nWaiting up to 30 seconds for App to go, in case its uninstaller handed over to another program\nremoved App");
    }

    #[test]
    fn stops_waiting_once_the_entry_is_gone_even_if_something_stays_open() {
        let t = std::time::Instant::now();
        // The child outlives the check by far, so finishing well before it proves argus didn't wait for it, even on a busy PC.
        let body = "Start-Process powershell.exe -NoNewWindow -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 60'\nexit 0";
        assert_eq!(run_fake("open", body, true), "OK\nremoved App");
        assert!(t.elapsed().as_secs() < 45, "took {:?}", t.elapsed());
    }
}
