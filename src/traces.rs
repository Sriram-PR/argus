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
    /// A program's own file, such as a portable app's .exe.
    File,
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
            Kind::File => "Program file",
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
    under(&clean(path), &clean(root))
}

/// `inside` for paths already through `clean`, for loops over many of them.
pub fn under(p: &str, r: &str) -> bool {
    !r.is_empty() && (p == r || (p.len() > r.len() && p.starts_with(r) && p.as_bytes()[r.len()] == b'\\'))
}

/// Folders that hold many programs' files or Windows itself, so never one program's install folder.
pub fn system_roots() -> Vec<String> {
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
fn firewall(m: &dyn Fn(&str) -> bool, out: &mut Vec<Trace>) {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(k) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules", KEY_READ) else { return };
    for (id, v) in k.enum_values().flatten() {
        let rule = v.to_string();
        let Some(app) = rule_field(&rule, "App") else { continue };
        if m(app) {
            let name = rule_field(&rule, "Name").filter(|n| !n.starts_with('@')).unwrap_or(&id).to_string();
            out.push(Trace { kind: Kind::FirewallRule, name, path: expand_env(app), id, admin: true, bytes: 0 });
        }
    }
}

/// Programs' own services only: not drivers, not per-user service templates, not Windows'.
fn services(m: &dyn Fn(&str) -> bool, out: &mut Vec<Trace>) {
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
        if let Some(path) = [image, dll].into_iter().find(|p| !p.is_empty() && m(p)) {
            let shown = k.get_value::<String, _>("DisplayName").ok().filter(|d| !d.starts_with('@')).unwrap_or_else(|| name.clone());
            out.push(Trace { kind: Kind::Service, name: shown, path, id: name, admin: true, bytes: 0 });
        }
    }
}

fn startup(m: &dyn Fn(&str) -> bool, out: &mut Vec<Trace>) {
    use crate::startup::Place;
    for e in crate::startup::list() {
        // Startup-folder shortcuts are found with the other shortcuts.
        let Place::Run(hive) = e.place else { continue };
        let path = program_path(&e.command);
        if m(&path) {
            out.push(Trace { kind: Kind::Startup, admin: e.admin(), id: format!(r"{hive}\{}", e.name), name: e.name, path, bytes: 0 });
        }
    }
}

fn from_shell(s: &Shell, m: &dyn Fn(&str) -> bool, out: &mut Vec<Trace>) {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    for t in &s.tasks {
        if let Some(exe) = t.exec.iter().find(|e| m(&program_path(e))) {
            let id = format!("{}{}", t.path, t.name);
            out.push(Trace { kind: Kind::Task, name: id.clone(), path: program_path(exe), id, admin: true, bytes: 0 });
        }
    }
    for l in &s.links {
        if !l.target.is_empty() && m(&l.target) {
            out.push(Trace { kind: Kind::Shortcut, name: l.path.clone(), path: l.target.clone(), id: l.path.clone(), admin: !inside(&l.path, &home), bytes: 0 });
        }
    }
}

/// Folders in AppData and ProgramData named like the program (any of `names`), or `Publisher\Program`,
/// that no installed program claims. Run after the uninstall, so the program no longer counts as installed.
pub fn named_folders(names: &[&str], publisher: &str, root: Option<&str>, used: &leftovers::InUse, out: &mut Vec<Trace>) {
    let mut keys: Vec<String> = names.iter().map(|n| name_key(n)).filter(|k| k.len() > 4).collect();
    keys.sort();
    keys.dedup();
    if keys.is_empty() {
        return;
    }
    let publisher = norm(publisher);
    let roots: Vec<std::path::PathBuf> = ["APPDATA", "LOCALAPPDATA", "ProgramData"].iter().filter_map(|k| std::env::var_os(k).map(Into::into)).collect();
    let mut found: Vec<std::path::PathBuf> = vec![];
    for base in roots {
        for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let n = norm(&e.file_name().to_string_lossy());
            if keys.contains(&n) {
                found.push(e.path());
            } else if publisher.len() > 4 && n == publisher {
                found.extend(
                    std::fs::read_dir(e.path())
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|s| s.file_type().is_ok_and(|t| t.is_dir()) && keys.contains(&norm(&s.file_name().to_string_lossy())))
                        .map(|s| s.path()),
                );
            }
        }
    }
    for dir in found {
        let shown = dir.display().to_string();
        // argus's own data folder, where its backups are, is never one to remove.
        if inside(&shown, &crate::config::data_dir().display().to_string())
            || root.is_some_and(|r| inside(&shown, r))
            || leftovers::is_used(&dir, &dir.file_name().unwrap_or_default().to_string_lossy(), used)
        {
            continue;
        }
        use std::os::windows::fs::MetadataExt;
        if std::fs::metadata(&dir).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            continue;
        }
        out.push(Trace { kind: Kind::Folder, admin: leftovers::needs_admin(&dir), bytes: leftovers::size_of(&dir), name: shown.clone(), path: shown.clone(), id: shown });
    }
}

