use crate::checks;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq)]
pub enum Category {
    Responsiveness,
    Background,
    Privacy,
    Gaming,
    Power,
}

impl Category {
    pub const ALL: [Category; 5] = [Category::Responsiveness, Category::Background, Category::Privacy, Category::Gaming, Category::Power];

    pub fn title(self) -> &'static str {
        match self {
            Category::Responsiveness => "Responsiveness",
            Category::Background => "Background",
            Category::Privacy => "Privacy",
            Category::Gaming => "Gaming",
            Category::Power => "Power",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Val {
    Dword(u32),
    Text(&'static str),
}

/// One registry value a tweak sets. `path` is like `HKCU\Software\...`.
pub struct Change {
    pub path: &'static str,
    pub name: &'static str,
    pub value: Val,
}

/// A power plan setting changed on battery only, by GUIDs as powercfg takes them.
pub struct Power {
    pub subgroup: &'static str,
    pub setting: &'static str,
    pub dc: u32,
    /// Names of the setting's values by index, as Windows' power options list them.
    pub names: &'static [&'static str],
}

pub struct Tweak {
    pub id: &'static str,
    pub category: Category,
    pub name: &'static str,
    pub detail: &'static str,
    /// Shown before applying: side effects and when it takes effect.
    pub caution: &'static str,
    pub changes: &'static [Change],
    /// Instead of registry values, a power plan setting; set through powercfg, which needs no admin.
    pub power: Option<Power>,
}

impl Tweak {
    pub fn admin(&self) -> bool {
        self.changes.iter().any(|c| crate::fix::reg_needs_admin(c.path))
    }
}

const POWER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";

fn active_scheme() -> Option<String> {
    match checks::reg_read(&format!(r"{POWER}\User\PowerSchemes"), "ActivePowerScheme")? {
        checks::RegVal::Text(t) => Some(t),
        _ => None,
    }
}

/// Where Windows keeps the active plan's own value for the setting, once it has been changed.
fn power_path(p: &Power) -> Option<String> {
    Some(format!(r"{POWER}\User\PowerSchemes\{}\{}\{}", active_scheme()?, p.subgroup, p.setting))
}

/// The active plan's battery value, or the plan's default when it was never changed.
fn power_dc(p: &Power) -> Option<u32> {
    let int = |v: Option<checks::RegVal>| match v {
        Some(checks::RegVal::Int(n)) => Some(n as u32),
        _ => None,
    };
    int(checks::reg_read(&power_path(p)?, "DCSettingIndex"))
        .or_else(|| int(checks::reg_read(&format!(r"{POWER}\PowerSettings\{}\{}\DefaultPowerSchemeValues\{}", p.subgroup, p.setting, active_scheme()?), "DcSettingIndex")))
}

fn power_line(p: &Power, value: u32) -> String {
    format!("powercfg /setdcvalueindex SCHEME_CURRENT {} {} {value}\npowercfg /setactive SCHEME_CURRENT", p.subgroup, p.setting)
}

const ADVANCED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CDM: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

// Policy keys are used where Windows 11 ignores or blocks the plain setting (Widgets, Start web results).
pub const TWEAKS: &[Tweak] = &[
    Tweak {
        id: "transparency",
        category: Category::Responsiveness,
        name: "Turn off transparency effects",
        detail: "Turns off the see-through effect in Start, the taskbar and Settings.",
        caution: "",
        power: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", name: "EnableTransparency", value: Val::Dword(0) }],
    },
    Tweak {
        id: "animations",
        category: Category::Responsiveness,
        name: "Turn off window and taskbar animations",
        detail: "Windows appear and minimise instantly, and the taskbar stops animating.",
        caution: "Takes full effect after you sign out and back in.",
        power: None,
        changes: &[Change { path: r"HKCU\Control Panel\Desktop\WindowMetrics", name: "MinAnimate", value: Val::Text("0") }, Change { path: ADVANCED, name: "TaskbarAnimations", value: Val::Dword(0) }],
    },
    Tweak {
        id: "end-task",
        category: Category::Responsiveness,
        name: "Add End task to the taskbar",
        detail: "Adds End task to a taskbar button's right-click menu, to close a stuck app without Task Manager.",
        caution: "",
        power: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", name: "TaskbarEndTask", value: Val::Dword(1) }],
    },
    Tweak {
        id: "widgets",
        category: Category::Background,
        name: "Turn off Widgets",
        detail: "Turns off the Widgets board and its taskbar button, so its web host doesn't keep running.",
        caution: "Uses the Windows policy, which applies to every account on this PC.",
        power: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", name: "AllowNewsAndInterests", value: Val::Dword(0) }],
    },
    Tweak {
        id: "start-web",
        category: Category::Background,
        name: "Remove web results from Start search",
        detail: "Start search shows only apps, files and settings, without Bing results.",
        caution: "Takes effect after Explorer restarts or you sign in again.",
        power: None,
        changes: &[Change { path: r"HKCU\Software\Policies\Microsoft\Windows\Explorer", name: "DisableSearchBoxSuggestions", value: Val::Dword(1) }],
    },
    Tweak {
        id: "background-apps",
        category: Category::Background,
        name: "Stop Store apps running in the background",
        detail: "Stops Microsoft Store apps from running in the background.",
        caution: "Store apps such as Phone Link or Mail stop updating until you open them.",
        power: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", name: "GlobalUserDisabled", value: Val::Dword(1) }],
    },
    Tweak {
        id: "update-sharing",
        category: Category::Background,
        name: "Stop sharing updates with other PCs",
        detail: "Windows downloads updates only from Microsoft and doesn't upload them to other PCs.",
        caution: "",
        power: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", name: "DODownloadMode", value: Val::Dword(0) }],
    },
    Tweak {
        id: "advertising",
        category: Category::Privacy,
        name: "Turn off advertising ID and tailored experiences",
        detail: "Apps can't use an advertising ID to track you, and Windows doesn't use diagnostic data for tips and ads.",
        caution: "",
        power: None,
        changes: &[
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", name: "Enabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Privacy", name: "TailoredExperiencesWithDiagnosticDataEnabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "suggestions",
        category: Category::Privacy,
        name: "Turn off suggested apps and Start suggestions",
        detail: "Stops Windows installing promoted apps on its own and showing suggestions in Start.",
        caution: "",
        power: None,
        changes: &[Change { path: CDM, name: "SilentInstalledAppsEnabled", value: Val::Dword(0) }, Change { path: CDM, name: "SystemPaneSuggestionsEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "telemetry",
        category: Category::Privacy,
        name: "Limit diagnostic data to required",
        detail: "Limits diagnostic data to the required level, the lowest Windows Home allows.",
        caution: "",
        power: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", name: "AllowTelemetry", value: Val::Dword(1) }],
    },
    Tweak {
        id: "activity",
        category: Category::Privacy,
        name: "Turn off activity history",
        detail: "Windows stops recording and uploading the apps and files you use.",
        caution: "",
        power: None,
        changes: &[
            Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", name: "PublishUserActivities", value: Val::Dword(0) },
            Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", name: "UploadUserActivities", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "game-recording",
        category: Category::Gaming,
        name: "Turn off Game Bar background recording",
        detail: "Stops Game Bar recording in the background and capturing clips during games.",
        caution: "",
        power: None,
        changes: &[
            Change { path: r"HKCU\System\GameConfigStore", name: "GameDVR_Enabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", name: "AppCaptureEnabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "mouse-acceleration",
        category: Category::Gaming,
        name: "Turn off mouse acceleration",
        detail: "Turns off Enhance pointer precision, so the pointer moves the same distance however fast you move the mouse.",
        caution: "Takes effect after you sign out and back in.",
        power: None,
        changes: &[
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseSpeed", value: Val::Text("0") },
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseThreshold1", value: Val::Text("0") },
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseThreshold2", value: Val::Text("0") },
        ],
    },
    Tweak {
        id: "battery-turbo",
        category: Category::Power,
        name: "Turn off turbo boost on battery",
        detail: "On battery the CPU stays at its base speed instead of boosting, so it runs cooler and quieter and the battery lasts longer. Plugged in is unchanged.",
        caution: "Heavy work and games are slower on battery. Applies to the power plan in use.",
        power: Some(Power {
            subgroup: "54533251-82be-4824-96c1-47b60b740d00",
            setting: "be337238-0d82-4146-a960-4f3749d470c7",
            dc: 0,
            names: &["Disabled", "Enabled", "Aggressive", "Efficient Enabled", "Efficient Aggressive", "Aggressive At Guaranteed", "Efficient Aggressive At Guaranteed"],
        }),
        changes: &[],
    },
];

pub fn find(id: &str) -> Option<&'static Tweak> {
    TWEAKS.iter().find(|t| t.id == id)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    On,
    Partly,
    Off,
}

fn is_set(c: &Change) -> bool {
    match (checks::reg_read(c.path, c.name), c.value) {
        (Some(checks::RegVal::Int(a)), Val::Dword(b)) => a == b as i64,
        (Some(checks::RegVal::Text(a)), Val::Text(b)) => a.trim() == b,
        (Some(checks::RegVal::Text(a)), Val::Dword(b)) => a.trim() == b.to_string(),
        _ => false,
    }
}

pub fn state(t: &Tweak) -> State {
    if let Some(p) = &t.power {
        return if power_dc(p) == Some(p.dc) { State::On } else { State::Off };
    }
    match t.changes.iter().filter(|c| is_set(c)).count() {
        0 => State::Off,
        n if n == t.changes.len() => State::On,
        _ => State::Partly,
    }
}

/// A value as it was before argus changed it, so Undo can put back exactly that. `None` means it didn't exist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: String,
    pub name: String,
    pub value: Option<SavedValue>,
    /// Whether the key was there; if argus created it, Undo deletes it again once it's empty.
    #[serde(default = "yes")]
    pub key_existed: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedValue {
    /// The registry type number (1 = REG_SZ, 4 = REG_DWORD, ...).
    pub kind: u32,
    pub bytes: Vec<u8>,
}

pub fn snapshot(t: &Tweak) -> Vec<Saved> {
    if let Some(p) = &t.power {
        // Kept as a DWORD in the same shape as registry values; the path marks it as a powercfg setting.
        let value = power_dc(p).map(|v| SavedValue { kind: 4, bytes: v.to_le_bytes().to_vec() });
        return vec![Saved { path: format!("powercfg:{}:{}", p.subgroup, p.setting), name: t.name.to_string(), value, key_existed: true }];
    }
    t.changes
        .iter()
        .map(|c| Saved {
            path: c.path.to_string(),
            name: c.name.to_string(),
            value: checks::open_key(c.path).and_then(|k| k.get_raw_value(c.name).ok()).map(|v| SavedValue { kind: v.vtype as u32, bytes: v.bytes.into_owned() }),
            key_existed: checks::open_key(c.path).is_some(),
        })
        .collect()
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ps_path(reg: &str) -> String {
    let (hive, rest) = reg.split_once('\\').unwrap_or((reg, ""));
    format!("{hive}:\\{rest}")
}

/// Creates the key only when it's missing: `New-Item -Force` on an existing key would replace it and drop its other values.
fn ensure_key(path: &str) -> String {
    format!("if (-not (Test-Path -LiteralPath {p})) {{ New-Item -Path {p} -Force | Out-Null }}", p = q(&ps_path(path)))
}

pub fn apply_script(t: &Tweak) -> String {
    if let Some(p) = &t.power {
        return format!("{}\nWrite-Output {}", power_line(p, p.dc), q(&format!("{}: done", t.name)));
    }
    let mut lines = vec![];
    for c in t.changes {
        let (value, kind, shown) = match c.value {
            Val::Dword(n) => (n.to_string(), "DWord", n.to_string()),
            Val::Text(s) => (q(s), "String", format!("\"{s}\"")),
        };
        lines.push(ensure_key(c.path));
        lines.push(format!("New-ItemProperty -LiteralPath {} -Name {} -Value {value} -PropertyType {kind} -Force | Out-Null", q(&ps_path(c.path)), q(c.name)));
        lines.push(format!("Write-Output {}", q(&format!("{} = {shown}", c.name))));
    }
    lines.join("\n")
}

fn utf16(bytes: &[u8]) -> String {
    let u: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

/// Puts each value back exactly as the snapshot recorded it, or removes it if it didn't exist.
pub fn undo_script(saved: &[Saved]) -> String {
    let mut lines = vec![];
    for s in saved {
        if let Some(rest) = s.path.strip_prefix("powercfg:") {
            let (subgroup, setting) = rest.split_once(':').unwrap_or((rest, ""));
            let value = s.value.as_ref().filter(|v| v.bytes.len() >= 4).map(|v| u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]]));
            if let Some(v) = value {
                lines.push(format!("powercfg /setdcvalueindex SCHEME_CURRENT {subgroup} {setting} {v}\npowercfg /setactive SCHEME_CURRENT"));
                let shown = TWEAKS.iter().filter_map(|t| t.power.as_ref()).find(|p| p.setting == setting).and_then(|p| p.names.get(v as usize)).map(|n| n.to_string()).unwrap_or_else(|| v.to_string());
                lines.push(format!("Write-Output {}", q(&format!("{}: back to {shown} on battery, as it was", s.name))));
            }
            continue;
        }
        let (path, name) = (q(&ps_path(&s.path)), q(&s.name));
        match &s.value {
            None => {
                lines.push(format!("Remove-ItemProperty -LiteralPath {path} -Name {name} -ErrorAction SilentlyContinue"));
                lines.push(format!("Write-Output {}", q(&format!("{}: back to not set, as it was", s.name))));
            }
            Some(v) => {
                let (value, kind) = match v.kind {
                    1 => (q(&utf16(&v.bytes)), "String"),
                    2 => (q(&utf16(&v.bytes)), "ExpandString"),
                    4 if v.bytes.len() >= 4 => (u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]]).to_string(), "DWord"),
                    7 => (format!("@({})", utf16(&v.bytes).split('\0').filter(|x| !x.is_empty()).map(q).collect::<Vec<_>>().join(", ")), "MultiString"),
                    11 if v.bytes.len() >= 8 => (u64::from_le_bytes(v.bytes[..8].try_into().unwrap()).to_string(), "QWord"),
                    _ => (format!("([byte[]]@({}))", v.bytes.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",")), "Binary"),
                };
                lines.push(ensure_key(&s.path));
                lines.push(format!("New-ItemProperty -LiteralPath {path} -Name {name} -Value {value} -PropertyType {kind} -Force | Out-Null"));
                let shown = if kind == "Binary" { "its previous value".to_string() } else { value.trim_matches('\'').to_string() };
                lines.push(format!("Write-Output {}", q(&format!("{}: back to {shown}", s.name))));
            }
        }
    }
    let mut created: Vec<&str> = saved.iter().filter(|s| !s.key_existed).map(|s| s.path.as_str()).collect();
    created.dedup();
    for path in created {
        let p = q(&ps_path(path));
        lines.push(format!(
            "$k = Get-Item -LiteralPath {p} -ErrorAction SilentlyContinue\nif ($k -and $k.ValueCount -eq 0 -and $k.SubKeyCount -eq 0) {{ Remove-Item -LiteralPath {p}; Write-Output {} }}",
            q(&format!("Removed the empty key argus had created: {path}"))
        ));
    }
    lines.join("\n")
}

/// Checked first in an admin script; Windows makes at most one restore point a day and says so as a warning.
pub fn restore_point_script(label: &str) -> String {
    format!(
        "$w = $null\nCheckpoint-Computer -Description {} -RestorePointType MODIFY_SETTINGS -WarningVariable w -WarningAction SilentlyContinue\nif ($w) {{ Write-Output \"No new restore point: $w\" }} else {{ Write-Output 'Restore point created.' }}",
        q(label)
    )
}

/// A check so argus notices if Windows turns the tweak back, built from the tweak's first value.
pub fn check_toml(t: &Tweak) -> String {
    if let Some(p) = &t.power {
        let path = power_path(p).unwrap_or_default();
        return format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = '{path}'\nvalue = \"DCSettingIndex\"\nexpected = {}\n", t.id, t.name, p.dc);
    }
    let c = &t.changes[0];
    let expected = match c.value {
        Val::Dword(n) => n.to_string(),
        Val::Text(s) => format!("'{s}'"),
    };
    format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = '{}'\nvalue = \"{}\"\nexpected = {expected}\n", t.id, t.name, c.path, c.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweak_ids_are_unique_and_checks_parse() {
        let mut seen = std::collections::HashSet::new();
        for t in TWEAKS {
            assert!(seen.insert(t.id), "duplicate {}", t.id);
            assert!(!t.changes.is_empty() || t.power.is_some());
            let cfg: crate::config::Config = toml::from_str(&check_toml(t)).unwrap_or_else(|e| panic!("{}: {e}", t.id));
            assert_eq!(cfg.checks[0].id, format!("tweak-{}", t.id));
        }
    }

    #[test]
    fn scripts_never_replace_whole_keys() {
        for t in TWEAKS {
            let s = apply_script(t);
            assert!(!s.lines().any(|l| l.starts_with("New-Item ")), "{}: {s}", t.id);
        }
    }

    fn ps(script: &str) {
        let st = checks::powershell().args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &format!("$ErrorActionPreference = 'Stop'\n{script}")]).status().unwrap();
        assert!(st.success(), "{script}");
    }

    #[test]
    fn apply_then_undo_round_trips_in_powershell() {
        use winreg::enums::HKEY_CURRENT_USER;
        let sub = format!(r"Software\argus-test-{}", std::process::id());
        let path: &'static str = Box::leak(format!(r"HKCU\{sub}").into_boxed_str());
        let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(&sub).unwrap();
        key.set_value("Keep", &"other value").unwrap();
        key.set_value("Num", &7u32).unwrap();
        let t: &'static Tweak = Box::leak(Box::new(Tweak {
            power: None,
            id: "t",
            category: Category::Privacy,
            name: "t",
            detail: "",
            caution: "",
            changes: Box::leak(Box::new([Change { path, name: "Num", value: Val::Dword(0) }, Change { path, name: "New", value: Val::Text("0") }])),
        }));
        let saved = snapshot(t);
        assert_eq!(state(t), State::Off);
        ps(&apply_script(t));
        assert_eq!(state(t), State::On);
        assert_eq!(key.get_value::<String, _>("Keep").unwrap(), "other value", "other values in the key survive");
        ps(&undo_script(&saved));
        assert_eq!(key.get_value::<u32, _>("Num").unwrap(), 7);
        assert!(key.get_value::<String, _>("New").is_err(), "a value that didn't exist is removed again");
        assert_eq!(key.get_value::<String, _>("Keep").unwrap(), "other value");
        let fresh: &'static str = Box::leak(format!(r"HKCU\{sub}\Fresh").into_boxed_str());
        let t2: &'static Tweak = Box::leak(Box::new(Tweak {
            power: None,
            id: "t2",
            category: Category::Privacy,
            name: "t2",
            detail: "",
            caution: "",
            changes: Box::leak(Box::new([Change { path: fresh, name: "V", value: Val::Dword(1) }])),
        }));
        let saved2 = snapshot(t2);
        ps(&apply_script(t2));
        assert!(key.open_subkey("Fresh").is_ok());
        ps(&undo_script(&saved2));
        assert!(key.open_subkey("Fresh").is_err(), "a key argus created is removed again");
        let _ = winreg::RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&sub);
    }

    #[test]
    fn undo_puts_back_each_previous_value() {
        let saved = vec![
            Saved { path: r"HKCU\A".into(), name: "Gone".into(), value: None, key_existed: true },
            Saved { path: r"HKCU\A".into(), name: "Num".into(), value: Some(SavedValue { kind: 4, bytes: 2u32.to_le_bytes().to_vec() }), key_existed: true },
            Saved { path: r"HKCU\A".into(), name: "Txt".into(), value: Some(SavedValue { kind: 1, bytes: "it's\0".encode_utf16().flat_map(|u| u.to_le_bytes()).collect() }), key_existed: true },
        ];
        let s = undo_script(&saved);
        assert!(s.contains("Remove-ItemProperty -LiteralPath 'HKCU:\\A' -Name 'Gone'"), "{s}");
        assert!(s.contains("-Name 'Num' -Value 2 -PropertyType DWord"), "{s}");
        assert!(s.contains("-Name 'Txt' -Value 'it''s' -PropertyType String"), "{s}");
    }
}
