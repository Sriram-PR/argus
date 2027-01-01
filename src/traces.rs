//! What an uninstalled program left behind: folders, firewall rules, scheduled tasks, services,
//! startup entries and shortcuts. Everything but a folder named like the program has to point inside
//! its install folder, and that folder has to be the program's own.

use crate::autoruns::program_path;
use crate::checks::expand_env;
use crate::leftovers::{self, norm};
use crate::programs::Program;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    FirewallRule,
    Task,
    Service,
    Startup,
    Shortcut,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Folder => "Folder",
            Kind::FirewallRule => "Firewall rule",
            Kind::Task => "Scheduled task",
            Kind::Service => "Service",
            Kind::Startup => "Startup entry",
            Kind::Shortcut => "Shortcut",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Trace {
    pub kind: Kind,
    /// What people read: a rule's or task's name, a folder's or shortcut's path.
    pub name: String,
    /// The path it points to, or the folder itself.
    pub path: String,
    /// What identifies it to remove: the rule's id, the task's path and name, the service's name,
    /// the Run key and value, or the file or folder path.
    pub id: String,
    pub admin: bool,
    pub bytes: u64,
}

/// Folders BCU never treats as one program's (UninstallToolsGlobalConfig.DirectoryNameBlacklist).
const SHARED: &[&str] = &[
    "microsoft",
    "microsoftgames",
    "temp",
    "programs",
    "common",
    "commonfiles",
    "clients",
    "downloads",
    "desktop",
    "internetexplorer",
    "windows",
    "windowsnt",
    "windowsphotoviewer",
    "windowsmail",
    "windowsdefender",
    "windowsmediaplayer",
    "uninstallinformation",
    "referenceassemblies",
    "installshieldinstallationinformation",
    "installer",
    "winsxs",
    "windowsapps",
    "directx",
    "directxredist",
];

/// A path as argus compares it: variables expanded, quotes and `\??\` gone, lowercase, no trailing `\`.
pub fn clean(p: &str) -> String {
    expand_env(p.trim()).trim_matches('"').trim_start_matches(r"\??\").trim_end_matches('\\').to_lowercase()
}

pub fn inside(path: &str, root: &str) -> bool {
    let (p, r) = (clean(path), clean(root));
    !r.is_empty() && (p == r || p.starts_with(&format!("{r}\\")))
}

/// Folders that hold many programs' files or Windows itself, so never one program's install folder.
fn system_roots() -> Vec<String> {
    let mut v: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "APPDATA", "LOCALAPPDATA", "USERPROFILE", "PUBLIC", "SystemRoot", "SystemDrive"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|p| clean(&p))
        .collect();
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(clean(&format!(r"{l}\Programs")));
    }
    if let Some(users) = std::env::var("USERPROFILE").ok().and_then(|u| std::path::Path::new(&u).parent().map(|p| p.display().to_string())) {
        v.push(clean(&users));
    }
    v
}

/// The install folder to look inside, or None when it isn't safely the program's alone: empty, a drive,
/// a folder of many programs or of Windows, a shared name, or a folder another installed program is in.
pub fn own_folder(location: &str, system: &[String], others: &[String]) -> Option<String> {
    let root = clean(location);
    let path = std::path::Path::new(&root);
    if root.len() < 4 || !path.is_absolute() {
        return None;
    }
    if system.contains(&root) || system.iter().filter(|s| s.contains("windows")).any(|w| inside(&root, w)) {
        return None;
    }
    let name = path.file_name().map(|n| norm(&n.to_string_lossy())).unwrap_or_default();
    if name.is_empty() || SHARED.contains(&name.as_str()) || leftovers::WINDOWS_OWN.contains(&name.as_str()) {
        return None;
    }
    if others.iter().any(|o| inside(o, &root)) {
        return None;
    }
    Some(root)
}