/// Every firewall rule, service, Run entry, task and shortcut with the program it points to, to match
/// many programs against without reading them all again.
pub fn everything() -> Vec<Trace> {
    let mut out = vec![];
    let any = |_: &str| true;
    firewall(&any, &mut out);
    services(&any, &mut out);
    startup(&any, &mut out);
    from_shell(&shell(), &any, &mut out);
    out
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
        let m = |p: &str| inside(p, r);
        firewall(&m, &mut out);
        services(&m, &mut out);
        startup(&m, &mut out);
        from_shell(&shell(), &m, &mut out);
    }
    named_folders(&[&p.name], &p.publisher, root.as_deref(), &leftovers::in_use(), &mut out);
    out
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// `HKCU\Software\...` as a PowerShell path.
fn ps_reg(p: &str) -> String {
    match p.split_once('\\') {
        Some((hive, rest)) => format!(r"{}:\{rest}", hive.to_ascii_uppercase()),
        None => p.to_string(),
    }
}

/// Where a removal's backups go: data\removed\<program>-<time>.
pub fn removal_dir(program: &str) -> std::path::PathBuf {
    let slug: String = program.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    crate::config::data_dir().join("removed").join(format!("{}-{}", slug.chars().take(40).collect::<String>(), crate::time::Time::now().format("%Y%m%d-%H%M%S")))
}

/// The StartupApproved value that goes with a shortcut in a Startup folder, as (key, value name).
fn approved_for(shortcut: &str) -> Option<(String, String)> {
    let path = std::path::Path::new(shortcut);
    let (dir, name) = (path.parent()?.display().to_string(), path.file_name()?.to_string_lossy().to_string());
    ["user", "all"].into_iter().map(crate::checks::startup_folder).find(|(folder, _)| clean(&folder.display().to_string()) == clean(&dir)).map(|(_, approved)| (approved, name))
}

/// The Start menu folders a shortcut's emptied folder may be taken from, never those folders themselves.
fn start_menus() -> Vec<String> {
    ["APPDATA", "ProgramData"].iter().filter_map(|k| std::env::var(k).ok()).map(|b| clean(&format!(r"{b}\Microsoft\Windows\Start Menu\Programs"))).collect()
}

