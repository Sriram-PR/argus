//! Programs run from a folder of their own or loose in Downloads, with no uninstaller, that left
//! something behind: firewall rules, startup entries, tasks, services or AppData folders.

use crate::traces::{self, clean, inside, Kind, Trace};

#[derive(Clone, Debug)]
pub struct Portable {
    /// The program files, one or more when several share a folder of their own.
    pub exes: Vec<String>,
    pub name: String,
    pub company: String,
    /// The folder that is the program's own, if it has one; empty when it sits in Downloads or the like.
    pub folder: String,
    pub running: bool,
    /// What it left behind, the program's own file or folder included when it's still there.
    pub traces: Vec<Trace>,
}

impl Portable {
    pub fn exists(&self) -> bool {
        self.exes.iter().any(|e| std::path::Path::new(e).is_file())
    }
}

/// Where Windows records programs you ran, as (path, name, company); each readable without admin.
/// The Program Compatibility Assistant's store keeps third-party programs for years; MUICache keeps the
/// name and company of programs that showed a window; AppSwitched counts taskbar clicks.
fn ran() -> Vec<(String, String, String)> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let hk = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let names = |path: &str| -> Vec<String> { hk.open_subkey_with_flags(path, KEY_READ).map(|k| k.enum_values().flatten().map(|(n, _)| n).collect()).unwrap_or_default() };
    let mut out: Vec<(String, String, String)> = vec![];
    if let Ok(k) = hk.open_subkey_with_flags(r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache", KEY_READ) {
        for (n, v) in k.enum_values().flatten() {
            if let Some(exe) = n.strip_suffix(".FriendlyAppName") {
                let company = k.get_value::<String, _>(format!("{exe}.ApplicationCompany")).unwrap_or_default();
                out.push((exe.to_string(), v.to_string(), company));
            }
        }
    }
    for path in [r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store", r"Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage\AppSwitched"] {
        out.extend(names(path).into_iter().map(|n| (n, String::new(), String::new())));
    }
    out.retain(|(p, _, _)| looks_like_exe(p));
    out
}

fn looks_like_exe(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() > 7 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' && p.to_ascii_lowercase().ends_with(".exe")
}

/// A file's FileDescription, ProductName and CompanyName, from its version resource.
pub fn version_info(path: &str) -> (String, String, String) {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let wide = crate::state::wide(path);
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return Default::default();
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) } == 0 {
        return Default::default();
    }
    let query = |sub: &str| -> Option<(*const u8, u32)> {
        let w = crate::state::wide(sub);
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        (unsafe { VerQueryValueW(buf.as_ptr() as *const _, w.as_ptr(), &mut ptr, &mut len) } != 0 && !ptr.is_null() && len > 0).then_some((ptr as *const u8, len))
    };
    let mut langs: Vec<String> = vec![];
    if let Some((p, len)) = query(r"\VarFileInfo\Translation") {
        let pairs = unsafe { std::slice::from_raw_parts(p as *const u16, len as usize / 2) };
        langs.extend(pairs.chunks(2).filter(|c| c.len() == 2).map(|c| format!("{:04x}{:04x}", c[0], c[1])));
    }
    langs.extend(["040904b0".to_string(), "040904e4".to_string()]);
    let field = |name: &str| -> String {
        langs
            .iter()
            .find_map(|l| {
                let (p, len) = query(&format!(r"\StringFileInfo\{l}\{name}"))?;
                let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p as *const u16, len as usize) });
                let s = s.trim_end_matches('\0').trim().to_string();
                (!s.is_empty()).then_some(s)
            })
            .unwrap_or_default()
    };
    (field("FileDescription"), field("ProductName"), field("CompanyName"))
}

/// Words that name what a file is rather than which program, so never a folder to match on their own.
const GENERIC: &[&str] = &[
    "setup",
    "install",
    "installer",
    "update",
    "updater",
    "uninstall",
    "launcher",
    "portable",
    "client",
    "windows",
    "win64",
    "win32",
    "x8664",
    "amd64",
    "release",
    "helper",
    "service",
    "agent",
    "tools",
    "program",
    "application",
];