/// The program's name without a trailing version ("Core Temp 1.18.1" → "coretemp"), for folder names.
pub fn name_key(name: &str) -> String {
    let before = name.split('(').next().unwrap_or(name);
    let words: Vec<&str> = before.split_whitespace().collect();
    let version = |w: &str| {
        let w = w.trim_start_matches(['v', 'V']);
        w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    let keep = words.iter().rposition(|w| !version(w)).map(|i| i + 1).unwrap_or(words.len());
    norm(&words[..keep].join(" "))
}

#[derive(Deserialize, Default)]
struct Shell {
    #[serde(default)]
    tasks: Vec<ShellTask>,
    #[serde(default)]
    links: Vec<Link>,
}

#[derive(Deserialize)]
struct ShellTask {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Path")]
    path: String,
    #[serde(rename = "Exec", default)]
    exec: Vec<String>,
}

#[derive(Deserialize)]
struct Link {
    #[serde(rename = "Path")]
    path: String,
    #[serde(rename = "Target", default)]
    target: String,
}

/// Scheduled tasks outside \Microsoft\ and where shortcuts in the Start menu and on the desktops point.
const SHELL_SCRIPT: &str = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
$tasks = @(Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\Microsoft\*' } | ForEach-Object {
    @{ Name = $_.TaskName; Path = "$($_.TaskPath)"; Exec = @($_.Actions | Where-Object Execute | ForEach-Object { "$($_.Execute)" }) }
})
$sh = New-Object -ComObject WScript.Shell
$dirs = @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('CommonPrograms'))
$tops = @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('CommonDesktopDirectory'))
$files = @($dirs | Where-Object { $_ } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Filter *.lnk -Recurse -File -ErrorAction SilentlyContinue }) + @($tops | Where-Object { $_ } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Filter *.lnk -File -ErrorAction SilentlyContinue })
$links = @($files | ForEach-Object { @{ Path = $_.FullName; Target = "$($sh.CreateShortcut($_.FullName).TargetPath)" } })
ConvertTo-Json -Compress -Depth 4 @{ tasks = $tasks; links = $links }"#;

fn shell() -> Shell {
    crate::maint::powershell_json(SHELL_SCRIPT, std::time::Duration::from_secs(60)).unwrap_or_default()
}

/// One field of a firewall rule string (`v2.33|Action=Allow|App=C:\x.exe|Name=X|`).
pub fn rule_field<'a>(rule: &'a str, field: &str) -> Option<&'a str> {
    rule.split('|').find_map(|f| f.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(field)).map(|(_, v)| v))
}

/// Rules in the firewall's own store only; Store-app, service-hardening and Group Policy rules live elsewhere.
fn firewall(root: &str, out: &mut Vec<Trace>) {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(k) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules", KEY_READ) else { return };
    for (id, v) in k.enum_values().flatten() {
        let rule = v.to_string();
        let Some(app) = rule_field(&rule, "App") else { continue };
        if inside(app, root) {
            let name = rule_field(&rule, "Name").filter(|n| !n.starts_with('@')).unwrap_or(&id).to_string();
            out.push(Trace { kind: Kind::FirewallRule, name, path: expand_env(app), id, admin: true, bytes: 0 });
        }
    }
}

/// Programs' own services only: not drivers, not per-user service templates, not Windows'.
fn services(root: &str, out: &mut Vec<Trace>) {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(all) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ) else { return };
    for name in all.enum_keys().flatten() {
        let Ok(k) = all.open_subkey_with_flags(&name, KEY_READ) else { continue };
        let ty = k.get_value::<u32, _>("Type").unwrap_or(0);
        if ty & 0x30 == 0 || ty & 0x40 != 0 {
            continue;
        }
        let image = program_path(&k.get_value::<String, _>("ImagePath").unwrap_or_default());
        let dll = k.open_subkey_with_flags("Parameters", KEY_READ).and_then(|p| p.get_value::<String, _>("ServiceDll")).map(|d| expand_env(&d)).unwrap_or_default();
        if let Some(path) = [image, dll].into_iter().find(|p| !p.is_empty() && inside(p, root)) {
            let shown = k.get_value::<String, _>("DisplayName").ok().filter(|d| !d.starts_with('@')).unwrap_or_else(|| name.clone());
            out.push(Trace { kind: Kind::Service, name: shown, path, id: name, admin: true, bytes: 0 });
        }
    }
}

fn startup(root: &str, out: &mut Vec<Trace>) {
    use crate::startup::Place;
    for e in crate::startup::list() {
        // Startup-folder shortcuts are found with the other shortcuts.
        let Place::Run(hive) = e.place else { continue };
        let path = program_path(&e.command);
        if inside(&path, root) {
            out.push(Trace { kind: Kind::Startup, admin: e.admin(), id: format!(r"{hive}\{}", e.name), name: e.name, path, bytes: 0 });
        }
    }
}