/// The PowerShell that removes one trace and records how to put it back in `$done`.
fn remove_one(t: &Trace) -> String {
    match t.kind {
        Kind::Folder => format!(
            "$p = {p}\n[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin')\n$done.Add([pscustomobject]@{{ kind = 'Recycled'; path = $p }})",
            p = q(&t.path)
        ),
        Kind::File => format!(
            "$p = {p}\n[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin')\n$done.Add([pscustomobject]@{{ kind = 'Recycled'; path = $p }})",
            p = q(&t.path)
        ),
        Kind::Shortcut => {
            let approved = approved_for(&t.id).map(|(k, n)| format!("\n$ak = {k}; $an = {n}\n$ai = Get-Item -LiteralPath $ak -ErrorAction SilentlyContinue; $av = if ($ai) {{ $ai.GetValue($an) }}\nif ($null -ne $av) {{ Remove-ItemProperty -LiteralPath $ak -Name $an; $done.Add([pscustomobject]@{{ kind = 'Value'; key = $ak; name = $an; type = 'Binary'; data = [Convert]::ToBase64String($av) }}) }}", k = q(&ps_reg(&k)), n = q(&n))).unwrap_or_default();
            let menus = start_menus().iter().map(|m| q(m)).collect::<Vec<_>>().join(", ");
            format!(
                "$p = {p}\n[Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin')\n$done.Add([pscustomobject]@{{ kind = 'Recycled'; path = $p }}){approved}\n# A Start menu folder the shortcut leaves empty goes too, but never the Start menu itself.\n$parent = Split-Path -LiteralPath $p\nif ((@({menus}) -notcontains $parent.TrimEnd('\\').ToLower()) -and (@({menus}) | Where-Object {{ $parent.ToLower().StartsWith($_ + '\\') }}) -and -not (Get-ChildItem -LiteralPath $parent -Force)) {{\n    [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($parent, 'OnlyErrorDialogs', 'SendToRecycleBin')\n    $done.Add([pscustomobject]@{{ kind = 'Recycled'; path = $parent }})\n}}",
                p = q(&t.id)
            )
        }
        Kind::Startup => {
            let (hive, name) = t.id.split_once('\\').unwrap_or(("HKCU", &t.id));
            let (run, approved) = crate::checks::run_key(hive);
            format!(
                "$k = {run}; $n = {n}\n$item = Get-Item -LiteralPath $k\n$done.Add([pscustomobject]@{{ kind = 'Value'; key = $k; name = $n; type = \"$($item.GetValueKind($n))\"; data = $item.GetValue($n, $null, 'DoNotExpandEnvironmentNames') }})\nRemove-ItemProperty -LiteralPath $k -Name $n\n$ak = {ak}\n$ai = Get-Item -LiteralPath $ak -ErrorAction SilentlyContinue; $av = if ($ai) {{ $ai.GetValue($n) }}\nif ($null -ne $av) {{ Remove-ItemProperty -LiteralPath $ak -Name $n; $done.Add([pscustomobject]@{{ kind = 'Value'; key = $ak; name = $n; type = 'Binary'; data = [Convert]::ToBase64String($av) }}) }}",
                run = q(&ps_reg(run)),
                n = q(name),
                ak = q(&ps_reg(&approved))
            )
        }
        Kind::Task => {
            let (path, name) = t.id.rsplit_once('\\').map(|(p, n)| (format!("{p}\\"), n.to_string())).unwrap_or(("\\".into(), t.id.clone()));
            format!(
                "$tp = {tp}; $tn = {tn}\n$xml = Export-ScheduledTask -TaskPath $tp -TaskName $tn\nUnregister-ScheduledTask -TaskPath $tp -TaskName $tn -Confirm:$false\n$done.Add([pscustomobject]@{{ kind = 'Task'; path = $tp; name = $tn; xml = $xml }})",
                tp = q(&path),
                tn = q(&name)
            )
        }
        Kind::FirewallRule => format!(
            "$r = Get-NetFirewallRule -Name {id} -PolicyStore PersistentStore\n$app = $r | Get-NetFirewallApplicationFilter; $port = $r | Get-NetFirewallPortFilter; $addr = $r | Get-NetFirewallAddressFilter; $svc = $r | Get-NetFirewallServiceFilter\n$raw = (Get-Item -LiteralPath 'HKLM:\\SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy\\FirewallRules').GetValue($r.Name)\n$done.Add([pscustomobject]@{{ kind = 'Firewall'; name = $r.Name; displayName = $r.DisplayName; description = $r.Description; group = $r.Group; enabled = \"$($r.Enabled)\"; direction = \"$($r.Direction)\"; action = \"$($r.Action)\"; profile = \"$($r.Profile)\"; program = $app.Program; protocol = \"$($port.Protocol)\"; localPort = @($port.LocalPort); remotePort = @($port.RemotePort); localAddress = @($addr.LocalAddress); remoteAddress = @($addr.RemoteAddress); service = $svc.Service; raw = $raw }})\nRemove-NetFirewallRule -Name {id} -PolicyStore PersistentStore",
            id = q(&t.id)
        ),
        Kind::Service => format!(
            "$sn = {sn}\n$s = Get-CimInstance Win32_Service -Filter \"Name='$($sn.Replace(\"'\", \"\\'\"))'\"\nif (-not $s) {{ throw 'no such service' }}\n$reg = Join-Path $dir ('service-' + $sn + '.reg')\n& reg.exe export ('HKLM\\SYSTEM\\CurrentControlSet\\Services\\' + $sn) $reg /y | Out-Null\nif ($LASTEXITCODE) {{ throw 'could not back up its settings' }}\n$done.Add([pscustomobject]@{{ kind = 'Service'; name = $sn; displayName = $s.DisplayName; binPath = $s.PathName; startMode = $s.StartMode; reg = $reg }})\nif ($s.State -ne 'Stopped') {{ Stop-Service -Name $sn -Force -ErrorAction SilentlyContinue }}\n$o = & sc.exe delete $sn\n$code = $LASTEXITCODE; $global:LASTEXITCODE = 0\n# 1072: marked for deletion, gone once nothing holds it open.\nif ($code -and $code -ne 1072) {{ throw \"sc.exe delete stopped with exit code $code\" }}\n# Something still holds it open, so Windows only marks it and finishes at the next restart.\nif (Get-Service -Name $sn -ErrorAction SilentlyContinue) {{ $global:ArgusAfterRestart = $true }}",
            sn = q(&t.id)
        ),
    }
}

