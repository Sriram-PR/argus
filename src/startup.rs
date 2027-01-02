use crate::checks::{approved_enabled, open_key, run_key, startup_folder};

/// Where an entry lives: a Run key (HKCU, HKLM or the 32-bit HKLM view), a Startup folder (you or everyone),
/// or a Store app's startup task, whose `command` is its key below `SYSTEM_APP_DATA`.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Run(&'static str),
    Folder(&'static str),
    Packaged,
    /// A RunOnce entry (HKCU or HKLM): Windows runs it at the next sign-in and deletes it, usually an installer
    /// finishing its work, so it's shown but has no switch.
    Once(&'static str),
}

/// Where Windows keeps each Store app's startup task and its on/off state, for this account.
const APP_MODEL: &str = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel";

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub place: Place,
    pub enabled: bool,
}

impl Entry {
    fn approved(&self) -> String {
        match self.place {
            Place::Run(hive) => run_key(hive).1,
            Place::Folder(scope) => startup_folder(scope).1,
            Place::Packaged => format!(r"{APP_MODEL}\SystemAppData\{}", self.command),
            Place::Once(_) => String::new(),
        }
    }

    /// Entries for every account are switched in HKLM, which needs admin.
    pub fn admin(&self) -> bool {
        matches!(self.place, Place::Run("HKLM" | "HKLM32") | Place::Folder("all") | Place::Once("HKLM"))
    }

    pub fn for_whom(&self) -> &'static str {
        if self.admin() {
            "all users"
        } else {
            "you"
        }
    }

    pub fn label(&self) -> &str {
        self.name.strip_suffix(".lnk").unwrap_or(&self.name)
    }

    /// Where it starts from, in words: the program for Run entries, the folder for shortcuts.
    pub fn source(&self) -> String {
        match self.place {
            Place::Run(_) | Place::Once(_) => crate::autoruns::program_path(&self.command),
            Place::Folder(_) => "Startup folder".into(),
            Place::Packaged => "Store app".into(),
        }
    }

    /// The id of a check already watching this entry, whatever it's called.
    pub fn watched_by(&self, cfg: &crate::config::Config) -> Option<String> {
        use crate::config::Kind;
        cfg.checks
            .iter()
            .find(|c| match (&c.kind, self.place) {
                (Kind::StartupRun { hive, value }, Place::Run(h)) => hive.eq_ignore_ascii_case(h) && value.eq_ignore_ascii_case(&self.name),
                (Kind::StartupFolder { scope, file }, Place::Folder(sc)) => scope.eq_ignore_ascii_case(sc) && file.eq_ignore_ascii_case(&self.name),
                (Kind::Registry { path, value, .. }, Place::Packaged) => path.eq_ignore_ascii_case(&self.approved()) && value.eq_ignore_ascii_case("State"),
                _ => false,
            })
            .map(|c| c.id.clone())
    }

    pub fn check_id(&self) -> String {
        format!("startup-{}", slug(&self.name))
    }

    /// A check that the entry stays off; argus reports it if it turns back on.
    pub fn check(&self) -> toml::Table {
        let mut t = toml::Table::new();
        t.insert("id".into(), self.check_id().into());
        t.insert("name".into(), format!("{} stays off at startup", self.name).into());
        t.insert("group".into(), "Startup".into());
        match self.place {
            Place::Run(hive) => {
                t.insert("kind".into(), "startup_run".into());
                t.insert("hive".into(), hive.into());
                t.insert("value".into(), self.name.clone().into());
            }
            Place::Folder(scope) => {
                t.insert("kind".into(), "startup_folder".into());
                t.insert("scope".into(), scope.into());
                t.insert("file".into(), self.name.clone().into());
            }
            // Off is 1, what Settings and Task Manager write when you turn it off.
            Place::Packaged | Place::Once(_) => {
                t.insert("kind".into(), "registry".into());
                t.insert("path".into(), self.approved().into());
                t.insert("value".into(), "State".into());
                t.insert("expected".into(), 1.into());
            }
        }
        t
    }
}

