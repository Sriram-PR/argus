//! Removes argus from this PC: what it registered for the account, its data folder and the exe.
//! What it changed in Windows (tweaks, apps removed, startup apps and tasks turned off) stays as it is.

use std::path::Path;

/// What goes, in the words the confirmation shows.
pub fn what_goes(exe: &Path, data: &Path) -> Vec<String> {
    vec![
        "Start with Windows and the Start menu shortcut".into(),
        "argus's notification and link registration for your account".into(),
        format!("Its settings, checks, log and tweak backups: {} (to the Recycle Bin)", data.display()),
        format!("The app itself: {} (to the Recycle Bin), and its folder if nothing else is in it", exe.display()),
    ]
}

/// Takes out the registry entries and the Start menu shortcut now, then starts a hidden PowerShell that waits
/// for argus to exit and moves the exe and the data folder to the Recycle Bin. The caller exits right after.
pub fn start(start_menu_link: &Path) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(k) = hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", winreg::enums::KEY_SET_VALUE) {
        let _ = k.delete_value("argus");
    }
    let _ = hkcu.delete_subkey_all(r"Software\Classes\AppUserModelId\argus");
    let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{}", crate::notify::PROTOCOL));
    let _ = std::fs::remove_file(start_menu_link);
    crate::state::log("INFO", "Uninstalling argus");
    crate::checks::powershell().args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script(&exe, &crate::config::data_dir())]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Only the argus processes started from this exe are waited for and then stopped, so another copy, say a
/// build being worked on, keeps running.
fn script(exe: &Path, data: &Path) -> String {
    let q = |p: &Path| crate::fix::q(&p.display().to_string());
    format!(
        r#"$exe = {exe}
$data = {data}
Add-Type -AssemblyName Microsoft.VisualBasic
$mine = {{ Get-Process argus -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq $exe }} }}
for ($i = 0; $i -lt 20 -and (& $mine); $i++) {{ Start-Sleep -Milliseconds 500 }}
& $mine | Stop-Process -Force
Start-Sleep 1
foreach ($f in @($exe, [IO.Path]::ChangeExtension($exe, '.old.exe'), "$exe.new")) {{
    if (Test-Path -LiteralPath $f) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($f, 'OnlyErrorDialogs', 'SendToRecycleBin') }}
}}
if (Test-Path -LiteralPath $data) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($data, 'OnlyErrorDialogs', 'SendToRecycleBin') }}
$dir = Split-Path -LiteralPath $exe
if (-not @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue).Count) {{ Remove-Item -LiteralPath $dir -ErrorAction SilentlyContinue }}"#,
        exe = q(exe),
        data = q(data),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_parses_and_only_recycles() {
        let s = script(Path::new(r"C:\Users\It's me\Tools\argus\argus.exe"), Path::new(r"C:\Users\It's me\AppData\Local\argus"));
        assert!(s.contains(r"$exe = 'C:\Users\It''s me\Tools\argus\argus.exe'"), "{s}");
        assert!(!s.contains("Remove-Item -LiteralPath $data") && !s.contains("Remove-Item -LiteralPath $exe"), "nothing of argus's is deleted for good: {s}");
        assert!(s.contains("$_.Path -eq $exe"), "only this copy is stopped: {s}");
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", crate::fix::q(&s));
        assert!(crate::fix::run_wrapped(&check).starts_with("OK"));
    }
}