/// Names to look for AppData folders under: the program's names, and the first word of its file name
/// ("blooddesk-windows-x86_64.exe" → "blooddesk").
pub fn folder_names(exe: &str, names: &[&str]) -> Vec<String> {
    let stem = std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let first = stem.split(['-', '_', ' ', '.']).next().unwrap_or("").to_string();
    let mut out: Vec<String> = names
        .iter()
        .map(|n| n.to_string())
        .chain([stem, first])
        .filter(|n| {
            let k = traces::name_key(n);
            k.len() > 4 && !GENERIC.contains(&k.as_str())
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Folders a stray program may sit in that are never its own: Downloads, the desktop, Documents, Temp,
/// the profile, AppData, Program Files and the rest of the system roots.
fn not_own() -> Vec<String> {
    let mut v = traces::system_roots();
    if let Ok(home) = std::env::var("USERPROFILE") {
        for sub in ["Downloads", "Desktop", "Documents", "OneDrive", r"AppData\Local\Temp"] {
            v.push(clean(&format!(r"{home}\{sub}")));
        }
    }
    if let Ok(t) = std::env::var("TEMP") {
        v.push(clean(&t));
    }
    v
}

/// Whether a program's path is one of Windows', an installed program's or argus's own.
fn claimed(exe: &str, installed: &[String]) -> bool {
    let lower = clean(exe);
    let under = |k: &str| std::env::var(k).ok().is_some_and(|d| inside(&lower, &d));
    if ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().any(|k| under(k)) || lower.contains(r"\windowsapps\") {
        return true;
    }
    if let (Ok(pd), Ok(la)) = (std::env::var("ProgramData"), std::env::var("LOCALAPPDATA")) {
        if inside(&lower, &format!(r"{pd}\Microsoft")) || inside(&lower, &format!(r"{la}\Microsoft")) {
            return true;
        }
    }
    let own = crate::config::data_dir().display().to_string();
    let me = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.display().to_string())).unwrap_or_default();
    let mine = [own, me];
    installed.iter().chain(mine.iter()).any(|d| !d.is_empty() && inside(&lower, d))
}

/// What identifies a group to ignore it: its own folder, or its file when it has none.
pub fn key(g: &Portable) -> String {
    clean(if g.folder.is_empty() { &g.exes[0] } else { &g.folder })
}

/// The name a program goes by, for telling programs in one folder apart: its description or product
/// name, else the first word of its file name.
fn product_key(exe: &str, names: &[&str]) -> String {
    names.iter().map(|n| traces::name_key(n)).find(|k| !k.is_empty()).unwrap_or_else(|| {
        let stem = std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        traces::name_key(stem.split(['-', '_', ' ', '.']).next().unwrap_or(""))
    })
}

/// A folder of several programs, like a downloads or installers archive, is none of theirs alone:
/// the programs seen there go by different names, or it holds more than a handful of programs.
pub fn is_collection(folder: &str, product_keys: &[String]) -> bool {
    let mut keys: Vec<&String> = product_keys.iter().filter(|k| !k.is_empty()).collect();
    keys.sort();
    keys.dedup();
    let exes = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))).count();
    keys.len() > 1 || exes > 5
}