pub fn slug(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

/// Everything set to start with Windows, as Task Manager's Startup apps page shows it.
pub fn list() -> Vec<Entry> {
    let mut out = vec![];
    for hive in ["HKCU", "HKLM", "HKLM32"] {
        let (run, approved) = run_key(hive);
        if let Some(k) = open_key(run) {
            for (name, value) in k.enum_values().flatten() {
                if name.is_empty() {
                    continue;
                }
                let command = value.to_string();
                out.push(Entry { enabled: approved_enabled(&approved, &name), name, command, place: Place::Run(hive) });
            }
        }
    }
    for scope in ["user", "all"] {
        let (dir, approved) = startup_folder(scope);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if e.path().is_file() && !name.eq_ignore_ascii_case("desktop.ini") {
                out.push(Entry { enabled: approved_enabled(&approved, &name), command: e.path().display().to_string(), name, place: Place::Folder(scope) });
            }
        }
    }
    out.extend(packaged());
    for (hive, key) in [("HKCU", r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce"), ("HKLM", r"HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce")] {
        if let Some(k) = open_key(key) {
            for (name, value) in k.enum_values().flatten() {
                if !name.is_empty() {
                    out.push(Entry { name, command: value.to_string(), place: Place::Once(hive), enabled: true });
                }
            }
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

/// Store apps' startup tasks, as Settings > Apps > Startup lists them: each app's key under SystemAppData holds a key
/// per task with its State, 2 or 4 (set by policy) meaning on.
fn packaged() -> Vec<Entry> {
    let Some(root) = open_key(&format!(r"{APP_MODEL}\SystemAppData")) else { return vec![] };
    let mut out = vec![];
    for family in root.enum_keys().flatten() {
        let Ok(app) = root.open_subkey(&family) else { continue };
        for task in app.enum_keys().flatten() {
            let Ok(state) = app.open_subkey(&task).and_then(|k| k.get_value::<u32, _>("State")) else { continue };
            out.push(Entry { name: app_name(&family), command: format!(r"{family}\{task}"), place: Place::Packaged, enabled: matches!(state, 2 | 4) });
        }
    }
    out
}

/// A Store app's name as Start shows it, from its installed package; the family name's app part if that can't be read.
fn app_name(family: &str) -> String {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let map = names.get_or_insert_with(HashMap::new);
    if let Some(n) = map.get(family) {
        return n.clone();
    }
    let (ident, publisher) = family.rsplit_once('_').unwrap_or((family, ""));
    let fallback = ident.rsplit('.').next().unwrap_or(ident).to_string();
    let name = open_key(&format!(r"{APP_MODEL}\Repository\Packages"))
        .and_then(|k| {
            // The main package of the newest version: its full name has an empty resource part, hence "__".
            let mut full: Vec<String> = k.enum_keys().flatten().filter(|n| n.starts_with(&format!("{ident}_")) && n.ends_with(&format!("__{publisher}"))).collect();
            full.sort();
            let full = full.pop()?;
            let shown: String = k.open_subkey(&full).ok()?.get_value("DisplayName").ok()?;
            if let Some(res) = shown.strip_prefix("ms-resource:") {
                // A bare resource name is looked up in the package's Resources, as the shell does.
                indirect(&format!("@{{{full}?{shown}}}")).or_else(|| indirect(&format!("@{{{full}?ms-resource://{ident}/Resources/{res}}}")))
            } else if shown.starts_with('@') {
                indirect(&shown)
            } else {
                Some(shown)
            }
        })
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(fallback);
    map.insert(family.to_string(), name.clone());
    name
}

/// Reads a string from an app's resources, as `@{PackageFullName?ms-resource:Name}`.
fn indirect(source: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::SHLoadIndirectString;
    let src: Vec<u16> = source.encode_utf16().chain([0]).collect();
    let mut buf = vec![0u16; 512];
    let hr = unsafe { SHLoadIndirectString(src.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, std::ptr::null()) };
    if hr != 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn match_key(name: &str) -> String {
    name.strip_suffix(".lnk").unwrap_or(name).chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

/// Where a watched entry went after its app moved it, as WARP's updater swaps its Startup-folder
/// shortcut for a Run entry: an entry elsewhere with the same name, ignoring case, spaces and `.lnk`.
pub fn moved(name: &str) -> Option<Entry> {
    let k = match_key(name);
    if k.len() < 4 {
        return None;
    }
    list().into_iter().find(|e| !matches!(e.place, Place::Once(_)) && match_key(&e.name) == k)
}

impl Place {
    pub fn describe(&self) -> String {
        match self {
            Place::Run(h) => format!("the {h} Run key"),
            Place::Folder("all") => "the Startup folder for all users".into(),
            Place::Folder(_) => "your Startup folder".into(),
            Place::Packaged => "its Store app settings".into(),
            Place::Once(h) => format!("the {h} RunOnce key"),
        }
    }
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Turns an entry on or off the way Task Manager does: an even first byte under StartupApproved means on,
/// an odd one off. The program and its startup entry stay where they are.
pub fn switch_script(e: &Entry, on: bool) -> String {
    if let Place::Once(_) = e.place {
        return "throw 'A RunOnce entry runs once at the next sign-in and then removes itself; it has no on/off switch.'".into();
    }
    if e.place == Place::Packaged {
        return packaged_switch(&e.approved(), &e.name, on);
    }
    switch_at(&e.approved(), &e.name, on)
}

/// A Store app's startup task, switched as Settings does: off is State 1 with the time it was turned off, on is 2.
/// The key must already be there, as the app makes it; one set by policy is left alone.
fn packaged_switch(key: &str, name: &str, on: bool) -> String {
    let (hive, rest) = key.split_once('\\').unwrap_or((key, ""));
    let path = q(&format!("{hive}:\\{rest}"));
    let set = if on {
        format!("New-ItemProperty -LiteralPath {path} -Name State -Value 2 -PropertyType DWord -Force | Out-Null")
    } else {
        format!("New-ItemProperty -LiteralPath {path} -Name LastDisabledTime -Value ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()) -PropertyType QWord -Force | Out-Null\nNew-ItemProperty -LiteralPath {path} -Name State -Value 1 -PropertyType DWord -Force | Out-Null")
    };
    format!(
        "if (-not (Test-Path -LiteralPath {path})) {{ throw 'The app no longer has this startup setting.' }}\n$s = (Get-ItemProperty -LiteralPath {path}).State\nif ($s -eq 3 -or $s -eq 4) {{ throw 'A policy sets whether this app starts, so it can''t be changed here.' }}\n{set}\nWrite-Output {msg}",
        msg = q(&format!("{name} {} at startup", if on { "turned on" } else { "turned off" })),
    )
}

fn switch_at(approved: &str, name: &str, on: bool) -> String {
    let (hive, rest) = approved.split_once('\\').unwrap_or((approved, ""));
    let path = q(&format!("{hive}:\\{rest}"));
    let first = if on { 2 } else { 3 };
    format!(
        "if (-not (Test-Path -LiteralPath {path})) {{ New-Item -Path {path} -Force | Out-Null }}\nNew-ItemProperty -LiteralPath {path} -Name {n} -Value ([byte[]]({first},0,0,0,0,0,0,0,0,0,0,0)) -PropertyType Binary -Force | Out-Null\nWrite-Output {msg}",
        n = q(name),
        msg = q(&format!("{name} {} at startup", if on { "turned on" } else { "turned off" })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::{HKEY_CURRENT_USER, REG_BINARY};

    fn entry(name: &str, place: Place) -> Entry {
        Entry { name: name.into(), command: String::new(), place, enabled: true }
    }

    #[test]
    fn moved_entries_match_by_name() {
        assert_eq!(match_key("Cloudflare WARP.lnk"), match_key("CloudflareWARP"));
        assert_ne!(match_key("Steam"), match_key("SteamVR"));
        // Too short to be sure it's the same app, so nothing is looked up or switched off.
        assert!(moved("A b.lnk").is_none());
    }

    #[test]
    fn watch_checks_parse_and_switching_targets_the_right_key() {
        let run = Entry { name: "Some App".into(), command: String::new(), place: Place::Run("HKLM32"), enabled: false };
        let folder = Entry { name: "Tool's link.lnk".into(), command: String::new(), place: Place::Folder("user"), enabled: true };
        for e in [&run, &folder] {
            let text = toml::to_string(&toml::Table::from_iter([("check".to_string(), toml::Value::Array(vec![e.check().into()]))])).unwrap();
            let cfg: crate::config::Config = toml::from_str(&text).unwrap_or_else(|err| panic!("{err}\n{text}"));
            assert_eq!(cfg.checks[0].id, e.check_id());
        }
        assert!(switch_script(&run, true).contains(r"StartupApproved\Run32' -Name 'Some App' -Value ([byte[]](2,"));
        assert!(switch_script(&folder, false).contains(r"StartupApproved\StartupFolder' -Name 'Tool''s link.lnk' -Value ([byte[]](3,"));
        assert_eq!(slug("Steam Client (x86)"), "steam-client-x86");
    }

    #[test]
    fn admin_is_needed_exactly_for_entries_of_every_account() {
        for (place, admin) in [(Place::Run("HKCU"), false), (Place::Folder("user"), false), (Place::Run("HKLM"), true), (Place::Run("HKLM32"), true), (Place::Folder("all"), true)] {
            let e = entry("X", place);
            assert_eq!(e.admin(), admin, "{}", place.describe());
            assert_eq!(crate::fix::reg_needs_admin(&e.approved()), admin, "the key switched agrees: {}", e.approved());
        }
    }

    #[test]
    fn switching_writes_what_task_manager_reads() {
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = winreg::RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
            }
        }
        let _reg = crate::fix::registry_test_lock();
        let sub = format!(r"Software\argus-test-{}-startup", std::process::id());
        let _cleanup = Cleanup(sub.clone());
        let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(&sub).unwrap();
        key.set_value("Other", &"keep").unwrap();
        let approved = format!(r"HKCU\{sub}");
        let name = "It's [1] ü $x.lnk";
        let bytes = |n: &str| key.get_raw_value(n).unwrap().bytes.into_owned();
        for _ in 0..2 {
            assert!(crate::fix::run_wrapped(&switch_at(&approved, name, false)).starts_with("OK"));
            assert!(!approved_enabled(&approved, name));
            assert_eq!(bytes(name), [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        assert!(crate::fix::run_wrapped(&switch_at(&approved, name, true)).starts_with("OK"));
        assert!(approved_enabled(&approved, name));
        assert_eq!(bytes(name)[0], 2);
        assert_eq!(key.get_value::<String, _>("Other").unwrap(), "keep");
        // A StartupApproved key that doesn't exist yet is created.
        let missing = format!(r"HKCU\{sub}\Run");
        assert!(crate::fix::run_wrapped(&switch_at(&missing, "A", false)).starts_with("OK"));
        assert!(!approved_enabled(&missing, "A"));
        // Task Manager's own data: even first byte on, odd off, with a timestamp after it; anything unreadable counts as on.
        for (data, on) in [(vec![6u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8], true), (vec![7, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8], false), (vec![3], false), (vec![], true)] {
            key.set_raw_value("Data", &winreg::RegValue { bytes: data.clone().into(), vtype: REG_BINARY }).unwrap();
            assert_eq!(approved_enabled(&approved, "Data"), on, "{data:?}");
        }
        assert!(approved_enabled(&approved, "Missing"));
    }

    #[test]
    fn store_app_startup_switches_as_settings_does() {
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = winreg::RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
            }
        }
        let _reg = crate::fix::registry_test_lock();
        let sub = format!(r"Software\argus-test-{}-packaged", std::process::id());
        let _cleanup = Cleanup(sub.clone());
        let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(&sub).unwrap();
        key.set_value("State", &2u32).unwrap();
        let path = format!(r"HKCU\{sub}");
        assert!(crate::fix::run_wrapped(&packaged_switch(&path, "App", false)).starts_with("OK"));
        assert_eq!(key.get_value::<u32, _>("State").unwrap(), 1);
        assert!(key.get_value::<u64, _>("LastDisabledTime").unwrap() > 1_700_000_000);
        assert!(crate::fix::run_wrapped(&packaged_switch(&path, "App", true)).starts_with("OK"));
        assert_eq!(key.get_value::<u32, _>("State").unwrap(), 2);
        key.set_value("State", &4u32).unwrap();
        assert!(!crate::fix::run_wrapped(&packaged_switch(&path, "App", false)).starts_with("OK"), "set by policy");
        assert_eq!(key.get_value::<u32, _>("State").unwrap(), 4);
        assert!(!crate::fix::run_wrapped(&packaged_switch(&format!(r"{path}\Gone"), "App", true)).starts_with("OK"), "never creates the key");
        let e = Entry { name: "App".into(), command: r"Fam_abc\Task".into(), place: Place::Packaged, enabled: true };
        assert!(!e.admin());
        let text = toml::to_string(&toml::Table::from_iter([("check".to_string(), toml::Value::Array(vec![e.check().into()]))])).unwrap();
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        assert!(e.watched_by(&cfg).is_some());
        // This PC's Store apps with startup tasks read without error, each with a name.
        assert!(packaged().iter().all(|e| !e.name.is_empty()));
    }
}