/// Removes the traces one by one, so one failing doesn't stop the rest. What each removal needs to be
/// put back goes to removed.json in `dir` as it happens, with restore.ps1 beside it.
pub fn remove_script(items: &[Trace], dir: &std::path::Path) -> String {
    let mut s = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic\n$dir = {d}\nNew-Item -ItemType Directory -Force -Path $dir | Out-Null\n$done = New-Object System.Collections.Generic.List[object]\n$failed = @()\nfunction Save-Done {{\n    # Retried, since an indexer or antivirus may hold the file a moment; the record matters more than speed.\n    for ($t = 0; $t -lt 5; $t++) {{ try {{ ConvertTo-Json -InputObject $done.ToArray() -Depth 6 | Set-Content -LiteralPath (Join-Path $dir 'removed.json') -Encoding UTF8; return }} catch {{ Start-Sleep -Milliseconds 200 }} }}\n    ConvertTo-Json -InputObject $done.ToArray() -Depth 6 | Set-Content -LiteralPath (Join-Path $dir 'removed.json') -Encoding UTF8\n}}\n# restore.ps1 first, so the backup can be put back even without argus.\n[IO.File]::WriteAllText((Join-Path $dir 'restore.ps1'), {r}, (New-Object System.Text.UTF8Encoding $true))\n",
        d = q(&dir.display().to_string()),
        r = q(&restore_script(dir))
    );
    for t in items {
        let label = format!("{}: {}", t.kind.label(), t.name);
        s += &format!(
            "\n# {label}\ntry {{\n    $global:ArgusAfterRestart = $false\n    & {{\n{}\n    }} | Out-Null\n    if ($global:ArgusAfterRestart) {{ \"removed \" + {l} + '; Windows finishes deleting it after a restart' }} else {{ \"removed \" + {l} }}\n}} catch {{\n    $failed += {l} + ' (' + $_.Exception.Message + ')'\n}}\nSave-Done\n",
            remove_one(t),
            l = q(&label)
        );
    }
    s += "\nif ($failed) { throw ('not removed: ' + ($failed -join '; ')) }";
    s
}

/// Puts back what removed.json in `dir` lists, newest first, and keeps in it only what couldn't be.
pub fn restore_script(dir: &std::path::Path) -> String {
    format!(
        r#"$dir = {d}
$file = Join-Path $dir 'removed.json'
# Windows PowerShell passes a JSON array on as one object; ForEach-Object splits it into its items.
$items = @(Get-Content -LiteralPath $file -Raw -Encoding UTF8 | ConvertFrom-Json | ForEach-Object {{ $_ }})
[array]::Reverse($items)
$left = New-Object System.Collections.Generic.List[object]
$failed = @()
$bin = $null
$fso = $null
# The Recycle Bin records the folder's long name, while a path can hold its short 8.3 one (C:\Users\RUNNER~1), so
# two paths count as the same folder when Windows gives both the same short name.
function Test-SameFolder($a, $b) {{
    if ($a -eq $b) {{ return $true }}
    try {{
        if (-not $script:fso) {{ $script:fso = New-Object -ComObject Scripting.FileSystemObject }}
        if ($script:fso.FolderExists($a) -and $script:fso.FolderExists($b)) {{ return $script:fso.GetFolder($a).ShortPath -eq $script:fso.GetFolder($b).ShortPath }}
    }} catch {{ }}
    $false
}}
foreach ($i in $items) {{
    try {{
        switch ($i.kind) {{
            'Recycled' {{
                # The Recycle Bin shows a shortcut's name without .lnk, as Explorer does; its own file keeps it.
                # Opened only for Recycle Bin items, so a shell that won't start can't block the registry and service ones.
                if (-not $bin) {{ $bin = (New-Object -ComObject Shell.Application).Namespace(10) }}
                $from = Split-Path -LiteralPath $i.path; $leaf = Split-Path -Leaf $i.path
                $item = @($bin.Items() | Where-Object {{ ($_.Name -eq $leaf -or ($_.Name + [IO.Path]::GetExtension($_.Path)) -eq $leaf) -and (Test-SameFolder $_.ExtendedProperty('System.Recycle.DeletedFrom') $from) }}) | Select-Object -Last 1
                if (-not $item) {{ throw 'not in the Recycle Bin any more' }}
                $item.InvokeVerb('undelete')
                for ($n = 0; $n -lt 20 -and -not (Test-Path -LiteralPath $i.path); $n++) {{ Start-Sleep -Milliseconds 100 }}
                if (-not (Test-Path -LiteralPath $i.path)) {{ throw 'Windows did not restore it' }}
                "put back $($i.path)"
            }}
            'Value' {{
                if (-not (Test-Path -LiteralPath $i.key)) {{ New-Item -Path $i.key -Force | Out-Null }}
                $data = if ($i.type -eq 'Binary') {{ [Convert]::FromBase64String($i.data) }} else {{ $i.data }}
                New-ItemProperty -LiteralPath $i.key -Name $i.name -PropertyType $i.type -Value $data -Force | Out-Null
                "put back $($i.key)\$($i.name)"
            }}
            'Task' {{
                Register-ScheduledTask -Xml $i.xml -TaskPath $i.path -TaskName $i.name | Out-Null
                "put back task $($i.path)$($i.name)"
            }}
            'Firewall' {{
                $p = @{{ Name = $i.name; DisplayName = $i.displayName; Direction = $i.direction; Action = $i.action; Profile = $i.profile; Enabled = $i.enabled }}
                if ($i.description) {{ $p.Description = $i.description }}
                if ($i.group) {{ $p.Group = $i.group }}
                if ($i.program -and $i.program -ne 'Any') {{ $p.Program = $i.program }}
                if ($i.service -and $i.service -ne 'Any') {{ $p.Service = $i.service }}
                if ($i.protocol -and $i.protocol -ne 'Any') {{ $p.Protocol = $i.protocol }}
                foreach ($f in 'localPort', 'remotePort', 'localAddress', 'remoteAddress') {{
                    $v = @($i.$f | Where-Object {{ $_ -and $_ -ne 'Any' }})
                    if ($v) {{ $p[$f] = $v }}
                }}
                New-NetFirewallRule @p | Out-Null
                "put back firewall rule $($i.displayName)"
            }}
            'Service' {{
                if (Get-Service -Name $i.name -ErrorAction SilentlyContinue) {{ throw 'it is still there, waiting to be deleted; restart Windows and try again' }}
                $start = switch ($i.startMode) {{ 'Auto' {{ 'Automatic' }} 'Disabled' {{ 'Disabled' }} default {{ 'Manual' }} }}
                New-Service -Name $i.name -BinaryPathName $i.binPath -DisplayName $i.displayName -StartupType $start | Out-Null
                # reg.exe reports success on stderr, which PowerShell 5.1 would turn into a stopping error; its exit code decides.
                $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
                & reg.exe import $i.reg 2>&1 | Out-Null
                $code = $LASTEXITCODE; $global:LASTEXITCODE = 0; $ErrorActionPreference = $eap
                if ($code) {{ throw 'recreated, but its other settings did not come back' }}
                "put back service $($i.name)"
            }}
        }}
    }} catch {{
        $left.Add($i)
        $failed += "$($i.kind) $($i.path)$($i.name): $($_.Exception.Message)"
    }}
}}
if ($left.Count) {{
    $back = $left.ToArray(); [array]::Reverse($back)
    ConvertTo-Json -InputObject $back -Depth 6 | Set-Content -LiteralPath $file -Encoding UTF8
    throw ('not put back: ' + ($failed -join '; '))
}}
Rename-Item -LiteralPath $file -NewName ('restored-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.json')"#,
        d = q(&dir.display().to_string())
    )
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
        from_shell(&s, &|p| inside(p, r"c:\program files\acme"), &mut out);
        let got: Vec<(Kind, &str, bool)> = out.iter().map(|t| (t.kind, t.id.as_str(), t.admin)).collect();
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0], (Kind::Task, r"\AcmeUpdate", true));
        assert_eq!((got[1].0, got[1].2), (Kind::Shortcut, false), "your own desktop needs no admin");
        assert_eq!((got[2].0, got[2].2), (Kind::Shortcut, true), "the shared Start menu does");
    }

    fn trace(kind: Kind, id: &str) -> Trace {
        Trace { kind, name: id.into(), path: id.into(), id: id.into(), admin: false, bytes: 0 }
    }

    fn parses(script: &str) {
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e) {{ throw ($e -join '; ') }}", q(script));
        assert_eq!(crate::fix::run_wrapped(&check), "OK", "{script}");
    }

    #[test]
    fn every_kind_removes_and_restores_with_valid_powershell() {
        let dir = std::env::temp_dir().join("argus-parse O'Brien");
        let all = [
            trace(Kind::Folder, r"C:\Program Files\Acme O'Brien"),
            trace(Kind::Shortcut, r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Acme\Acme.lnk"),
            trace(Kind::Startup, r"HKLM32\Acme's [x]"),
            trace(Kind::Task, r"\Acme\Update 'x'"),
            trace(Kind::FirewallRule, "{9505EE0C-1111-2222-3333-444455556666}"),
            trace(Kind::Service, "AcmeSvc"),
            trace(Kind::File, r"C:\Users\Me\Downloads\Acme O'Brien.exe"),
        ];
        parses(&remove_script(&all, &dir));
        parses(&restore_script(&dir));
    }

    /// Removes with `remove`, checks with `gone`, restores, checks with `back`; `swap` points the script at test keys.
    fn round_trip(items: &[Trace], swap: &[(String, String)], gone: impl Fn(), back: impl Fn()) {
        let dir = std::env::temp_dir().join(format!("argus-removed-{}-{}", std::process::id(), items[0].name.len()));
        let mut remove = remove_script(items, &dir);
        let mut restore = restore_script(&dir);
        for (from, to) in swap {
            assert!(remove.contains(from.as_str()), "the script no longer names {from}");
            remove = remove.replace(from.as_str(), to);
            restore = restore.replace(from.as_str(), to);
        }
        let out = crate::fix::run_wrapped(&remove);
        assert!(out.starts_with("OK"), "{out}");
        let saved = std::fs::read_to_string(dir.join("restore.ps1")).unwrap();
        assert_eq!(saved.trim_start_matches('\u{feff}'), restore_script(&dir), "restore.ps1 is saved beside the backup");
        gone();
        let out = crate::fix::run_wrapped(&restore);
        assert_eq!(out.lines().next(), Some("OK"), "{out}");
        back();
        assert!(!dir.join("removed.json").exists(), "a full restore renames the list");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn short_path(p: &std::path::Path) -> std::path::PathBuf {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut buf = vec![0u16; 1024];
        let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return p.to_path_buf();
        }
        std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]))
    }

    #[test]
    fn folders_and_shortcuts_go_to_the_recycle_bin_and_come_back() {
        // Through the temp folder's short 8.3 name, as an account with a long name has it: the Recycle Bin records
        // the long one, so Put back has to match either way.
        let long = std::env::temp_dir().join(format!("argus-trace-{} O'Brien [ü]", std::process::id()));
        std::fs::create_dir_all(&long).unwrap();
        let root = short_path(&long);
        let (folder, menu) = (root.join("Acme"), root.join("Menu"));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("sub").join("a.txt"), "x").unwrap();
        std::fs::create_dir_all(menu.join("Acme")).unwrap();
        let link = menu.join("Acme").join("Acme.lnk");
        std::fs::write(&link, "not really a shortcut").unwrap();
        let exe = root.join("portable app.exe");
        std::fs::write(&exe, "MZ").unwrap();
        let items = [trace(Kind::Folder, &folder.display().to_string()), trace(Kind::Shortcut, &link.display().to_string()), trace(Kind::File, &exe.display().to_string())];
        // The test folder stands in for the Start menu, so its emptied Acme folder goes too.
        let menus = start_menus().iter().map(|m| q(m)).collect::<Vec<_>>().join(", ");
        let swap = vec![(format!("@({menus})"), format!("@({})", q(&clean(&menu.display().to_string()))))];
        round_trip(
            &items,
            &swap,
            || {
                assert!(!folder.exists() && !link.exists() && !exe.exists());
                assert!(!menu.join("Acme").exists(), "the emptied Start menu folder went too");
                assert!(menu.exists(), "the Start menu itself stays");
            },
            || assert_eq!(std::fs::read_to_string(folder.join("sub").join("a.txt")).unwrap(), "x"),
        );
        assert!(link.exists());
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_entries_come_back_with_type_and_startup_state() {
        use winreg::enums::{RegType, HKEY_CURRENT_USER};
        let _reg = crate::fix::registry_test_lock();
        let sub = format!(r"Software\argus-test-{}-traces", std::process::id());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).delete_subkey_all(&self.0);
            }
        }
        let _cleanup = Cleanup(sub.clone());
        let hk = winreg::RegKey::predef(HKEY_CURRENT_USER);
        let (run, _) = hk.create_subkey(format!(r"{sub}\Run")).unwrap();
        let (approved, _) = hk.create_subkey(format!(r"{sub}\Approved")).unwrap();
        let name = "Acme's [x] ü";
        let data = r#""%LOCALAPPDATA%\Acme\acme.exe" --tray"#;
        run.set_raw_value(name, &winreg::RegValue { bytes: data.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>().into(), vtype: RegType::REG_EXPAND_SZ }).unwrap();
        run.set_value("Other", &"keep").unwrap();
        approved.set_raw_value(name, &winreg::RegValue { bytes: vec![3u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8].into(), vtype: RegType::REG_BINARY }).unwrap();
        let (real_run, real_approved) = crate::checks::run_key("HKCU");
        let swap = vec![(q(&ps_reg(real_run)), q(&format!(r"HKCU:\{sub}\Run"))), (q(&ps_reg(&real_approved)), q(&format!(r"HKCU:\{sub}\Approved")))];
        round_trip(
            &[trace(Kind::Startup, &format!(r"HKCU\{name}"))],
            &swap,
            || {
                assert!(run.get_raw_value(name).is_err() && approved.get_raw_value(name).is_err());
                assert_eq!(run.get_value::<String, _>("Other").unwrap(), "keep");
            },
            || {
                let v = run.get_raw_value(name).unwrap();
                assert_eq!(v.vtype, RegType::REG_EXPAND_SZ, "still unexpanded");
                assert_eq!(String::from_utf16_lossy(&v.bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).trim_end_matches('\0'), data);
                assert_eq!(approved.get_raw_value(name).unwrap().bytes.as_ref(), &[3u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8], "still switched off");
            },
        );
    }

    #[test]
    fn tasks_come_back_as_they_were() {
        let folder = format!(r"\argus-test-{}\", std::process::id());
        // Deleted when the test ends, even when an assertion fails first.
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let f = &self.0;
                crate::fix::run_wrapped(&format!(
                    "Unregister-ScheduledTask -TaskPath {} -TaskName 'Acme Update' -Confirm:$false -ErrorAction SilentlyContinue\n$s = New-Object -ComObject Schedule.Service; $s.Connect(); try {{ $s.GetFolder('\\').DeleteFolder({}, 0) }} catch {{ }}",
                    q(f),
                    q(f.trim_matches('\\'))
                ));
            }
        }
        let _cleanup = Cleanup(folder.clone());
        let make = format!(
            "$a = New-ScheduledTaskAction -Execute 'C:\\Acme\\acme.exe' -Argument '--update'\n$t = New-ScheduledTaskTrigger -Once -At '2099-01-01T00:00:00'\nRegister-ScheduledTask -TaskPath {f} -TaskName 'Acme Update' -Action $a -Trigger $t -Description 'kept' | Out-Null\nDisable-ScheduledTask -TaskPath {f} -TaskName 'Acme Update' | Out-Null",
            f = q(&folder)
        );
        assert_eq!(crate::fix::run_wrapped(&make), "OK");
        let read = format!("$t = Get-ScheduledTask -TaskPath {} -TaskName 'Acme Update' -ErrorAction SilentlyContinue\nif ($t) {{ \"$($t.State)|$($t.Description)|$($t.Actions[0].Execute) $($t.Actions[0].Arguments)\" }} else {{ 'gone' }}", q(&folder));
        round_trip(
            &[trace(Kind::Task, &format!("{folder}Acme Update"))],
            &[],
            || assert_eq!(crate::fix::run_wrapped(&read), "OK\ngone"),
            || {
                assert_eq!(
                    crate::fix::run_wrapped(&read),
                    r"OK
Disabled|kept|C:\Acme\acme.exe --update"
                )
            },
        );
    }

    /// Needs admin, so run by hand from an admin terminal:
    /// cargo test traces::tests::firewall_rules_and_services_come_back -- --ignored
    /// A throwaway rule and a throwaway service that never starts; both are deleted at the end.
    #[test]
    #[ignore]
    fn firewall_rules_and_services_come_back() {
        let pid = std::process::id();
        let (rule, svc) = (format!("argus-test-rule-{pid}"), format!("argus-test-svc-{pid}"));
        let exe = std::env::temp_dir().join(format!("argus-test-{pid}")).join("acme.exe").display().to_string();
        let make = format!(
            "New-NetFirewallRule -Name {r} -DisplayName 'argus test rule' -Description 'kept' -Direction Inbound -Action Allow -Profile Private -Program {e} -Protocol TCP -LocalPort 5000,5001 -RemoteAddress 10.0.0.0/8 | Out-Null\n& sc.exe create {s} binPath= ('\"' + {e} + '\" --service') start= demand DisplayName= 'argus test service' | Out-Null\n& sc.exe description {s} 'kept too' | Out-Null\n$global:LASTEXITCODE = 0",
            r = q(&rule),
            s = q(&svc),
            e = q(&exe)
        );
        assert_eq!(crate::fix::run_wrapped(&make), "OK", "run this test from an admin terminal");
        let read = format!(
            "$r = Get-NetFirewallRule -Name {r} -ErrorAction SilentlyContinue\nif ($r) {{ $p = $r | Get-NetFirewallPortFilter; $a = $r | Get-NetFirewallAddressFilter; \"rule|$($r.DisplayName)|$($r.Description)|$($r.Direction)|$($r.Action)|$($r.Profile)|$(($r | Get-NetFirewallApplicationFilter).Program)|$($p.Protocol)|$($p.LocalPort -join ',')|$($a.RemoteAddress -join ',')\" }} else {{ 'no rule' }}\n$s = Get-CimInstance Win32_Service -Filter \"Name='{sn}'\"\nif ($s) {{ \"service|$($s.DisplayName)|$($s.PathName)|$($s.StartMode)|$($s.Description)\" }} else {{ 'no service' }}",
            r = q(&rule),
            sn = svc
        );
        let before = crate::fix::run_wrapped(&read);
        assert!(before.contains("rule|argus test rule|kept|Inbound|Allow|Private|") && before.contains("service|argus test service|"), "{before}");
        let items = [
            Trace { kind: Kind::FirewallRule, name: rule.clone(), path: exe.clone(), id: rule.clone(), admin: true, bytes: 0 },
            Trace { kind: Kind::Service, name: svc.clone(), path: exe.clone(), id: svc.clone(), admin: true, bytes: 0 },
        ];
        round_trip(&items, &[], || assert_eq!(crate::fix::run_wrapped(&read), "OK\nno rule\nno service"), || assert_eq!(crate::fix::run_wrapped(&read), before));
        crate::fix::run_wrapped(&format!("Remove-NetFirewallRule -Name {} -ErrorAction SilentlyContinue\n& sc.exe delete {} | Out-Null\n$global:LASTEXITCODE = 0", q(&rule), q(&svc)));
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
            let m = |p: &str| inside(p, &root);
            firewall(&m, &mut out);
            services(&m, &mut out);
            startup(&m, &mut out);
            from_shell(&s, &m, &mut out);
            if !out.is_empty() {
                println!("{} ({root})", p.name);
                for t in out {
                    println!("    {}: {} -> {}", t.kind.label(), t.name, t.path);
                }
            }
        }
    }
}