fn from_shell(s: &Shell, root: &str, out: &mut Vec<Trace>) {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    for t in &s.tasks {
        if let Some(exe) = t.exec.iter().find(|e| inside(&program_path(e), root)) {
            let id = format!("{}{}", t.path, t.name);
            out.push(Trace { kind: Kind::Task, name: id.clone(), path: program_path(exe), id, admin: true, bytes: 0 });
        }
    }
    for l in &s.links {
        if !l.target.is_empty() && inside(&l.target, root) {
            out.push(Trace { kind: Kind::Shortcut, name: l.path.clone(), path: l.target.clone(), id: l.path.clone(), admin: !inside(&l.path, &home), bytes: 0 });
        }
    }
}

/// Folders in AppData and ProgramData named like the program, or `Publisher\Program`, that no installed
/// program claims. Run after the uninstall, so the program itself no longer counts as installed.
fn named_folders(p: &Program, root: Option<&str>, out: &mut Vec<Trace>) {
    let key = name_key(&p.name);
    if key.len() <= 4 {
        return;
    }
    let publisher = norm(&p.publisher);
    let used = leftovers::in_use();
    let roots: Vec<std::path::PathBuf> = ["APPDATA", "LOCALAPPDATA", "ProgramData"].iter().filter_map(|k| std::env::var_os(k).map(Into::into)).collect();
    let mut found: Vec<std::path::PathBuf> = vec![];
    for base in roots {
        for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let n = norm(&e.file_name().to_string_lossy());
            if n == key {
                found.push(e.path());
            } else if publisher.len() > 4 && n == publisher {
                found.extend(
                    std::fs::read_dir(e.path()).into_iter().flatten().flatten().filter(|s| s.file_type().is_ok_and(|t| t.is_dir()) && norm(&s.file_name().to_string_lossy()) == key).map(|s| s.path()),
                );
            }
        }
    }
    for dir in found {
        let shown = dir.display().to_string();
        if root.is_some_and(|r| inside(&shown, r)) || leftovers::is_used(&dir, &dir.file_name().unwrap_or_default().to_string_lossy(), &used) {
            continue;
        }
        use std::os::windows::fs::MetadataExt;
        if std::fs::metadata(&dir).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            continue;
        }
        out.push(Trace { kind: Kind::Folder, admin: leftovers::needs_admin(&dir), bytes: leftovers::size_of(&dir), name: shown.clone(), path: shown.clone(), id: shown });
    }
}

