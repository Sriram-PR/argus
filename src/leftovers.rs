use crate::time::Time;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Leftover {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: Option<Time>,
}

/// Windows' own folders, which no uninstall entry names.
pub const WINDOWS_OWN: &[&str] = &[
    "packages",
    "comms",
    "connecteddevicesplatform",
    "crashdumps",
    "d3dscache",
    "placeholdertilelogofolder",
    "publishers",
    "toastnotificationmanagercompat",
    "virtualstore",
    "microsoft",
    "temp",
    "programs",
    "common",
    "softwaredistribution",
    "ssh",
    "usoprivate",
    "usoshared",
    "whesvc",
    "commonfiles",
    "dotnet",
    "internetexplorer",
    "modifiablewindowsapps",
    "msbuild",
    "referenceassemblies",
    "uninstallinformation",
    "windowsdefender",
    "windowsmail",
    "windowsmediaplayer",
    "windowsnt",
    "windowsphotoviewer",
    "windowssidebar",
    "windowspowershell",
    "windowsapps",
    "windowskits",
    "wsl",
    "applicationdata",
    "history",
    "squirreltemp",
    "downloadedinstallations",
    "speech",
    "regid199106commicrosoft",
    "config",
    "local",
    "cache",
];

pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

pub fn roots() -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut r = vec![];
    if let Some(p) = env("APPDATA") {
        r.push(p);
    }
    if let Some(p) = env("LOCALAPPDATA") {
        r.push(p.join("Programs"));
        r.push(p);
    }
    for k in ["ProgramData", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(p) = env(k) {
            r.push(p);
        }
    }
    r
}

pub struct InUse {
    pub paths: Vec<String>,
    names: Vec<String>,
}

pub fn in_use() -> InUse {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    let mut paths = vec![];
    let mut names = vec![];
    let lower_path = |s: &str| s.trim().trim_matches('"').split(',').next().unwrap_or("").to_lowercase();
    for (hive, flag) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)] {
        let Ok(k) = winreg::RegKey::predef(hive).open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Uninstall", KEY_READ | flag) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(e) = k.open_subkey_with_flags(&sub, KEY_READ | flag) else { continue };
            let Ok(name) = e.get_value::<String, _>("DisplayName") else { continue };
            names.push(norm(&name));
            if let Ok(p) = e.get_value::<String, _>("Publisher") {
                names.push(norm(&p));
            }
            for v in ["InstallLocation", "DisplayIcon", "UninstallString"] {
                if let Ok(p) = e.get_value::<String, _>(v) {
                    paths.push(lower_path(&p));
                }
            }
        }
    }
    for d in crate::maint::drivers() {
        names.push(norm(&d.provider));
        names.push(norm(&d.name));
    }
    for s in crate::autoruns::services() {
        paths.push(s.exe.to_lowercase());
    }
    if let Some(p) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&p).map(|p| p.display().to_string().to_lowercase()));
    }
    paths.extend(running_programs());
    names.retain(|n| n.len() >= 3);
    InUse { paths, names }
}

/// Full paths of running programs, lowercase.
pub fn running_programs() -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, MAX_PATH};
    use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut pids = vec![0u32; 4096];
    let mut used = 0u32;
    if unsafe { EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut used) } == 0 {
        return vec![];
    }
    let mut out = vec![];
    for &pid in &pids[..used as usize / 4] {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            continue;
        }
        let mut buf = [0u16; MAX_PATH as usize * 2];
        let mut len = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) } != 0 {
            out.push(String::from_utf16_lossy(&buf[..len as usize]).to_lowercase());
        }
        unsafe { CloseHandle(h) };
    }
    out
}

pub fn is_used(dir: &Path, name: &str, u: &InUse) -> bool {
    let full = format!("{}\\", dir.display()).to_lowercase();
    let bare = dir.display().to_string().to_lowercase();
    if u.paths.iter().any(|p| p.starts_with(&full) || *p == bare) {
        return true;
    }
    let n = norm(name);
    // Short program names inside long folder names ("Steam" in "SteamLibrary") need at least 5 letters.
    u.names.iter().any(|p| p.contains(&n) || (n.len() >= 5 && p.len() >= 5 && n.contains(p.as_str())))
}

