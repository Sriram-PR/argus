use crate::checks::{approved_enabled, open_key, run_key, startup_folder};

/// Where an entry lives: a Run key (HKCU, HKLM or the 32-bit HKLM view) or a Startup folder (you or everyone).
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Run(&'static str),
    Folder(&'static str),
}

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
        }
    }

    /// Entries for every account are switched in HKLM, which needs admin.
    pub fn admin(&self) -> bool {
        matches!(self.place, Place::Run("HKLM" | "HKLM32") | Place::Folder("all"))
    }

    pub fn for_whom(&self) -> &'static str {
        if self.admin() {
            "all users"
        } else {
            "you"
        }
    }

    /// The name without a shortcut's `.lnk`, for showing.
    pub fn label(&self) -> &str {
        self.name.strip_suffix(".lnk").unwrap_or(&self.name)
    }

    /// Where it starts from, in words: the program for Run entries, the folder for shortcuts.
    pub fn source(&self) -> String {
        match self.place {
            Place::Run(_) => crate::autoruns::program_path(&self.command),
            Place::Folder(_) => "Startup folder".into(),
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
    out.sort_by_key(|e| e.name.to_lowercase());
    out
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
    list().into_iter().find(|e| match_key(&e.name) == k)
}

impl Place {
    pub fn describe(&self) -> String {
        match self {
            Place::Run(h) => format!("the {h} Run key"),
            Place::Folder("all") => "the Startup folder for all users".into(),
            Place::Folder(_) => "your Startup folder".into(),
        }
    }
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Turns an entry on or off the way Task Manager does: an even first byte under StartupApproved means on,
/// an odd one off. The program and its startup entry stay where they are.
pub fn switch_script(e: &Entry, on: bool) -> String {
    let approved = e.approved();
    let (hive, rest) = approved.split_once('\\').unwrap_or((&approved, ""));
    let path = q(&format!("{hive}:\\{rest}"));
    let first = if on { 2 } else { 3 };
    format!(
        "if (-not (Test-Path -LiteralPath {path})) {{ New-Item -Path {path} -Force | Out-Null }}\nNew-ItemProperty -LiteralPath {path} -Name {name} -Value ([byte[]]({first},0,0,0,0,0,0,0,0,0,0,0)) -PropertyType Binary -Force | Out-Null\nWrite-Output {msg}",
        name = q(&e.name),
        msg = q(&format!("{} {} at startup", e.name, if on { "turned on" } else { "turned off" })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_entries_match_by_name() {
        assert_eq!(match_key("Cloudflare WARP.lnk"), match_key("CloudflareWARP"));
        assert_ne!(match_key("Steam"), match_key("SteamVR"));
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
        assert!(run.admin() && !folder.admin());
        assert!(switch_script(&run, true).contains(r"StartupApproved\Run32' -Name 'Some App' -Value ([byte[]](2,"));
        assert!(switch_script(&folder, false).contains(r"StartupApproved\StartupFolder' -Name 'Tool''s link.lnk' -Value ([byte[]](3,"));
        assert_eq!(slug("Steam Client (x86)"), "steam-client-x86");
    }
}