/// Everything `p` left behind, given the install folders of the programs still installed.
pub fn find(p: &Program, others: &[String]) -> Vec<Trace> {
    let root = own_folder(&p.location, &system_roots(), others);
    let mut out = vec![];
    if let Some(r) = &root {
        let dir = std::path::Path::new(&p.location);
        if dir.is_dir() {
            let shown = dir.display().to_string();
            out.push(Trace { kind: Kind::Folder, admin: leftovers::needs_admin(dir), bytes: leftovers::size_of(dir), name: shown.clone(), path: shown.clone(), id: shown });
        }
        firewall(r, &mut out);
        services(r, &mut out);
        startup(r, &mut out);
        from_shell(&shell(), r, &mut out);
    }
    named_folders(p, root.as_deref(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_plainly() {
        assert!(inside(r#""C:\Program Files\Acme\acme.exe""#, r"C:\Program Files\Acme\"));
        assert!(inside(r"\??\C:\PROGRAM FILES\ACME\drv\x.sys", r"c:\program files\acme"));
        assert!(inside(r"C:\Program Files\Acme", r"C:\Program Files\Acme"));
        assert!(!inside(r"C:\Program Files\Acme2\acme.exe", r"C:\Program Files\Acme"), "a folder that only starts the same");
        assert!(!inside(r"C:\x.exe", ""));
        let pf = std::env::var("ProgramFiles").unwrap();
        assert!(inside(r"%ProgramFiles%\Acme\a.exe", &format!(r"{pf}\Acme")));
    }

    #[test]
    fn only_a_folder_of_the_program_alone_is_searched() {
        let system = vec![clean(r"C:\Program Files"), clean(r"C:\Program Files (x86)"), clean(r"C:\Users\Me\AppData\Local\Programs"), clean(r"C:\Windows"), clean(r"C:\Users\Me")];
        let none: Vec<String> = vec![];
        assert_eq!(own_folder(r"C:\Program Files\Acme\", &system, &none).as_deref(), Some(r"c:\program files\acme"));
        assert_eq!(own_folder(r"D:\Games\Acme", &system, &none).as_deref(), Some(r"d:\games\acme"));
        for bad in [
            "",
            "C:",
            r"C:\",
            r"D:\",
            r"C:\Program Files",
            r"C:\Program Files (x86)\",
            r"C:\Users\Me",
            r"C:\Windows\System32\Acme",
            r"C:\Users\Me\AppData\Local\Programs",
            r"C:\Program Files\Common Files",
            r"C:\Program Files (x86)\Microsoft",
            r"relative\Acme",
        ] {
            assert_eq!(own_folder(bad, &system, &none), None, "{bad}");
        }
        // Steam's folder holds the games; a game whose entry names it mustn't take Steam's traces.
        let others = vec![r"C:\Program Files (x86)\Steam".to_string(), r"C:\Program Files (x86)\Steam\steamapps\common\Game".to_string()];
        assert_eq!(own_folder(r"C:\Program Files (x86)\Steam", &system, &others), None, "another program is installed there");
        assert_eq!(own_folder(r"C:\Program Files (x86)\Steam\steamapps", &system, &others), None, "another program is installed inside it");
        assert!(own_folder(r"C:\Program Files (x86)\Steam\steamapps\common\Other", &system, &others).is_some());
    }

    #[test]
    fn versions_come_off_the_name() {
        assert_eq!(name_key("Core Temp 1.18.1"), "coretemp");
        assert_eq!(name_key("CrystalDiskInfo 9.7.2"), "crystaldiskinfo");
        assert_eq!(name_key("Notepad++ (64-bit x64)"), "notepad");
        assert_eq!(name_key("7-Zip 24.08 (x64)"), "7zip");
        assert_eq!(name_key("AWS Command Line Interface v2"), "awscommandlineinterface");
        assert_eq!(name_key("Discord"), "discord");
        assert_eq!(name_key("2048"), "2048", "a name that is only a number stays");
    }

    #[test]
    fn firewall_rule_fields() {
        let rule = r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Private|App=%ProgramFiles%\Acme\acme.exe|Name=Acme Server|Desc=x=y|";
        assert_eq!(rule_field(rule, "App"), Some(r"%ProgramFiles%\Acme\acme.exe"));
        assert_eq!(rule_field(rule, "name"), Some("Acme Server"));
        assert_eq!(rule_field(rule, "Desc"), Some("x=y"), "only the first = splits");
        assert_eq!(rule_field(rule, "Svc"), None);
    }

    #[test]
    fn tasks_and_shortcuts_pointing_inside() {
        let home = std::env::var("USERPROFILE").unwrap();
        let s = Shell {
            tasks: vec![
                ShellTask { name: "AcmeUpdate".into(), path: r"\".into(), exec: vec![r#""C:\Program Files\Acme\update.exe""#.into()] },
                ShellTask { name: "Other".into(), path: r"\Vendor\".into(), exec: vec![r"C:\Program Files\AcmeTwo\x.exe".into()] },
                ShellTask { name: "ComOnly".into(), path: r"\".into(), exec: vec![] },
            ],
            links: vec![
                Link { path: format!(r"{home}\Desktop\Acme.lnk"), target: r"C:\Program Files\Acme\acme.exe".into() },
                Link { path: r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Acme\Acme.lnk".into(), target: r"C:\Program Files\Acme\acme.exe".into() },
                Link { path: r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Web.lnk".into(), target: String::new() },
            ],
        };
        let mut out = vec![];
        from_shell(&s, r"c:\program files\acme", &mut out);
        let got: Vec<(Kind, &str, bool)> = out.iter().map(|t| (t.kind, t.id.as_str(), t.admin)).collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0], (Kind::Task, r"\AcmeUpdate", true));
        assert_eq!((got[1].0, got[1].2), (Kind::Shortcut, false), "your own desktop needs no admin");
        assert_eq!((got[2].0, got[2].2), (Kind::Shortcut, true), "the shared Start menu does");
    }

    /// Read-only look at this PC: what each installed program would leave, were it gone. Run by hand:
    /// cargo test traces::tests::this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_pc() {
        let all = crate::programs::list();
        let s = shell();
        println!("{} tasks, {} shortcuts", s.tasks.len(), s.links.len());
        for p in &all {
            let others: Vec<String> = all.iter().filter(|o| o.key != p.key).map(|o| o.location.clone()).filter(|l| !l.is_empty()).collect();
            let Some(root) = own_folder(&p.location, &system_roots(), &others) else { continue };
            let mut out = vec![];
            firewall(&root, &mut out);
            services(&root, &mut out);
            startup(&root, &mut out);
            from_shell(&s, &root, &mut out);
            if !out.is_empty() {
                println!("{} ({root})", p.name);
                for t in out {
                    println!("    {}: {} -> {}", t.kind.label(), t.name, t.path);
                }
            }
        }
    }
}