pub fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                use std::os::windows::fs::MetadataExt;
                // Skip junctions and symlinks so the size isn't counted twice or walked out of the folder.
                if md.file_attributes() & 0x400 == 0 {
                    stack.push(e.path());
                }
            } else {
                total += md.len();
            }
        }
    }
    total
}

pub fn scan(ignored: &[String]) -> Vec<Leftover> {
    let u = in_use();
    let mut dirs: Vec<PathBuf> = vec![];
    for root in roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(e.path());
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        if let Ok(rd) = std::fs::read_dir(&home) {
            dirs.extend(rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
        }
    }
    let own = crate::config::data_dir();
    dirs.retain(|d| *d != own);
    let mut out = vec![];
    for dir in dirs {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let n = norm(&name);
        if n.len() < 3 || WINDOWS_OWN.contains(&n.as_str()) || ignored.iter().any(|i| i.eq_ignore_ascii_case(&dir.display().to_string())) {
            continue;
        }
        use std::os::windows::fs::MetadataExt;
        let Ok(md) = std::fs::metadata(&dir) else { continue };
        if md.file_attributes() & 0x400 != 0 || is_used(&dir, &name, &u) {
            continue;
        }
        let modified = md.modified().ok().and_then(Time::from_system);
        out.push(Leftover { bytes: size_of(&dir), path: dir, modified });
    }
    out.sort_by_key(|l| std::cmp::Reverse(l.bytes));
    out
}

/// The first line of both scripts: the folder as a literal PowerShell string.
fn target_line(path: &Path) -> String {
    format!("$target = '{}'", path.display().to_string().replace('\'', "''"))
}

/// Moves a folder to the Recycle Bin, so a wrong guess can be undone.
pub fn delete_script(path: &Path) -> String {
    format!(
        "{}\nAdd-Type -AssemblyName Microsoft.VisualBasic\n[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($target, 'OnlyErrorDialogs', 'SendToRecycleBin')\n'moved to the Recycle Bin'",
        target_line(path)
    )
}

pub fn restore_script(path: &Path) -> String {
    format!(
        "{}\n$rb = (New-Object -ComObject Shell.Application).Namespace(10)\n$item = @($rb.Items() | Where-Object {{ (Join-Path $_.ExtendedProperty('System.Recycle.DeletedFrom') $_.Name) -eq $target }}) | Select-Object -Last 1\nif (-not $item) {{ throw 'not in the Recycle Bin any more' }}\n$item.InvokeVerb('undelete')\nStart-Sleep -Milliseconds 500\nif (-not (Test-Path -LiteralPath $target)) {{ throw 'Windows did not restore it' }}\n'restored'",
        target_line(path)
    )
}

/// Folders outside your own profile folder need admin to move.
pub fn needs_admin(path: &Path) -> bool {
    !is_under(path, &std::env::var("USERPROFILE").unwrap_or_default())
}

fn is_under(path: &Path, home: &str) -> bool {
    let home = home.trim_end_matches('\\').to_lowercase();
    let p = path.display().to_string().to_lowercase();
    !home.is_empty() && (p == home || p.starts_with(&format!("{home}\\")))
}