/// Every stray program that left something behind besides its own file or folder, except those
/// whose key is in `ignored`.
pub fn find(ignored: &[String]) -> Vec<Portable> {
    let all = crate::programs::list();
    let used = crate::leftovers::in_use();
    let running = crate::leftovers::running_programs();
    let mut installed: Vec<String> = all.iter().map(|p| p.location.clone()).filter(|l| !l.is_empty()).collect();
    // An installer's folder counts as its program's even when the entry names no install folder.
    installed.extend(
        all.iter().filter_map(|p| p.uninstall.as_ref()).filter_map(|c| std::path::Path::new(&c.file).parent().map(|d| d.display().to_string())).filter(|d| !traces::system_roots().contains(&clean(d))),
    );
    let not_own = not_own();
    // So do folders that installed programs' icons and uninstallers name, and folders on PATH; running
    // programs don't count, and neither does a claim on a folder like Downloads.
    let claims: Vec<String> = used.paths.iter().filter(|p| !p.is_empty() && !running.contains(p)).map(|p| clean(p)).filter(|p| !not_own.contains(p)).collect();
    let pool = traces::everything();
    let mut seen: Vec<(String, String, String)> = ran();
    seen.extend(pool.iter().filter(|t| looks_like_exe(&t.path)).map(|t| (t.path.clone(), String::new(), String::new())));
    // exe, names, company, folder
    let mut found: Vec<(String, Vec<String>, String, String)> = vec![];
    let mut done: std::collections::HashSet<String> = Default::default();
    for (exe, mui_name, mui_company) in seen {
        let exe = crate::checks::expand_env(&exe);
        let ce = clean(&exe);
        if !done.insert(ce.clone()) {
            continue;
        }
        let parent = std::path::Path::new(&exe).parent().map(|d| d.display().to_string()).unwrap_or_default();
        let cp = clean(&parent);
        let own_place = !not_own.contains(&cp);
        if claimed(&exe, &installed) || claims.iter().any(|c| *c == ce || (own_place && traces::under(c, &cp))) {
            continue;
        }
        let (desc, product, company) = version_info(&exe);
        let names: Vec<String> = [desc, product, mui_name].into_iter().filter(|n| !n.is_empty()).collect();
        let company = if company.is_empty() { mui_company } else { company };
        let folder = traces::own_folder(&parent, &not_own, &installed).map(|_| parent).unwrap_or_default();
        found.push((exe, names, company, folder));
    }
    let mut folders: Vec<String> = found.iter().map(|f| f.3.clone()).filter(|f| !f.is_empty()).collect();
    folders.sort();
    folders.dedup();
    for folder in folders {
        let keys: Vec<String> = found.iter().filter(|f| f.3 == folder).map(|f| product_key(&f.0, &f.1.iter().map(String::as_str).collect::<Vec<_>>())).collect();
        if is_collection(&folder, &keys) {
            found.iter_mut().filter(|f| f.3 == folder).for_each(|f| f.3.clear());
        }
    }
    let mut groups: Vec<(Portable, Vec<String>)> = vec![];
    for (exe, names, company, folder) in found {
        let k = clean(if folder.is_empty() { &exe } else { &folder });
        if let Some((g, n)) = groups.iter_mut().find(|(g, _)| key(g) == k) {
            g.exes.push(exe);
            n.extend(names);
            if g.company.is_empty() {
                g.company = company;
            }
            continue;
        }
        let name = names.first().cloned().unwrap_or_else(|| std::path::Path::new(&exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        groups.push((Portable { exes: vec![exe], name, company, folder, running: false, traces: vec![] }, names));
    }
    let mut out = vec![];
    for (mut g, names) in groups {
        if ignored.contains(&key(&g)) {
            continue;
        }
        g.running = running.iter().any(|r| g.exes.iter().any(|e| clean(e) == *r) || (!g.folder.is_empty() && inside(r, &g.folder)));
        g.traces = traces_of(&g, &names, &pool, &used);
        if g.traces.iter().any(|t| !own_part(&g, t)) {
            out.push(g);
        }
    }
    out.sort_by_key(|g| g.name.to_lowercase());
    out
}

/// The program itself: its file, or the folder that is its own.
pub fn own_part(g: &Portable, t: &Trace) -> bool {
    match t.kind {
        Kind::File => true,
        Kind::Folder => !g.folder.is_empty() && clean(&t.path) == clean(&g.folder),
        _ => false,
    }
}

fn traces_of(g: &Portable, names: &[String], pool: &[Trace], used: &crate::leftovers::InUse) -> Vec<Trace> {
    let mut out = vec![];
    let m = |p: &str| if g.folder.is_empty() { g.exes.iter().any(|e| clean(e) == clean(p)) } else { inside(p, &g.folder) };
    if g.folder.is_empty() {
        for e in g.exes.iter().filter(|e| std::path::Path::new(e).is_file()) {
            out.push(Trace {
                kind: Kind::File,
                name: e.clone(),
                path: e.clone(),
                id: e.clone(),
                admin: crate::leftovers::needs_admin(std::path::Path::new(e)),
                bytes: std::fs::metadata(e).map(|m| m.len()).unwrap_or(0),
            });
        }
    } else if std::path::Path::new(&g.folder).is_dir() {
        let dir = std::path::Path::new(&g.folder);
        out.push(Trace { kind: Kind::Folder, name: g.folder.clone(), path: g.folder.clone(), id: g.folder.clone(), admin: crate::leftovers::needs_admin(dir), bytes: crate::leftovers::size_of(dir) });
    }
    out.extend(pool.iter().filter(|t| m(&t.path)).cloned());
    let mut all_names: Vec<String> = vec![];
    for e in &g.exes {
        all_names.extend(folder_names(e, &names.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    all_names.sort();
    all_names.dedup();
    let refs: Vec<&str> = all_names.iter().map(String::as_str).collect();
    traces::named_folders(&refs, &g.company, (!g.folder.is_empty()).then_some(g.folder.as_str()), used, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_exe_paths_count() {
        assert!(looks_like_exe(r"C:\Users\Me\Downloads\app.exe"));
        assert!(looks_like_exe(r"D:\Tools\X\APP.EXE"));
        assert!(!looks_like_exe("SIGN.MEDIA=39B318 app.exe"));
        assert!(!looks_like_exe("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(!looks_like_exe(r"C:\Windows\System32\shell32.dll"));
        assert!(!looks_like_exe(r"\\server\share\app.exe"));
    }

    #[test]
    fn folder_names_skip_generic_words() {
        assert_eq!(folder_names(r"C:\Users\Me\Downloads\blooddesk-windows-x86_64.exe", &[]), vec!["blooddesk", "blooddesk-windows-x86_64"]);
        assert_eq!(folder_names(r"C:\x\setup.exe", &["Setup"]), Vec::<String>::new());
        assert_eq!(folder_names(r"C:\x\app.exe", &["Acme Studio 2.1"]), vec!["Acme Studio 2.1"], "a short file name adds nothing");
    }

    #[test]
    fn windows_installed_and_own_programs_are_claimed() {
        let win = std::env::var("SystemRoot").unwrap();
        let pf = std::env::var("ProgramFiles").unwrap();
        let home = std::env::var("USERPROFILE").unwrap();
        let installed = vec![format!(r"{home}\AppData\Local\Programs\Acme")];
        assert!(claimed(&format!(r"{win}\System32\notepad.exe"), &installed));
        assert!(claimed(&format!(r"{pf}\Anything\x.exe"), &installed));
        assert!(claimed(&format!(r"{home}\AppData\Local\Programs\Acme\acme.exe"), &installed));
        assert!(claimed(&format!(r"{home}\AppData\Local\Microsoft\WindowsApps\x.exe"), &installed));
        assert!(!claimed(&format!(r"{home}\Downloads\blooddesk.exe"), &installed));
        assert!(!claimed(&format!(r"{home}\AppData\Local\Programs\AcmeTwo\x.exe"), &installed));
        assert!(!claimed(r"D:\Tools\Thing\thing.exe", &installed));
    }

    #[test]
    fn version_info_reads_a_real_file() {
        let (desc, product, company) = version_info(&(std::env::var("SystemRoot").unwrap() + r"\System32\notepad.exe"));
        assert!(!desc.is_empty() && !product.is_empty(), "{desc} | {product}");
        assert!(company.contains("Microsoft"), "{company}");
        assert_eq!(version_info(r"C:\nope\missing.exe"), Default::default());
    }

    #[test]
    fn the_program_itself_is_not_what_it_left_behind() {
        let g = Portable { exes: vec![r"D:\Tools\X\x.exe".into()], name: "X".into(), company: String::new(), folder: r"D:\Tools\X".into(), running: false, traces: vec![] };
        let t = |kind: Kind, p: &str| Trace { kind, name: p.into(), path: p.into(), id: p.into(), admin: false, bytes: 0 };
        assert!(own_part(&g, &t(Kind::Folder, r"d:\tools\x\")));
        assert!(!own_part(&g, &t(Kind::Folder, r"C:\Users\Me\AppData\Local\X")));
        assert!(!own_part(&g, &t(Kind::FirewallRule, r"D:\Tools\X\x.exe")));
    }

    #[test]
    fn a_folder_of_many_programs_is_none_of_theirs() {
        let dir = std::env::temp_dir().join(format!("argus-collection-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.display().to_string();
        assert!(!is_collection(&d, &["acme".into(), "acme".into()]), "one program's folder");
        assert!(is_collection(&d, &["acme".into(), "audacity".into()]), "two programs");
        for i in 0..6 {
            std::fs::write(dir.join(format!("setup{i}.exe")), "").unwrap();
        }
        assert!(is_collection(&d, &["acme".into()]), "more than a handful of programs on disk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn programs_are_told_apart_by_name_then_file_name() {
        assert_eq!(product_key(r"C:\x\audacity-win-3.7.4-64bit.exe", &["Audacity 3.7.4 Setup"]), "audacity374setup");
        assert_eq!(product_key(r"C:\x\blooddesk-windows-x86_64.exe", &[]), "blooddesk");
    }

    /// Read-only look at this PC. Run by hand: cargo test portable::tests::this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_pc() {
        for g in find(&[]) {
            println!("{} [{}]{}{}", g.name, g.company, if g.running { " (running)" } else { "" }, if g.folder.is_empty() { String::new() } else { format!(" in {}", g.folder) });
            for e in &g.exes {
                println!("    exe {e}{}", if std::path::Path::new(e).is_file() { "" } else { " (gone)" });
            }
            for t in &g.traces {
                println!("    {}: {} -> {}", t.kind.label(), t.name, t.path);
            }
        }
    }
}