pub fn human_size(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Characters a folder name can have that PowerShell would otherwise read as quotes, variables, escapes or wildcards.
    const AWKWARD: &str = "App's [1] $HOME $(Remove-Item x) `n ü 日本";

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1024), "1 KB");
        assert_eq!(human_size(3 * 1024 * 1024), "3 MB");
        assert_eq!(human_size(5 * (1u64 << 30) / 2), "2.5 GB");
    }

    #[test]
    fn names_match_installed_programs() {
        let u = InUse { paths: vec![r"c:\program files\foo\foo.exe".into(), r"c:\tools\bar".into()], names: vec![norm("Valve Corporation"), norm("Steam"), norm("Git")] };
        assert!(is_used(Path::new(r"C:\Program Files\Foo"), "Foo", &u));
        assert!(!is_used(Path::new(r"C:\Program Files\Fo"), "Fo", &u), "a path only sharing the start of a name doesn't count");
        assert!(is_used(Path::new(r"C:\Tools\Bar"), "Bar", &u), "a folder on PATH is in use");
        assert!(is_used(Path::new(r"C:\x\Steam"), "Steam", &u));
        assert!(is_used(Path::new(r"C:\x\SteamLibrary"), "SteamLibrary", &u));
        assert!(!is_used(Path::new(r"C:\x\digital"), "digital", &u), "names under 5 letters only match whole");
        assert!(!is_used(Path::new(r"C:\x\ghidra"), "ghidra", &u));
    }

    #[test]
    fn admin_is_needed_outside_the_profile_folder() {
        let home = r"C:\Users\Me";
        assert!(is_under(Path::new(r"C:\Users\me\AppData\Roaming\Old"), home));
        assert!(is_under(Path::new(r"C:\Users\Me\.kube"), &format!("{home}\\")));
        assert!(!is_under(Path::new(r"C:\Users\Me2\AppData\Old"), home), "another account whose name starts the same");
        assert!(!is_under(Path::new(r"C:\ProgramData\Old"), home));
        assert!(!is_under(Path::new(r"C:\Program Files\Old"), ""), "no known profile folder means asking for admin");
        assert!(is_under(Path::new(r"C:\Users\Ünïcode\x"), r"C:\Users\üNÏcode"));
    }

    #[test]
    fn scripts_name_the_exact_folder() {
        let dir = std::env::temp_dir().join(AWKWARD);
        for s in [delete_script(&dir), restore_script(&dir)] {
            let first = s.lines().next().unwrap();
            assert_eq!(crate::fix::run_wrapped(&format!("{first}\nWrite-Output $target")), format!("OK\n{}", dir.display()));
        }
        let d = delete_script(&dir);
        assert!(d.contains("DeleteDirectory($target, 'OnlyErrorDialogs', 'SendToRecycleBin')"), "a deleted folder can always be restored: {d}");
        assert_eq!(d.matches("$target").count(), 2, "the folder is the only thing deleted: {d}");
    }

    // The Recycle Bin swapped for a stand-in, so nothing real is touched.
    #[test]
    fn restore_picks_the_item_deleted_from_that_exact_folder() {
        let root = std::env::temp_dir().join(format!("argus-restore-{} O'Brien [ü]", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join(AWKWARD);
        let lit = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
        let fake = |items: &str| {
            format!(
                "function Fake($from, $name, $id) {{\n    $o = [pscustomobject]@{{ Name = $name; From = $from; Id = $id }}\n    $o | Add-Member ScriptMethod ExtendedProperty {{ param($p) $this.From }}\n    $o | Add-Member ScriptMethod InvokeVerb {{ param($v) [IO.Directory]::CreateDirectory((Join-Path $this.From $this.Name)) | Out-Null; Write-Output \"chose $($this.Id) to $v\" }}\n    $o\n}}\n$fake = [pscustomobject]@{{}}\n$fake | Add-Member ScriptMethod Items {{ @({items}) }}\n"
            )
        };
        let script = restore_script(&target);
        let real = "(New-Object -ComObject Shell.Application).Namespace(10)";
        assert!(script.contains(real));
        let name = lit(Path::new(AWKWARD));
        let items =
            format!("(Fake {r} ({name} + '2') 1), (Fake {other} {name} 2), (Fake {r} {name} 3), (Fake {r} {name} 4), (Fake {r} 'Other' 5)", r = lit(&root), other = lit(&root.join("elsewhere")),);
        let text = crate::fix::run_wrapped(&(fake(&items) + &script.replace(real, "$fake")));
        assert_eq!(text, "OK\nchose 4 to undelete\nrestored");
        assert!(target.is_dir() && !root.join("elsewhere").exists());
        std::fs::remove_dir(&target).unwrap();
        let items = format!("(Fake {} ({name} + '2') 1)", lit(&root));
        let text = crate::fix::run_wrapped(&(fake(&items) + &script.replace(real, "$fake")));
        assert_eq!(text, "FAILED: not in the Recycle Bin any more");
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn size_skips_junctions() {
        let root = std::env::temp_dir().join(format!("argus-size-{}", std::process::id()));
        let (own, other) = (root.join("own"), root.join("other"));
        std::fs::create_dir_all(own.join("sub")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(own.join("a.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(own.join("sub").join("b.bin"), vec![0u8; 20]).unwrap();
        std::fs::write(other.join("big.bin"), vec![0u8; 1000]).unwrap();
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, so a test run without a console doesn't flash one.
        let st = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(own.join("link")).arg(&other).creation_flags(0x0800_0000).output().unwrap();
        assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stdout));
        assert_eq!(size_of(&own), 120);
        let _ = std::fs::remove_dir_all(&root);
    }
}
