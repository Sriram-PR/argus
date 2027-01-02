use crate::checks;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq)]
pub enum Category {
    Responsiveness,
    Background,
    Privacy,
    Security,
    Gaming,
    Power,
    Recovery,
    Preferences,
    Ads,
    Ai,
}

impl Category {
    /// The Tweaks tab's categories.
    pub const ALL: [Category; 8] =
        [Category::Responsiveness, Category::Background, Category::Privacy, Category::Security, Category::Gaming, Category::Power, Category::Recovery, Category::Preferences];
    /// Shown on the Apps page instead, with the apps Windows comes with.
    pub const BLOAT: [Category; 2] = [Category::Ads, Category::Ai];

    pub fn title(self) -> &'static str {
        match self {
            Category::Responsiveness => "Responsiveness",
            Category::Background => "Background",
            Category::Privacy => "Privacy",
            Category::Security => "Security",
            Category::Gaming => "Gaming",
            Category::Power => "Power",
            Category::Recovery => "Recovery",
            Category::Preferences => "Preferences",
            Category::Ads => "Ads and suggestions",
            Category::Ai => "AI features",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Val {
    Dword(u32),
    Text(&'static str),
    /// A number kept as text whose `mask` bits are cleared, keeping the rest; `default` stands in when the value is missing.
    BitsOff {
        mask: u32,
        default: u32,
    },
    /// One `key=value;` pair in a text value holding several, keeping the others.
    Pair {
        key: &'static str,
        value: &'static str,
    },
}

/// A change that isn't a registry value argus writes itself.
pub enum Extra {
    /// A Microsoft Defender attack surface reduction rule, by its GUID, set to block.
    Asr(&'static str),
    /// Scheduled tasks turned off, each by its folder and name like `\Microsoft\Windows\Autochk\Proxy`.
    Tasks(&'static [&'static str]),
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
    pub extra: Option<Extra>,
}

impl Tweak {
    pub fn admin(&self) -> bool {
        self.extra.is_some() || self.changes.iter().any(|c| crate::fix::reg_needs_admin(c.path))
    }
}

/// Where Defender keeps attack surface reduction rules: set by policy, then set locally as argus does.
const ASR_KEYS: [&str; 2] =
    [r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender\Windows Defender Exploit Guard\ASR\Rules", r"HKLM\SOFTWARE\Microsoft\Windows Defender\Windows Defender Exploit Guard\ASR\Rules"];

/// A rule's action (1 block, 2 audit, 6 warn, 0 off), or None when it isn't configured.
fn asr_action(id: &str) -> Option<u32> {
    ASR_KEYS.iter().find_map(|k| match checks::reg_read(k, id)? {
        checks::RegVal::Int(n) => Some(n as u32),
        checks::RegVal::Text(t) => t.trim().parse().ok(),
        _ => None,
    })
}

/// Whether a scheduled task is turned on, read from its definition file, which signed-in users can read;
/// None when the task isn't on this PC.
fn task_enabled(task: &str) -> Option<bool> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let bytes = std::fs::read(format!(r"{root}\System32\Tasks{task}")).ok()?;
    Some(task_xml_enabled(&bytes))
}

fn task_xml_enabled(bytes: &[u8]) -> bool {
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    // Triggers carry their own Enabled; the task's own is the one under Settings.
    let settings = text.split_once("<Settings>").and_then(|(_, s)| s.split_once("</Settings>")).map(|(s, _)| s).unwrap_or("");
    !settings.split_whitespace().collect::<String>().contains("<Enabled>false</Enabled>")
}

/// The pairs of a `key=value;` text value, in order.
fn pairs(text: &str) -> Vec<(&str, &str)> {
    text.split(';').filter(|p| !p.trim().is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).collect()
}

/// `text` without `key`'s pair, as Windows writes such values.
fn without_pair(text: &str, key: &str) -> String {
    pairs(text).into_iter().filter(|(k, _)| !k.trim().eq_ignore_ascii_case(key)).map(|(k, v)| format!("{k}={v};")).collect()
}

const POWER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";

pub(crate) fn active_scheme() -> Option<String> {
    match checks::reg_read(&format!(r"{POWER}\User\PowerSchemes"), "ActivePowerScheme")? {
        checks::RegVal::Text(t) => Some(t),
        _ => None,
    }
}

/// Where Windows keeps the active plan's own value for the setting, once it has been changed.
fn power_path(p: &Power) -> Option<String> {
    Some(format!(r"{POWER}\User\PowerSchemes\{}\{}\{}", active_scheme()?, p.subgroup, p.setting))
}

fn int(v: Option<checks::RegVal>) -> Option<u32> {
    match v {
        Some(checks::RegVal::Int(n)) => Some(n as u32),
        _ => None,
    }
}

/// The active plan's battery value, or the plan's default when it was never changed.
pub(crate) fn power_dc(p: &Power) -> Option<u32> {
    int(checks::reg_read(&power_path(p)?, "DCSettingIndex")).or_else(|| power_default(p))
}

/// The battery value the active plan comes with.
fn power_default(p: &Power) -> Option<u32> {
    int(checks::reg_read(&format!(r"{POWER}\PowerSettings\{}\{}\DefaultPowerSchemeValues\{}", p.subgroup, p.setting, active_scheme()?), "DcSettingIndex"))
}

/// powercfg reports failure only through its exit code, which PowerShell doesn't treat as an error.
const CHECK: &str = "if ($LASTEXITCODE) { throw \"powercfg stopped with exit code $LASTEXITCODE\" }";

fn power_line(p: &Power, value: u32) -> String {
    format!("powercfg /setdcvalueindex SCHEME_CURRENT {} {} {value}\n{CHECK}\npowercfg /setactive SCHEME_CURRENT\n{CHECK}", p.subgroup, p.setting)
}

const ADVANCED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const CDM: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const EXPLORER_RESTART: &str = "Takes effect after Explorer restarts or you sign in again.";

// Policy keys are used where Windows 11 ignores or blocks the plain setting (Widgets, Start web results).
pub const TWEAKS: &[Tweak] = &[
    Tweak {
        id: "transparency",
        category: Category::Responsiveness,
        name: "Turn off transparency effects",
        detail: "Turns off the see-through effect in Start, the taskbar and Settings.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", name: "EnableTransparency", value: Val::Dword(0) }],
    },
    Tweak {
        id: "animations",
        category: Category::Responsiveness,
        name: "Turn off window and taskbar animations",
        detail: "Windows appear and minimise instantly, and the taskbar stops animating.",
        caution: "Takes full effect after you sign out and back in.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Control Panel\Desktop\WindowMetrics", name: "MinAnimate", value: Val::Text("0") }, Change { path: ADVANCED, name: "TaskbarAnimations", value: Val::Dword(0) }],
    },
    Tweak {
        id: "end-task",
        category: Category::Responsiveness,
        name: "Add End task to the taskbar",
        detail: "Adds End task to a taskbar button's right-click menu, to close a stuck app without Task Manager.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", name: "TaskbarEndTask", value: Val::Dword(1) }],
    },
    Tweak {
        id: "startup-delay",
        category: Category::Responsiveness,
        name: "Start startup apps without waiting",
        detail: "Apps that start with Windows start right after you sign in, instead of after the delay Windows adds.",
        caution: "On a slower PC the desktop can be sluggish for a moment while they all start. Takes effect at the next sign-in.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", name: "StartupDelayInMSec", value: Val::Dword(0) }],
    },
    Tweak {
        id: "widgets",
        category: Category::Background,
        name: "Turn off Widgets",
        detail: "Turns off the Widgets board and its taskbar button, so its web host doesn't keep running.",
        caution: "Uses the Windows policy, which applies to every account on this PC.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", name: "AllowNewsAndInterests", value: Val::Dword(0) }],
    },
    Tweak {
        id: "start-web",
        category: Category::Ads,
        name: "Remove web results from Start search",
        detail: "Start search shows only apps, files and settings, without Bing results.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Policies\Microsoft\Windows\Explorer", name: "DisableSearchBoxSuggestions", value: Val::Dword(1) }],
    },
    Tweak {
        id: "background-apps",
        category: Category::Background,
        name: "Stop Store apps running in the background",
        detail: "Stops Microsoft Store apps from running in the background.",
        caution: "Store apps such as Phone Link or Mail stop updating until you open them.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", name: "GlobalUserDisabled", value: Val::Dword(1) }],
    },
    Tweak {
        id: "update-sharing",
        category: Category::Background,
        name: "Stop sharing updates with other PCs",
        detail: "Windows downloads updates only from Microsoft and doesn't upload them to other PCs.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", name: "DODownloadMode", value: Val::Dword(0) }],
    },
    Tweak {
        id: "driver-updates",
        category: Category::Background,
        name: "Stop Windows Update installing drivers",
        detail: "Windows Update stops offering drivers, so it doesn't replace a graphics driver you installed yourself.",
        caution: "Uses the Windows Update policy, which applies to every account. You get no driver fixes from Windows Update, so update drivers yourself. Microsoft lists this policy for Pro and up, and some people report Windows still replacing a graphics driver.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", name: "ExcludeWUDriversInQualityUpdate", value: Val::Dword(1) }],
    },
    Tweak {
        id: "device-apps",
        category: Category::Background,
        name: "Stop Windows installing device makers' apps",
        detail: "When you plug in a device, Windows stops downloading its maker's app and custom icons. Drivers still install. The same as choosing No in Device Installation Settings.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata", name: "PreventDeviceMetadataFromNetwork", value: Val::Dword(1) }],
    },
    Tweak {
        id: "asr-drivers",
        category: Category::Security,
        name: "Block vulnerable drivers from being installed",
        detail: "Turns on Microsoft Defender's rule that stops apps writing signed drivers with known security holes to disk, a way attackers get into Windows' kernel. Drivers already installed still load.",
        caution: "Older fan, RGB and hardware monitoring tools that install the WinRing0 driver may fail to install; Defender already flags that driver on its own. Needs Microsoft Defender as the active antivirus with real-time protection on. Defender shows nothing for these rules under Windows Security; Undo here takes it off again.",
        power: None,
        extra: Some(Extra::Asr("56a863a9-875e-4185-98a7-b882c64b5ce5")),
        changes: &[],
    },
    Tweak {
        id: "asr-wmi",
        category: Category::Security,
        name: "Block programs hiding in WMI to run again",
        detail: "Turns on Microsoft Defender's rule that stops programs setting up WMI event subscriptions, a hidden way malware makes itself run again after it's removed or the PC restarts.",
        caution: "Microsoft lists no home apps this affects; Configuration Manager, used by workplaces, is the known one. Needs Microsoft Defender as the active antivirus with real-time protection on. Defender shows nothing for these rules under Windows Security; Undo here takes it off again.",
        power: None,
        extra: Some(Extra::Asr("e6db77e5-3df2-4cf1-b95a-636979351e5b")),
        changes: &[],
    },
    Tweak {
        id: "asr-email",
        category: Category::Security,
        name: "Block programs and scripts from email",
        detail: "Turns on Microsoft Defender's rule that stops programs (.exe, .dll, .scr) and scripts (.ps1, .vbs, .js) opened from Outlook or from webmail in a browser from running.",
        caution: "Blocks happen without a notification unless Defender's cloud protection level is set to High or above. Needs Microsoft Defender as the active antivirus with real-time protection on. Defender shows nothing for these rules under Windows Security; Undo here takes it off again.",
        power: None,
        extra: Some(Extra::Asr("be9ba2d9-53ea-4cdc-84e5-9b1eeee46550")),
        changes: &[],
    },
    Tweak {
        id: "asr-scripts",
        category: Category::Security,
        name: "Block scripts from starting what they download",
        detail: "Turns on Microsoft Defender's rule that stops JavaScript and VBScript files from launching programs they downloaded, a common way malware gets in.",
        caution: "A few old installers work this way and would be stopped. Blocks happen without a notification unless Defender's cloud protection level is set to High or above. Needs Microsoft Defender as the active antivirus with real-time protection on. Defender shows nothing for these rules under Windows Security; Undo here takes it off again.",
        power: None,
        extra: Some(Extra::Asr("d3e037e1-3eb8-44c8-a917-57927947596d")),
        changes: &[],
    },
    Tweak {
        id: "autorun",
        category: Category::Security,
        name: "Turn off AutoRun",
        detail: "Windows never runs the program a CD or DVD names in its autorun file when you insert it. Windows already ignores those files on USB drives. AutoPlay, which asks what to do with a new drive, stays as you set it.",
        caution: "Applies to every account on this PC. Takes effect after Explorer restarts or you sign in again.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", name: "NoAutorun", value: Val::Dword(1) }],
    },
    Tweak {
        id: "remote-assistance",
        category: Category::Security,
        name: "Turn off Remote Assistance",
        detail: "Nobody can be invited to see or control this PC through Windows Remote Assistance. The same as unticking Allow Remote Assistance connections in System Properties. Quick Assist is separate and keeps working.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\Remote Assistance", name: "fAllowToGetHelp", value: Val::Dword(0) }],
    },
    Tweak {
        id: "llmnr",
        category: Category::Security,
        name: "Turn off LLMNR name lookups",
        detail: "Windows stops answering and asking for PC names on the local network through LLMNR, an old way of finding them that attackers on the same network can answer falsely to capture sign-in details. Microsoft is moving Windows to mDNS for this.",
        caution: "On a home network, finding another PC or a NAS by its name may stop working if that device only answers LLMNR; its IP address still works. Applies to every account on this PC. Takes effect after a restart.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient", name: "EnableMulticast", value: Val::Dword(0) }],
    },
    Tweak {
        id: "edge-background",
        category: Category::Background,
        name: "Stop Edge running in the background",
        detail: "Edge stops starting with Windows to open faster (Startup boost) and stops running after you close it.",
        caution: "Uses Edge's policies, which apply to every account; Edge then says it's managed by your organization. Edge picks this up within about 15 minutes or when it restarts; an Edge already running in the background keeps running until you quit it from its tray icon.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Edge", name: "StartupBoostEnabled", value: Val::Dword(0) }, Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Edge", name: "BackgroundModeEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "wpbt",
        category: Category::Background,
        name: "Stop the PC maker's firmware installing its app",
        detail: "Some PCs' firmware makes Windows run a program at every startup, usually an installer for the maker's app (such as Armoury Crate), which comes back even after a clean install of Windows. This stops it.",
        caution: "Not a setting Microsoft documents. Drivers from Windows Update aren't affected; if the maker's app brought drivers or features you want, install it from their website. Don't use this on a work or school PC, where it can stop anti-theft or device-management software. Takes effect after a restart.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager", name: "DisableWpbtExecution", value: Val::Dword(1) }],
    },
    Tweak {
        id: "advertising",
        category: Category::Privacy,
        name: "Turn off advertising ID and tailored experiences",
        detail: "Apps can't use an advertising ID to track you, and Windows doesn't use diagnostic data for tips and ads.",
        caution: "",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", name: "Enabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Privacy", name: "TailoredExperiencesWithDiagnosticDataEnabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "suggestions",
        category: Category::Ads,
        name: "Stop Windows installing promoted apps",
        detail: "Stops Windows installing promoted apps, such as games, on its own.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: CDM, name: "SilentInstalledAppsEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "start-promotions",
        category: Category::Ads,
        name: "Turn off tips and promotions in Start",
        detail: "Start stops recommending tips, shortcuts and new apps, and stops showing account notifications.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "Start_IrisRecommendations", value: Val::Dword(0) }, Change { path: ADVANCED, name: "Start_AccountNotifications", value: Val::Dword(0) }],
    },
    Tweak {
        id: "settings-suggestions",
        category: Category::Ads,
        name: "Turn off suggested content in Settings",
        detail: "The same as turning off Show me suggested content in the Settings app, under Privacy & security > Recommendations & offers.",
        caution: "",
        power: None,
        extra: None,
        changes: &[
            Change { path: CDM, name: "SubscribedContent-338393Enabled", value: Val::Dword(0) },
            Change { path: CDM, name: "SubscribedContent-353694Enabled", value: Val::Dword(0) },
            Change { path: CDM, name: "SubscribedContent-353696Enabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "windows-tips",
        category: Category::Ads,
        name: "Turn off tips, welcome screens and setup reminders",
        detail: "The same as turning off the three switches under System > Notifications > Additional settings: the welcome screen after updates, suggestions to finish setting up the PC, and tips.",
        caution: "",
        power: None,
        extra: None,
        changes: &[
            Change { path: CDM, name: "SubscribedContent-338389Enabled", value: Val::Dword(0) },
            Change { path: CDM, name: "SubscribedContent-310093Enabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement", name: "ScoobeSystemSettingEnabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "lock-screen-tips",
        category: Category::Ads,
        name: "Turn off tips on the lock screen",
        detail: "Stops fun facts, tips and tricks on the lock screen. Windows shows them only when the lock screen is a picture or slideshow.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: CDM, name: "RotatingLockScreenOverlayEnabled", value: Val::Dword(0) }, Change { path: CDM, name: "SubscribedContent-338387Enabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "explorer-sync-ads",
        category: Category::Ads,
        name: "Turn off OneDrive notices in File Explorer",
        detail: "File Explorer stops showing notifications from sync providers such as OneDrive.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "ShowSyncProviderNotifications", value: Val::Dword(0) }],
    },
    Tweak {
        id: "search-highlights",
        category: Category::Ads,
        name: "Turn off search highlights",
        detail: "Search stops showing daily highlights and trending content.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\SearchSettings", name: "IsDynamicSearchBoxEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "phone-suggestions",
        category: Category::Ads,
        name: "Turn off phone suggestions",
        detail: "The same as turning off Show me suggestions for using my mobile device with Windows, under Bluetooth & devices > Mobile devices. Phone Link keeps working.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Mobility", name: "OptedIn", value: Val::Dword(0) }],
    },
    Tweak {
        id: "spotlight-icon",
        category: Category::Ads,
        name: "Hide the Learn about this picture icon",
        detail: "Removes the icon Windows Spotlight puts on the desktop. The picture still changes each day.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel", name: "{2cc5ca98-6485-489a-920e-b3e88a6ccce3}", value: Val::Dword(1) }],
    },
    Tweak {
        id: "suggested-notifications",
        category: Category::Ads,
        name: "Turn off Suggested notifications",
        detail: "Stops notifications Windows sends to promote Microsoft apps and services. The same as turning off Suggested under System > Notifications.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested", name: "Enabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "backup-reminders",
        category: Category::Ads,
        name: "Turn off backup reminder notifications",
        detail: "Stops the notifications asking you to back up your PC with Windows Backup. The backup banners in Settings and File Explorer stay.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.BackupReminder", name: "Enabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "settings-notifications",
        category: Category::Ads,
        name: "Turn off notifications in Settings",
        detail: "The same as turning off Show me notifications in the Settings app, under Privacy & security > Recommendations & offers. Required notifications still show.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\SystemSettings\AccountNotifications", name: "EnableAccountNotifications", value: Val::Dword(0) }],
    },
    Tweak {
        id: "share-suggestions",
        category: Category::Ads,
        name: "Turn off suggested apps when sharing",
        detail: "The same as turning off Show me suggested apps in share surfaces, under System > Share.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\CDP", name: "EnablePromotionalAppsForShare", value: Val::Dword(0) }],
    },
    Tweak {
        id: "start-phone",
        category: Category::Ads,
        name: "Hide the phone panel in Start",
        detail: "The same as turning off Show mobile device in Start, under Personalization > Start. The panel only appears with Phone Link and a paired phone.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Start\Companions\Microsoft.YourPhone_8wekyb3d8bbwe", name: "IsEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "ask-copilot",
        category: Category::Ai,
        name: "Remove Ask Copilot from right-click menus",
        detail: "Hides the Ask Copilot entry the Copilot app adds to File Explorer's right-click menu. Copilot itself stays. Does nothing if the Copilot app isn't installed.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked", name: "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}", value: Val::Text("") }],
    },
    Tweak {
        id: "online-tips",
        category: Category::Ads,
        name: "Stop Settings fetching online tips",
        detail: "Settings stops contacting Microsoft for tips and help content to show on its pages.",
        caution: "Uses a Windows policy, which applies to every account. Microsoft documents it for Pro and above; on Home it may have no effect.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer", name: "AllowOnlineTips", value: Val::Dword(0) }],
    },
    Tweak {
        id: "recall",
        category: Category::Ai,
        name: "Turn off Recall",
        detail: "Recall stops saving snapshots of your screen, and the snapshots already saved are deleted. Only Copilot+ PCs have Recall.",
        caution: "Uses the Windows AI policy, for your account and the whole PC. Microsoft documents it for Windows Pro and above; on Home it may have no effect.",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\Software\Policies\Microsoft\Windows\WindowsAI", name: "DisableAIDataAnalysis", value: Val::Dword(1) },
            Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsAI", name: "DisableAIDataAnalysis", value: Val::Dword(1) },
        ],
    },
    Tweak {
        id: "edge-ai-model",
        category: Category::Ai,
        name: "Stop Edge downloading its AI model",
        detail: "Microsoft Edge stops downloading the AI model it runs on the PC itself, and deletes it if it's already there, freeing disk space. Edge's other features stay.",
        caution: "Uses an Edge policy, which applies to every account; Edge then says it's managed by your organization. Edge picks this up within about 15 minutes or when it restarts.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Edge", name: "GenAILocalFoundationalModelSettings", value: Val::Dword(1) }],
    },
    Tweak {
        id: "notepad-ai",
        category: Category::Ai,
        name: "Turn off AI in Notepad",
        detail: "Removes Copilot, Rewrite, Summarize and the other AI features from Notepad.",
        caution: "Uses the Notepad policy, which applies to every account on this PC.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\WindowsNotepad", name: "DisableAIFeatures", value: Val::Dword(1) }],
    },
    Tweak {
        id: "paint-ai",
        category: Category::Ai,
        name: "Turn off AI in Paint",
        detail: "Turns off Cocreator, Image Creator and Generative fill, the AI features in Paint that Windows lets you turn off. Paint's Copilot button stays, and so do Remove background and Generative erase, which have no off switch.",
        caution: "Uses the Paint policy, which applies to every account on this PC.",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint", name: "DisableCocreator", value: Val::Dword(1) },
            Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint", name: "DisableImageCreator", value: Val::Dword(1) },
            Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint", name: "DisableGenerativeFill", value: Val::Dword(1) },
        ],
    },
    Tweak {
        id: "telemetry",
        category: Category::Privacy,
        name: "Limit diagnostic data to required",
        detail: "Limits diagnostic data to the required level, the lowest Windows Home allows.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", name: "AllowTelemetry", value: Val::Dword(1) }],
    },
    Tweak {
        id: "activity",
        category: Category::Privacy,
        name: "Turn off activity history",
        detail: "Windows stops recording and uploading the apps and files you use.",
        caution: "",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", name: "PublishUserActivities", value: Val::Dword(0) },
            Change { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", name: "UploadUserActivities", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "feedback-requests",
        category: Category::Privacy,
        name: "Stop Windows asking for feedback",
        detail: "The same as setting Feedback frequency to Never, under Privacy & security > Diagnostics & feedback.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Siuf\Rules", name: "NumberOfSIUFInPeriod", value: Val::Dword(0) }, Change { path: r"HKCU\Software\Microsoft\Siuf\Rules", name: "PeriodInNanoSeconds", value: Val::Dword(0) }],
    },
    Tweak {
        id: "app-launch-tracking",
        category: Category::Privacy,
        name: "Stop tracking which apps you open",
        detail: "Turns off Let Windows improve Start and search results by tracking app launches, under Privacy & security > General. Start's Most used list empties and its switch greys out.",
        caution: "Takes effect after Explorer restarts or you sign in again.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "Start_TrackProgs", value: Val::Dword(0) }],
    },
    Tweak {
        id: "usage-tasks",
        category: Category::Privacy,
        name: "Turn off usage data and feedback survey tasks",
        detail: "Turns off five scheduled tasks: the Customer Experience Improvement Program's Consolidator and UsbCeip, Autochk's Proxy, which sends disk check data, and the two Feedback tasks that fetch survey prompts. Tasks Windows Update relies on are left alone.",
        caution: "Windows updates can turn them back on. A task that isn't on this PC is skipped.",
        power: None,
        extra: Some(Extra::Tasks(&[
            r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
            r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
            r"\Microsoft\Windows\Autochk\Proxy",
            r"\Microsoft\Windows\Feedback\Siuf\DmClient",
            r"\Microsoft\Windows\Feedback\Siuf\DmClientOnScenarioDownload",
        ])),
        changes: &[],
    },
    Tweak {
        id: "inking-typing",
        category: Category::Privacy,
        name: "Turn off Improve inking and typing",
        detail: "Windows stops sending what you type and handwrite to Microsoft to improve recognition. The same as the switch under Privacy & security > Diagnostics & feedback.",
        caution: "Already off when diagnostic data is limited to required, as the tweak above does.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Input\TIPC", name: "Enabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "language-list",
        category: Category::Privacy,
        name: "Stop websites reading your language list",
        detail: "Turns off Let websites show me locally relevant content by accessing my language list, under Privacy & security > General.",
        caution: "Takes effect after you sign out and back in.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Control Panel\International\User Profile", name: "HttpAcceptLanguageOptOut", value: Val::Dword(1) }],
    },
    Tweak {
        id: "explorer-recent",
        category: Category::Privacy,
        name: "Hide recent and frequent files in File Explorer",
        detail: "File Explorer's Home stops showing recently used files, frequently used folders and files from Office.com, the same as unticking them in Folder Options.",
        caution: "Turning off recent files also clears their history. Applies to File Explorer windows opened afterwards.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer", name: "ShowRecent", value: Val::Dword(0) }, Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer", name: "ShowFrequent", value: Val::Dword(0) }, Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer", name: "ShowCloudFilesInQuickAccess", value: Val::Dword(0) }],
    },
    Tweak {
        id: "typing-dictionary",
        category: Category::Privacy,
        name: "Turn off the custom inking and typing dictionary",
        detail: "Windows stops learning words from your typing, handwriting and contacts. The same as turning off Custom inking and typing dictionary, under Privacy & security > Inking & typing personalization.",
        caution: "Clears the words Windows has learned so far.",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\Software\Microsoft\InputPersonalization", name: "RestrictImplicitInkCollection", value: Val::Dword(1) },
            Change { path: r"HKCU\Software\Microsoft\InputPersonalization", name: "RestrictImplicitTextCollection", value: Val::Dword(1) },
            Change { path: r"HKCU\Software\Microsoft\InputPersonalization\TrainedDataStore", name: "HarvestContacts", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "online-speech",
        category: Category::Privacy,
        name: "Turn off online speech recognition",
        detail: "Speech stays on the PC instead of going to Microsoft's online service. The same as turning off Online speech recognition, under Privacy & security > Speech.",
        caution: "Voice typing (Windows + H) stops working; Narrator and Voice access keep working.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", name: "HasAccepted", value: Val::Dword(0) }],
    },
    Tweak {
        id: "telemetry-service",
        category: Category::Privacy,
        name: "Turn off the diagnostic data service",
        detail: "Stops Connected User Experiences and Telemetry, the service that sends diagnostic data to Microsoft, from starting with Windows.",
        caution: "Takes effect after a restart. The Diagnostic Data Viewer needs it. Windows may turn it back on after an update, so Watch it.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Services\DiagTrack", name: "Start", value: Val::Dword(4) }],
    },
    Tweak {
        id: "file-extensions",
        category: Category::Privacy,
        name: "Show file extensions",
        detail: "File Explorer shows extensions such as .exe and .pdf, so a file named invoice.pdf.exe can't pass for a PDF.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "HideFileExt", value: Val::Dword(0) }],
    },
    Tweak {
        id: "keyboard-shortcuts",
        category: Category::Gaming,
        name: "Turn off the Sticky, Filter and Toggle Keys shortcuts",
        detail: "Pressing Shift five times, holding Right Shift or holding Num Lock no longer pops up an accessibility prompt mid-game. The features themselves stay as you set them.",
        caution: "Takes effect after you sign out and back in.",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\Control Panel\Accessibility\StickyKeys", name: "Flags", value: Val::BitsOff { mask: 4, default: 510 } },
            Change { path: r"HKCU\Control Panel\Accessibility\Keyboard Response", name: "Flags", value: Val::BitsOff { mask: 4, default: 126 } },
            Change { path: r"HKCU\Control Panel\Accessibility\ToggleKeys", name: "Flags", value: Val::BitsOff { mask: 4, default: 62 } },
        ],
    },
    Tweak {
        id: "keyboard-shortcuts-signin",
        category: Category::Gaming,
        name: "Turn off the Sticky, Filter and Toggle Keys shortcuts at sign-in",
        detail: "The same shortcuts, turned off on the sign-in and lock screen, which has its own settings.",
        caution: "Changes the sign-in screen for every account. Takes effect the next time the sign-in screen shows.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKU\.DEFAULT\Control Panel\Accessibility\StickyKeys", name: "Flags", value: Val::BitsOff { mask: 4, default: 510 } }, Change { path: r"HKU\.DEFAULT\Control Panel\Accessibility\Keyboard Response", name: "Flags", value: Val::BitsOff { mask: 4, default: 126 } }, Change { path: r"HKU\.DEFAULT\Control Panel\Accessibility\ToggleKeys", name: "Flags", value: Val::BitsOff { mask: 4, default: 62 } }],
    },
    Tweak {
        id: "game-recording",
        category: Category::Gaming,
        name: "Turn off Game Bar background recording",
        detail: "Stops Game Bar recording in the background and capturing clips during games, including Record what happened under Gaming > Captures.",
        caution: "",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\System\GameConfigStore", name: "GameDVR_Enabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", name: "AppCaptureEnabled", value: Val::Dword(0) },
            Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", name: "HistoricalCaptureEnabled", value: Val::Dword(0) },
        ],
    },
    Tweak {
        id: "windowed-games",
        category: Category::Gaming,
        name: "Turn on optimizations for windowed games",
        detail: "DirectX 10 and 11 games running in a window or borderless switch to a newer way of showing frames, which Microsoft says lowers latency and lets Auto HDR and variable refresh rate work. The same as the switch under System > Display > Graphics > Advanced graphics settings.",
        caution: "Other graphics settings kept in the same place stay as they are. Takes effect when you restart the game. If an older game misbehaves, turn it off for that game in Graphics settings.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences", name: "DirectXUserGlobalSettings", value: Val::Pair { key: "SwapEffectUpgradeEnable", value: "1" } }],
    },
    Tweak {
        id: "mouse-acceleration",
        category: Category::Gaming,
        name: "Turn off mouse acceleration",
        detail: "Turns off Enhance pointer precision, so the pointer moves the same distance however fast you move the mouse.",
        caution: "Takes effect after you sign out and back in.",
        power: None,
        extra: None,
        changes: &[
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseSpeed", value: Val::Text("0") },
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseThreshold1", value: Val::Text("0") },
            Change { path: r"HKCU\Control Panel\Mouse", name: "MouseThreshold2", value: Val::Text("0") },
        ],
    },
    Tweak {
        id: "fast-startup",
        category: Category::Power,
        name: "Turn off Fast Startup",
        detail: "Shut down fully instead of saving Windows to disk, so each start begins fresh with drivers loaded anew. Restart already works this way.",
        caution: "Starting from off takes a few seconds longer. Takes effect at the next shutdown.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power", name: "HiberbootEnabled", value: Val::Dword(0) }],
    },
    Tweak {
        id: "registry-backup",
        category: Category::Recovery,
        name: "Keep a backup of the registry",
        detail: "Windows copies the registry to System32\\config\\RegBack when it restarts, then about every 10 days during maintenance while plugged in, keeping one copy. It stopped doing this by default; the copy can get a PC that won't start going again, restored from the recovery environment.",
        caution: "Microsoft documents this for Windows 10 and recommends restore points for going back. Takes effect after a restart.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Configuration Manager", name: "EnablePeriodicBackup", value: Val::Dword(1) }],
    },
    Tweak {
        id: "taskbar-left",
        category: Category::Preferences,
        name: "Line up taskbar icons on the left",
        detail: "The taskbar's icons and Start button sit on the left, as in Windows 10, instead of in the centre.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "TaskbarAl", value: Val::Dword(0) }],
    },
    Tweak {
        id: "task-view-button",
        category: Category::Preferences,
        name: "Hide the Task View button",
        detail: "Removes the Task View button from the taskbar. Win+Tab still opens Task View.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "ShowTaskViewButton", value: Val::Dword(0) }],
    },
    Tweak {
        id: "taskbar-never-combine",
        category: Category::Preferences,
        name: "Never combine taskbar buttons",
        detail: "Each open window gets its own taskbar button with its title, on every screen, instead of being grouped under its app.",
        caution: "Needs Windows 11 updated since late 2023. Takes effect after Explorer restarts or you sign in again.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "TaskbarGlomLevel", value: Val::Dword(2) }, Change { path: ADVANCED, name: "MMTaskbarGlomLevel", value: Val::Dword(2) }],
    },
    Tweak {
        id: "search-icon",
        category: Category::Preferences,
        name: "Show search as an icon on the taskbar",
        detail: "The taskbar's search box becomes a search icon, the same as Search icon only in Taskbar settings.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", name: "SearchboxTaskbarMode", value: Val::Dword(1) }],
    },
    Tweak {
        id: "clock-seconds",
        category: Category::Preferences,
        name: "Show seconds on the taskbar clock",
        detail: "The clock in the corner of the taskbar shows seconds too.",
        caution: "Uses a little more power, as Windows notes on its own switch. Takes effect after Explorer restarts or you sign in again.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "ShowSecondsInSystemClock", value: Val::Dword(1) }],
    },
    Tweak {
        id: "explorer-compact",
        category: Category::Preferences,
        name: "Use compact view in File Explorer",
        detail: "Less space between files and folders in File Explorer, so more fit, as in Windows 10.",
        caution: "Applies to File Explorer windows opened afterwards.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "UseCompactMode", value: Val::Dword(1) }],
    },
    Tweak {
        id: "explorer-this-pc",
        category: Category::Preferences,
        name: "Open File Explorer to This PC",
        detail: "File Explorer opens on This PC, showing your drives, instead of Home.",
        caution: "Applies to File Explorer windows opened afterwards.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "LaunchTo", value: Val::Dword(1) }],
    },
    Tweak {
        id: "explorer-checkboxes",
        category: Category::Preferences,
        name: "Show checkboxes for selecting files",
        detail: "File Explorer shows a checkbox on each file and folder, for selecting several without holding Ctrl.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "AutoCheckSelect", value: Val::Dword(1) }],
    },
    Tweak {
        id: "long-paths",
        category: Category::Preferences,
        name: "Allow file paths longer than 260 characters",
        detail: "Apps built for it can use file and folder paths longer than 260 characters, which some game mods and developer tools need. File Explorer itself still can't open them.",
        caution: "Applies to every account on this PC.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem", name: "LongPathsEnabled", value: Val::Dword(1) }],
    },
    Tweak {
        id: "verbose-status",
        category: Category::Preferences,
        name: "Show what Windows is doing at startup and shutdown",
        detail: "While Windows starts, shuts down, signs in or signs out, it says what it's working on instead of just Please wait, which helps find what makes it slow.",
        caution: "Applies to every account on this PC. Takes effect the next time Windows starts, shuts down or you sign in.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", name: "VerboseStatus", value: Val::Dword(1) }],
    },
    Tweak {
        id: "copy-details",
        category: Category::Preferences,
        name: "Show details when copying files",
        detail: "File Explorer's copy and move window opens with More details shown: speed, time left and the number of items.",
        caution: "",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\OperationStatusManager", name: "EnthusiastMode", value: Val::Dword(1) }],
    },
    Tweak {
        id: "battery-percentage",
        category: Category::Preferences,
        name: "Show the battery percentage on the taskbar",
        detail: "The same as turning on Battery percentage under System > Power & battery.",
        caution: "Only on PCs with a battery, with Windows updated since October 2025.",
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "IsBatteryPercentageEnabled", value: Val::Dword(1) }],
    },
    Tweak {
        id: "hidden-files",
        category: Category::Preferences,
        name: "Show hidden files and folders",
        detail: "File Explorer shows files and folders marked hidden. Windows' own protected system files stay hidden.",
        caution: EXPLORER_RESTART,
        power: None,
        extra: None,
        changes: &[Change { path: ADVANCED, name: "Hidden", value: Val::Dword(1) }],
    },
    Tweak {
        id: "num-lock",
        category: Category::Preferences,
        name: "Turn Num Lock on at sign-in",
        detail: "Num Lock is on at the sign-in screen. Once you're signed in, Windows keeps it as you last left it.",
        caution: "Changes the sign-in screen for every account. Takes effect after a full restart; with Fast Startup on, shutting down and starting again doesn't pick it up. Some PCs' firmware sets Num Lock itself.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKU\.DEFAULT\Control Panel\Keyboard", name: "InitialKeyboardIndicators", value: Val::Text("2147483650") }],
    },
    Tweak {
        id: "utc-clock",
        category: Category::Preferences,
        name: "Keep the hardware clock in UTC, for dual boot",
        detail: "For a PC that also runs Linux or macOS: they keep the PC's hardware clock in UTC while Windows keeps local time, so after switching the clock is off by your time zone's offset. This makes Windows use UTC too.",
        caution: "Only for dual boot, and set only one side: not this and Linux's local-time setting both. Microsoft calls this setting unsupported; its old problems were on Windows 7 and earlier. Takes effect after a restart; if the clock is off then, sync it under Settings > Time & language > Date & time.",
        power: None,
        extra: None,
        changes: &[Change { path: r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation", name: "RealTimeIsUniversal", value: Val::Dword(1) }],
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
        extra: None,
        changes: &[],
    },
];

/// Tweaks whose value Windows' UserChoice Protection Driver refuses to let other programs write, with the Settings
/// page that changes it instead. Writing AllowNewsAndInterests fails with "unauthorized operation" on 25H2.
pub fn protected_setting(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "widgets" => Some(("Settings → Personalization → Taskbar → Widgets", "ms-settings:taskbar")),
        _ => None,
    }
}

/// Why a tweak can't do anything on this PC, if so, shown instead of Apply.
pub fn not_applicable(id: &str) -> Option<&'static str> {
    match id {
        "wpbt" if !firmware_has_wpbt() => Some("This PC's firmware doesn't have one, so there's nothing to stop."),
        "recall" if !has_recall() => Some("This PC doesn't have Recall."),
        _ => None,
    }
}

/// Whether Windows' AI experience package, which Recall and Click to Do run in, is installed for this account.
/// Read once: it arrives or goes with a Windows update.
fn has_recall() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| {
        checks::open_key(r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages")
            .is_some_and(|k| k.enum_keys().flatten().any(|n| n.starts_with("MicrosoftWindows.Client.AIX_")))
    })
}

/// Whether the firmware offers Windows a program to run at startup (its WPBT table), read without admin.
pub fn firmware_has_wpbt() -> bool {
    use windows_sys::Win32::System::SystemInformation::{EnumSystemFirmwareTables, ACPI};
    let acpi = ACPI;
    let size = unsafe { EnumSystemFirmwareTables(acpi, std::ptr::null_mut(), 0) };
    if size == 0 {
        return false;
    }
    let mut buf = vec![0u8; size as usize];
    let got = unsafe { EnumSystemFirmwareTables(acpi, buf.as_mut_ptr(), size) } as usize;
    // Each table's four-letter signature, as the firmware names it.
    firmware_tables(&buf[..got.min(buf.len())]).iter().any(|sig| sig == b"WPBT")
}

fn firmware_tables(buf: &[u8]) -> Vec<[u8; 4]> {
    buf.as_chunks::<4>().0.to_vec()
}

/// Whether the UserChoice Protection Driver is set to run: its service exists and isn't disabled.
pub fn ucpd_active() -> bool {
    match checks::reg_read(r"HKLM\SYSTEM\CurrentControlSet\Services\UCPD", "Start") {
        Some(checks::RegVal::Int(n)) => n != 4,
        _ => false,
    }
}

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
        (Some(checks::RegVal::Text(a)), Val::BitsOff { mask, .. }) => a.trim().parse::<u32>().is_ok_and(|n| n & mask == 0),
        (Some(checks::RegVal::Text(a)), Val::Pair { key, value }) => pairs(&a).iter().any(|(k, v)| k.trim().eq_ignore_ascii_case(key) && v.trim() == value),
        _ => false,
    }
}

pub fn state(t: &Tweak) -> State {
    if let Some(p) = &t.power {
        return if power_dc(p) == Some(p.dc) { State::On } else { State::Off };
    }
    let (set, all) = match &t.extra {
        Some(Extra::Asr(id)) => ((asr_action(id) == Some(1)) as usize, 1),
        // A task that isn't on this PC can't run, so it counts as off.
        Some(Extra::Tasks(list)) => (list.iter().filter(|x| task_enabled(x) != Some(true)).count(), list.len()),
        None => (t.changes.iter().filter(|c| is_set(c)).count(), t.changes.len()),
    };
    match set {
        0 => State::Off,
        n if n == all => State::On,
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
    /// The topmost key argus had to create along with this one (it or a parent), so Undo can remove the
    /// empty parents too and never a key that was there before. Older saved values don't have it.
    #[serde(default)]
    pub created_from: Option<String>,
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

fn dword(n: u32) -> SavedValue {
    SavedValue { kind: 4, bytes: n.to_le_bytes().to_vec() }
}

fn saved_dword(s: &Saved) -> Option<u32> {
    s.value.as_ref().filter(|v| v.bytes.len() >= 4).map(|v| u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]]))
}

/// An ASR rule's action or a task's on/off, kept in the same shape as registry values: the path names what it is.
fn extra_saved(e: &Extra, asr: impl Fn(&str) -> Option<u32>, task: impl Fn(&str) -> Option<bool>) -> Vec<Saved> {
    match e {
        Extra::Asr(id) => vec![Saved { path: format!("asr:{id}"), name: "attack surface reduction rule".into(), value: asr(id).map(dword), key_existed: true, created_from: None }],
        Extra::Tasks(list) => list
            .iter()
            .map(|x| Saved { path: format!("task:{x}"), name: x.rsplit('\\').next().unwrap_or(x).to_string(), value: task(x).map(|on| dword(on as u32)), key_existed: true, created_from: None })
            .collect(),
    }
}

pub fn snapshot(t: &Tweak) -> Vec<Saved> {
    if let Some(p) = &t.power {
        // Kept as a DWORD in the same shape as registry values; the path marks it as a powercfg setting.
        let value = power_dc(p).map(|v| SavedValue { kind: 4, bytes: v.to_le_bytes().to_vec() });
        return vec![Saved { path: format!("powercfg:{}:{}", p.subgroup, p.setting), name: t.name.to_string(), value, key_existed: true, created_from: None }];
    }
    if let Some(e) = &t.extra {
        return extra_saved(e, asr_action, task_enabled);
    }
    t.changes
        .iter()
        .map(|c| Saved {
            path: c.path.to_string(),
            name: c.name.to_string(),
            value: checks::open_key(c.path).and_then(|k| k.get_raw_value(c.name).ok()).map(|v| SavedValue { kind: v.vtype as u32, bytes: v.bytes.into_owned() }),
            key_existed: checks::open_key(c.path).is_some(),
            created_from: topmost_missing(c.path, |p| checks::open_key(p).is_some()),
        })
        .collect()
}

/// A value as a fresh Windows has it.
enum Fresh {
    Absent,
    Is(Val),
}

/// Windows' own default for each value a tweak sets, for Undo on a setting argus didn't change.
/// Values a fresh Windows doesn't have but treats as on get 1, what their Settings switch stores when turned on.
fn fresh(path: &str, name: &str) -> Option<Fresh> {
    use Fresh::*;
    const ON: Fresh = Is(Val::Dword(1));
    // A notification sender's switch is absent until it's turned off, unlike the advertising ID's value of the same name.
    if name == "Enabled" && path.contains(r"\Notifications\Settings\") {
        return Some(Absent);
    }
    // The accessibility keys' flags, each with its keyboard shortcut on.
    if name == "Flags" {
        return [("StickyKeys", "510"), ("Keyboard Response", "126"), ("ToggleKeys", "62")].into_iter().find(|(k, _)| path.ends_with(k)).map(|(_, v)| Is(Val::Text(v)));
    }
    Some(match name {
        "EnableTransparency" | "TaskbarAnimations" | "TailoredExperiencesWithDiagnosticDataEnabled" | "SilentInstalledAppsEnabled" | "RotatingLockScreenOverlayEnabled" => ON,
        // Advertising ID and Improve inking and typing: what Windows stores when their switches are on.
        "Enabled" => ON,
        // Sources disagree on Game Bar's defaults; 1 is what its own switches store when on, and doesn't start background recording.
        "GameDVR_Enabled" | "AppCaptureEnabled" => ON,
        "SubscribedContent-338393Enabled"
        | "SubscribedContent-353694Enabled"
        | "SubscribedContent-353696Enabled"
        | "SubscribedContent-338389Enabled"
        | "SubscribedContent-310093Enabled"
        | "SubscribedContent-338387Enabled" => ON,
        "Start_IrisRecommendations" | "Start_AccountNotifications" | "ShowSyncProviderNotifications" | "ScoobeSystemSettingEnabled" | "IsDynamicSearchBoxEnabled" | "OptedIn" => ON,
        "MinAnimate" | "MouseSpeed" => Is(Val::Text("1")),
        "MouseThreshold1" => Is(Val::Text("6")),
        "MouseThreshold2" => Is(Val::Text("10")),
        "TaskbarEndTask" | "GlobalUserDisabled" | "{2cc5ca98-6485-489a-920e-b3e88a6ccce3}" => Absent,
        "EnableAccountNotifications" | "EnablePromotionalAppsForShare" | "NumberOfSIUFInPeriod" | "PeriodInNanoSeconds" | "HasAccepted" => Absent,
        // Shell extensions are blocked by a value named after them; none is blocked on a fresh Windows.
        "{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}" => Absent,
        // The phone panel's key appears once Phone Link registers; 1 is what its Settings switch stores when on.
        "IsEnabled" => ON,
        "RestrictImplicitInkCollection" | "RestrictImplicitTextCollection" => Is(Val::Dword(0)),
        "HarvestContacts" => ON,
        // Connected User Experiences and Telemetry starts automatically.
        "Start" => Is(Val::Dword(2)),
        "HideFileExt" | "HiberbootEnabled" | "fAllowToGetHelp" | "Start_TrackProgs" => ON,
        "PreventDeviceMetadataFromNetwork" => Is(Val::Dword(0)),
        "StartupDelayInMSec" | "ExcludeWUDriversInQualityUpdate" | "StartupBoostEnabled" | "BackgroundModeEnabled" => Absent,
        "HistoricalCaptureEnabled" | "NoAutorun" | "EnableMulticast" | "EnablePeriodicBackup" | "DisableWpbtExecution" | "IsBatteryPercentageEnabled" | "RealTimeIsUniversal" => Absent,
        // Windows writes 2 (don't show) once the option has been used.
        "Hidden" => Is(Val::Dword(2)),
        "TaskbarAl" | "TaskbarGlomLevel" | "MMTaskbarGlomLevel" | "SearchboxTaskbarMode" | "ShowSecondsInSystemClock" | "UseCompactMode" | "LaunchTo" | "AutoCheckSelect" | "VerboseStatus" => Absent,
        "ShowTaskViewButton" => ON,
        "HttpAcceptLanguageOptOut" | "ShowRecent" | "ShowFrequent" | "ShowCloudFilesInQuickAccess" | "EnthusiastMode" | "AllowOnlineTips" => Absent,
        "LongPathsEnabled" => Is(Val::Dword(0)),
        // Restore Num Lock as it was last time, which a fresh Windows has for every account and the sign-in screen.
        "InitialKeyboardIndicators" => Is(Val::Text("2147483648")),
        // Policies: not set on a fresh Windows.
        "AllowNewsAndInterests" | "DisableSearchBoxSuggestions" | "DODownloadMode" | "AllowTelemetry" | "PublishUserActivities" | "UploadUserActivities" => Absent,
        "DisableAIDataAnalysis" | "GenAILocalFoundationalModelSettings" | "DisableAIFeatures" | "DisableCocreator" | "DisableImageCreator" | "DisableGenerativeFill" => Absent,
        // Holds other DirectX settings too; only the tweak's own pair is taken out, see `defaults`.
        "DirectXUserGlobalSettings" => Absent,
        _ => return None,
    })
}

fn saved_value_text(t: &str) -> SavedValue {
    SavedValue { kind: 1, bytes: t.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect() }
}

/// Whether a Watch check can follow the tweak: one that clears bits in a value shared with other settings can't
/// be compared against a single expected value, so a check would report it changed, and its Fix would clear the rest.
pub fn watchable(t: &Tweak) -> bool {
    t.extra.is_none() && !t.changes.iter().any(|c| matches!(c.value, Val::Pair { .. }))
}

fn saved_value(v: Val) -> SavedValue {
    let text = |t: &str| SavedValue { kind: 1, bytes: t.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect() };
    match v {
        Val::Dword(n) => SavedValue { kind: 4, bytes: n.to_le_bytes().to_vec() },
        Val::Text(t) => text(t),
        Val::BitsOff { default, .. } => text(&default.to_string()),
        Val::Pair { key, value } => text(&format!("{key}={value};")),
    }
}

/// Windows' defaults in the shape Undo takes, for a tweak argus has no earlier values for.
pub fn defaults(t: &Tweak) -> Vec<Saved> {
    if let Some(p) = &t.power {
        return power_default(p)
            .map(|v| Saved { path: format!("powercfg:{}:{}", p.subgroup, p.setting), name: t.name.to_string(), value: Some(saved_value(Val::Dword(v))), key_existed: true, created_from: None })
            .into_iter()
            .collect();
    }
    // Windows has no ASR rule configured and its tasks on.
    if let Some(e) = &t.extra {
        return extra_saved(e, |_| None, |_| Some(true));
    }
    t.changes
        .iter()
        .filter_map(|c| {
            // Only the tweak's own pair comes out, so the other settings kept in the same value stay.
            if let Val::Pair { key, .. } = c.value {
                let rest = match checks::reg_read(c.path, c.name) {
                    Some(checks::RegVal::Text(t)) => without_pair(&t, key),
                    _ => String::new(),
                };
                let value = (!rest.is_empty()).then(|| saved_value_text(&rest));
                return Some(Saved { path: c.path.to_string(), name: c.name.to_string(), value, key_existed: true, created_from: None });
            }
            // Only the tweak's own bits go back on, so the rest of the setting, say Sticky Keys itself, stays as it is.
            if let Val::BitsOff { mask, default } = c.value {
                let now = match checks::reg_read(c.path, c.name) {
                    Some(checks::RegVal::Text(t)) => t.trim().parse::<u32>().unwrap_or(default),
                    _ => default,
                };
                return Some(Saved { path: c.path.to_string(), name: c.name.to_string(), value: Some(saved_value_text(&(now | mask).to_string())), key_existed: true, created_from: None });
            }
            let value = match fresh(c.path, c.name)? {
                Fresh::Absent => None,
                Fresh::Is(v) => Some(saved_value(v)),
            };
            Some(Saved { path: c.path.to_string(), name: c.name.to_string(), value, key_existed: true, created_from: None })
        })
        .collect()
}

/// The highest key on `path` that doesn't exist yet, which creating `path` would create; None if it exists.
fn topmost_missing(path: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    if exists(path) {
        return None;
    }
    let mut top = path.to_string();
    let mut cur = path;
    // Stop at the hive itself, which always exists.
    while let Some((parent, _)) = cur.rsplit_once('\\') {
        if !parent.contains('\\') || exists(parent) {
            break;
        }
        top = parent.to_string();
        cur = parent;
    }
    Some(top)
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn ps_path(reg: &str) -> String {
    let (hive, rest) = reg.split_once('\\').unwrap_or((reg, ""));
    // PowerShell has no HKU: drive unless one is made, but always reads the provider path.
    if hive.eq_ignore_ascii_case("HKU") {
        return format!("Registry::HKEY_USERS\\{rest}");
    }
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
    match &t.extra {
        Some(Extra::Asr(id)) => return asr_script(id, Some(1)),
        Some(Extra::Tasks(list)) => return list.iter().map(|x| task_script(x, false)).collect::<Vec<_>>().join("\n"),
        None => {}
    }
    let mut lines = vec![];
    for c in t.changes {
        if let Val::BitsOff { mask, default } = c.value {
            lines.push(ensure_key(c.path));
            lines.push(format!(
                "$k = Get-Item -LiteralPath {p}\n$v = $k.GetValue({n})\nif ($null -eq $v) {{ $v = {default} }}\n$v = [string](([int64]$v) -band (-bnot [int64]{mask}))\nNew-ItemProperty -LiteralPath {p} -Name {n} -Value $v -PropertyType String -Force | Out-Null\nWrite-Output ({shown} + $v)",
                p = q(&ps_path(c.path)),
                n = q(c.name),
                shown = q(&format!("{} = ", c.name))
            ));
            continue;
        }
        if let Val::Pair { key, value } = c.value {
            lines.push(ensure_key(c.path));
            lines.push(format!(
                "$k = Get-Item -LiteralPath {p}\n$v = [string]$k.GetValue({n})\n$kept = @($v -split ';' | Where-Object {{ $_.Trim() -and ($_ -split '=', 2)[0].Trim() -ne {k} }})\n$v = (@($kept) + {pair} | ForEach-Object {{ \"$_;\" }}) -join ''\nNew-ItemProperty -LiteralPath {p} -Name {n} -Value $v -PropertyType String -Force | Out-Null\nWrite-Output ({shown} + $v)",
                p = q(&ps_path(c.path)),
                n = q(c.name),
                k = q(key),
                pair = q(&format!("{key}={value}")),
                shown = q(&format!("{} = ", c.name))
            ));
            continue;
        }
        let (value, kind, shown) = match c.value {
            Val::Dword(n) => (n.to_string(), "DWord", n.to_string()),
            Val::Text(s) => (q(s), "String", format!("\"{s}\"")),
            Val::BitsOff { .. } | Val::Pair { .. } => unreachable!(),
        };
        // Named in the error, so a refusal says which value Windows wouldn't let it set.
        lines.push(format!(
            "try {{\n{}\nNew-ItemProperty -LiteralPath {} -Name {n} -Value {value} -PropertyType {kind} -Force | Out-Null\n}} catch {{ throw ({n} + ': ' + $_.Exception.Message) }}",
            ensure_key(c.path),
            q(&ps_path(c.path)),
            n = q(c.name)
        ));
        lines.push(format!("Write-Output {}", q(&format!("{} = {shown}", c.name))));
    }
    lines.join("\n")
}

const ASR_NAMES: [(u32, &str); 4] = [(0, "off"), (1, "block"), (2, "audit"), (6, "warn")];

/// Sets an ASR rule to `action`, or removes it when None, then reads it back: Defender can refuse without an error.
fn asr_script(id: &str, action: Option<u32>) -> String {
    let id = q(&id.to_ascii_lowercase());
    let shown = |a: u32| ASR_NAMES.iter().find(|(n, _)| *n == a).map(|(_, s)| s.to_string()).unwrap_or_else(|| a.to_string());
    let (set, want, done) = match action {
        Some(a) => (
            format!("Add-MpPreference -AttackSurfaceReductionRules_Ids {id} -AttackSurfaceReductionRules_Actions {a}"),
            format!("$i -ge 0 -and $acts[$i] -eq {a}"),
            format!("Rule set to {}", shown(a)),
        ),
        None => (format!("Remove-MpPreference -AttackSurfaceReductionRules_Ids {id}"), "$i -lt 0".to_string(), "Rule back to not configured".to_string()),
    };
    format!(
        "{set}\n$p = Get-MpPreference\n$ids = @($p.AttackSurfaceReductionRules_Ids | ForEach-Object {{ \"$_\".ToLower() }})\n$acts = @($p.AttackSurfaceReductionRules_Actions)\n$i = [array]::IndexOf($ids, {id})\nif (-not ({want})) {{ throw 'Microsoft Defender did not keep the change. It needs to be the active antivirus with real-time protection on.' }}\nWrite-Output {}",
        q(&done)
    )
}

/// Turns a scheduled task on or off by its folder and name; one that isn't on this PC is skipped.
fn task_script(task: &str, on: bool) -> String {
    let (folder, name) = task.rsplit_once('\\').map(|(f, n)| (format!("{f}\\"), n)).unwrap_or(("\\".into(), task));
    let (verb, word) = if on { ("Enable", "on") } else { ("Disable", "off") };
    format!(
        "if (Get-ScheduledTask -TaskPath {f} -TaskName {n} -ErrorAction SilentlyContinue) {{\n{verb}-ScheduledTask -TaskPath {f} -TaskName {n} | Out-Null\nWrite-Output {done}\n}} else {{ Write-Output {missing} }}",
        f = q(&folder),
        n = q(name),
        done = q(&format!("{name}: {word}")),
        missing = q(&format!("{name}: not on this PC"))
    )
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
                lines.push(format!("powercfg /setdcvalueindex SCHEME_CURRENT {subgroup} {setting} {v}\n{CHECK}\npowercfg /setactive SCHEME_CURRENT\n{CHECK}"));
                let shown = TWEAKS.iter().filter_map(|t| t.power.as_ref()).find(|p| p.setting == setting).and_then(|p| p.names.get(v as usize)).map(|n| n.to_string()).unwrap_or_else(|| v.to_string());
                lines.push(format!("Write-Output {}", q(&format!("{}: back to {shown} on battery, as it was", s.name))));
            }
            continue;
        }
        if let Some(id) = s.path.strip_prefix("asr:") {
            lines.push(asr_script(id, saved_dword(s)));
            continue;
        }
        if let Some(task) = s.path.strip_prefix("task:") {
            if let Some(on) = saved_dword(s) {
                lines.push(task_script(task, on != 0));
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
    let mut created: Vec<String> = vec![];
    for s in saved.iter().filter(|s| !s.key_existed) {
        // From the key up to the topmost one argus created, innermost first, so each is empty when its turn comes.
        let mut path = s.path.clone();
        loop {
            if !created.contains(&path) {
                created.push(path.clone());
            }
            if s.created_from.as_deref().is_none_or(|top| top.eq_ignore_ascii_case(&path)) {
                break;
            }
            match path.rsplit_once('\\') {
                Some((parent, _)) if parent.contains('\\') => path = parent.to_string(),
                _ => break,
            }
        }
    }
    created.sort_by_key(|p| std::cmp::Reverse(p.matches('\\').count()));
    for path in created {
        let p = q(&ps_path(&path));
        lines.push(format!(
            "$k = Get-Item -LiteralPath {p} -ErrorAction SilentlyContinue\nif ($k -and $k.ValueCount -eq 0 -and $k.SubKeyCount -eq 0) {{ Remove-Item -LiteralPath {p}; Write-Output {} }}",
            q(&format!("Removed the empty key argus had created: {path}"))
        ));
    }
    lines.join("\n")
}

/// A saved value as a person reads it.
pub fn shown(s: &Saved) -> String {
    match &s.value {
        None => "not set".into(),
        Some(v) => match v.kind {
            1 | 2 => format!("\"{}\"", utf16(&v.bytes)),
            4 if v.bytes.len() >= 4 => u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]]).to_string(),
            7 => utf16(&v.bytes).split('\0').filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "),
            11 if v.bytes.len() >= 8 => u64::from_le_bytes(v.bytes[..8].try_into().unwrap()).to_string(),
            _ => format!("{} bytes", v.bytes.len()),
        },
    }
}

/// Whether a value is back the way it was saved, so a tweak's saved values can be let go.
pub fn is_back(s: &Saved) -> bool {
    if let Some(rest) = s.path.strip_prefix("powercfg:") {
        let (subgroup, setting) = rest.split_once(':').unwrap_or((rest, ""));
        let Some(p) = TWEAKS.iter().filter_map(|t| t.power.as_ref()).find(|p| p.subgroup == subgroup && p.setting == setting) else { return false };
        let want = s.value.as_ref().filter(|v| v.bytes.len() >= 4).map(|v| u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]]));
        return want.is_none() || power_dc(p) == want;
    }
    if let Some(id) = s.path.strip_prefix("asr:") {
        return asr_action(id) == saved_dword(s);
    }
    if let Some(task) = s.path.strip_prefix("task:") {
        return saved_dword(s).is_none_or(|on| task_enabled(task) == Some(on != 0));
    }
    let now = checks::open_key(&s.path).and_then(|k| k.get_raw_value(&s.name).ok());
    match (&s.value, now) {
        (None, None) => true,
        (Some(v), Some(n)) => v.kind == n.vtype as u32 && v.bytes == n.bytes.as_ref(),
        _ => false,
    }
}

/// Puts back every tweak's saved values, each on its own so one that fails doesn't stop the rest; fails at the end
/// naming the ones that didn't come back.
pub fn restore_all_script(tweaks: &[(String, Vec<Saved>)]) -> String {
    let mut out = vec!["$failed = New-Object System.Collections.Generic.List[string]".to_string()];
    for (name, saved) in tweaks {
        let body = undo_script(saved);
        if body.is_empty() {
            continue;
        }
        out.push(format!("try {{\n{body}\n}} catch {{\n    $failed.Add({n} + ': ' + $_.Exception.Message)\n}}\n$global:LASTEXITCODE = 0", n = q(name)));
    }
    out.push("if ($failed.Count) { throw ('not put back: ' + ($failed -join '; ')) }".into());
    out.join("\n")
}

/// Whether a saved value is a registry value, not a power plan setting, ASR rule or task, which a .reg file can't hold.
fn is_registry(s: &Saved) -> bool {
    !["powercfg:", "asr:", "task:"].iter().any(|p| s.path.starts_with(p))
}

/// The saved registry values as a .reg file, for putting them back by hand. Power plan settings can't be in one.
pub fn reg_file(tweaks: &[(String, Vec<Saved>)]) -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(",");
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n");
    for (name, saved) in tweaks {
        let regs: Vec<&Saved> = saved.iter().filter(|s| is_registry(s)).collect();
        if regs.is_empty() {
            continue;
        }
        out.push_str(&format!("\r\n; {name}\r\n"));
        let mut key = "";
        for s in regs {
            if s.path != key {
                key = &s.path;
                let (hive, rest) = key.split_once('\\').unwrap_or((key, ""));
                let hive = match hive.to_ascii_uppercase().as_str() {
                    "HKCU" => "HKEY_CURRENT_USER".to_string(),
                    "HKLM" => "HKEY_LOCAL_MACHINE".to_string(),
                    "HKU" => "HKEY_USERS".to_string(),
                    _ => hive.to_string(),
                };
                out.push_str(&format!("[{hive}\\{rest}]\r\n"));
            }
            let name = format!("\"{}\"", s.name.replace('\\', "\\\\").replace('"', "\\\""));
            let data = match &s.value {
                None => "-".to_string(),
                Some(v) => match v.kind {
                    1 => format!("\"{}\"", utf16(&v.bytes).replace('\\', "\\\\").replace('"', "\\\"")),
                    4 if v.bytes.len() >= 4 => format!("dword:{:08x}", u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]])),
                    3 => format!("hex:{}", hex(&v.bytes)),
                    k => format!("hex({k:x}):{}", hex(&v.bytes)),
                },
            };
            out.push_str(&format!("{name}={data}\r\n"));
        }
    }
    out
}

/// Writes restore.ps1 and values.reg to `dir`, so the saved values can be put back without argus.
pub fn export(tweaks: &[(String, Vec<Saved>)], dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let admin = tweaks.iter().flat_map(|(_, s)| s).any(|s| s.path.starts_with("asr:") || s.path.starts_with("task:") || crate::fix::reg_needs_admin(&s.path));
    let check = if admin {
        "if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Some of these values need admin: run this from PowerShell opened as administrator.' }\n"
    } else {
        ""
    };
    let script = format!("# Puts back the values you had before argus changed these tweaks.\n$ErrorActionPreference = 'Stop'\n{check}{}\n'Done.'\n", restore_all_script(tweaks));
    // PowerShell 5.1 reads a script without a BOM as ANSI; .reg files are UTF-16 like regedit writes them.
    let mut ps = vec![0xEF, 0xBB, 0xBF];
    ps.extend_from_slice(script.as_bytes());
    std::fs::write(dir.join("restore.ps1"), ps).map_err(|e| e.to_string())?;
    let reg: Vec<u8> = [0xFEFFu16].into_iter().chain(reg_file(tweaks).encode_utf16()).flat_map(|u| u.to_le_bytes()).collect();
    std::fs::write(dir.join("values.reg"), reg).map_err(|e| e.to_string())
}

/// Checked first in an admin script; Windows makes at most one restore point a day and says so as a warning.
pub fn restore_point_script(label: &str) -> String {
    format!(
        "$w = $null\nCheckpoint-Computer -Description {} -RestorePointType MODIFY_SETTINGS -WarningVariable w -WarningAction SilentlyContinue\nif ($w) {{ Write-Output \"No new restore point: $w\" }} else {{ Write-Output 'Restore point created.' }}",
        q(label)
    )
}

/// When a tweak takes effect, if not at once: the caution's "Takes effect ..." sentence, repeated for Undo and the result.
pub fn timing(t: &Tweak) -> Option<&'static str> {
    let c = t.caution;
    let start = c.find("Takes effect").or_else(|| c.find("Takes full effect"))?;
    let end = c[start..].find('.').map(|e| start + e + 1).unwrap_or(c.len());
    Some(&c[start..end])
}

/// A restore point before a change: if Windows can't make one, the change still goes ahead, and the output says so.
pub fn restore_point_before(label: &str) -> String {
    not_fatal(&restore_point_script(label))
}

fn not_fatal(restore_point: &str) -> String {
    format!("try {{\n{restore_point}\n}} catch {{\n    Write-Output (\"{NO_RESTORE_POINT}: \" + $_.Exception.Message)\n}}")
}

/// How the output of a change starts a line when its restore point couldn't be made.
pub const NO_RESTORE_POINT: &str = "No restore point was made";

/// A check so argus notices if Windows turns the tweak back, built from the tweak's first value.
pub fn check_toml(t: &Tweak) -> String {
    if let Some(p) = &t.power {
        let path = power_path(p).unwrap_or_default();
        return format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = '{path}'\nvalue = \"DCSettingIndex\"\nexpected = {}\n", t.id, t.name, p.dc);
    }
    // Not offered for Watch (see `watchable`), but a check is still a valid one.
    match &t.extra {
        Some(Extra::Asr(id)) => {
            return format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = '{}'\nvalue = \"{id}\"\nexpected = 1\n", t.id, t.name, ASR_KEYS[1])
        }
        Some(Extra::Tasks(list)) => {
            let name = list.first().and_then(|x| x.rsplit('\\').next()).unwrap_or_default();
            return format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"task_disabled\"\ntask = '{name}'\n", t.id, t.name);
        }
        None => {}
    }
    let c = &t.changes[0];
    if let Val::BitsOff { mask, .. } = c.value {
        return format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry_bits_off\"\npath = '{}'\nvalue = \"{}\"\nmask = {mask}\n", t.id, t.name, c.path, c.name);
    }
    let expected = match c.value {
        Val::Dword(n) => n.to_string(),
        Val::Text(s) => format!("'{s}'"),
        Val::BitsOff { mask, default } => format!("'{}'", default & !mask),
        Val::Pair { key, value } => format!("'{key}={value};'"),
    };
    format!("[[check]]\nid = \"tweak-{}\"\nname = \"{}\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = '{}'\nvalue = \"{}\"\nexpected = {expected}\n", t.id, t.name, c.path, c.name)
}

/// A preset's check for a tweak: its Watch check, with the tweak's own script as Fix so every value is set.
pub fn preset_check(t: &Tweak) -> String {
    format!("{}note = \"{}\"\nfix_admin = {}\nfix = '''\n{}\n'''\n", check_toml(t), t.detail.replace('\\', "\\\\").replace('"', "\\\""), t.admin(), apply_script(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::{RegType, HKEY_CURRENT_USER};
    use winreg::{RegKey, RegValue};

    /// A throwaway HKCU key, deleted when dropped.
    struct TestKey(String, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl TestKey {
        fn new(tag: &str) -> (TestKey, RegKey) {
            let lock = crate::fix::registry_test_lock();
            let sub = format!(r"Software\argus-test-{}-{tag}", std::process::id());
            let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&sub).unwrap();
            (TestKey(sub, lock), key)
        }

        fn path(&self, below: &str) -> &'static str {
            Box::leak(format!(r"HKCU\{}{below}", self.0).into_boxed_str())
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
        }
    }

    fn tweak(changes: Vec<Change>) -> &'static Tweak {
        Box::leak(Box::new(Tweak { power: None, extra: None, id: "t", category: Category::Privacy, name: "t", detail: "", caution: "", changes: changes.leak() }))
    }

    fn ok(script: &str) {
        let text = crate::fix::run_wrapped(script);
        assert!(text.starts_with("OK"), "{text}\n{script}");
    }

    fn utf16z(parts: &[&str]) -> Vec<u8> {
        parts.iter().flat_map(|p| p.encode_utf16().chain([0])).flat_map(|u| u.to_le_bytes()).collect()
    }

    #[test]
    fn tweak_ids_are_unique_and_checks_watch_the_first_value() {
        let mut seen = std::collections::HashSet::new();
        for t in TWEAKS {
            assert!(seen.insert(t.id), "duplicate {}", t.id);
            assert!(!t.changes.is_empty() || t.power.is_some() || t.extra.is_some());
            let cfg: crate::config::Config = toml::from_str(&check_toml(t)).unwrap_or_else(|e| panic!("{}: {e}", t.id));
            assert_eq!(cfg.checks[0].id, format!("tweak-{}", t.id));
            if t.extra.is_some() {
                continue;
            }
            let Some(c) = t.changes.first() else { continue };
            if let Val::BitsOff { mask, .. } = c.value {
                assert!(matches!(&cfg.checks[0].kind, crate::config::Kind::RegistryBitsOff { path, value, mask: m } if path == c.path && value == c.name && *m == mask), "{}", t.id);
                continue;
            }
            let crate::config::Kind::Registry { path, value, expected } = &cfg.checks[0].kind else { panic!("{}: not a registry check", t.id) };
            assert_eq!((path.as_str(), value.as_str()), (c.path, c.name), "{}", t.id);
            let want = match c.value {
                Val::Dword(n) => crate::config::Expected::Int(n as i64),
                Val::Text(s) => crate::config::Expected::Text(s.into()),
                Val::BitsOff { mask, default } => crate::config::Expected::Text((default & !mask).to_string()),
                Val::Pair { key, value } => crate::config::Expected::Text(format!("{key}={value};")),
            };
            assert_eq!(*expected, want, "{}", t.id);
        }
    }

    #[test]
    fn admin_is_asked_for_policy_and_machine_tweaks_only() {
        for (id, admin) in [
            ("widgets", true),
            ("start-web", true),
            ("notepad-ai", true),
            ("paint-ai", true),
            ("windows-tips", false),
            ("spotlight-icon", false),
            ("telemetry-service", true),
            ("wpbt", true),
            ("utc-clock", true),
            ("registry-backup", true),
            ("num-lock", true),
            ("file-extensions", false),
            ("hidden-files", false),
            ("battery-percentage", false),
            ("driver-updates", true),
            ("edge-background", true),
            ("fast-startup", true),
            ("startup-delay", false),
            ("keyboard-shortcuts", false),
            ("ask-copilot", false),
            ("typing-dictionary", false),
            ("telemetry", true),
            ("transparency", false),
            ("animations", false),
            ("battery-turbo", false),
        ] {
            assert_eq!(find(id).unwrap().admin(), admin, "{id}");
        }
    }

    #[test]
    fn every_category_shows_in_exactly_one_place() {
        for t in TWEAKS {
            let places = [Category::ALL.contains(&t.category), Category::BLOAT.contains(&t.category)];
            assert_eq!(places.iter().filter(|p| **p).count(), 1, "{}", t.id);
        }
        assert!(TWEAKS.iter().filter(|t| Category::BLOAT.contains(&t.category)).count() >= 10);
    }

    #[test]
    fn every_value_has_a_windows_default_and_undoing_to_it_turns_the_tweak_off() {
        for t in TWEAKS {
            for c in t.changes {
                assert!(fresh(c.path, c.name).is_some(), "{}: no default for {}", t.id, c.name);
                if let Some(Fresh::Is(v)) = fresh(c.path, c.name) {
                    let same = match (v, c.value) {
                        (Val::Dword(a), Val::Dword(b)) => a == b,
                        (Val::Text(a), Val::Text(b)) => a == b,
                        (Val::Text(a), Val::BitsOff { mask, .. }) => a.parse::<u32>().is_ok_and(|n| n & mask == 0),
                        _ => false,
                    };
                    assert!(!same, "{}: the default of {} is what the tweak sets", t.id, c.name);
                }
            }
            let extra = match &t.extra {
                Some(Extra::Asr(_)) => 1,
                Some(Extra::Tasks(list)) => list.len(),
                None => 0,
            };
            assert_eq!(defaults(t).len(), t.changes.len().max(t.power.is_some() as usize).max(extra), "{}", t.id);
        }
    }

    #[test]
    fn a_pair_changes_only_its_own_setting() {
        let (t, key) = TestKey::new("optpair");
        let path = t.path("");
        let tw = tweak(vec![Change { path, name: "Settings", value: Val::Pair { key: "SwapEffectUpgradeEnable", value: "1" } }]);
        ok(&apply_script(tw));
        assert_eq!(key.get_value::<String, _>("Settings").unwrap(), "SwapEffectUpgradeEnable=1;");
        assert_eq!(state(tw), State::On);
        ok(&undo_script(&defaults(tw)));
        assert!(key.get_value::<String, _>("Settings").is_err(), "nothing else was there, so the value goes");

        key.set_value("Settings", &"VRROptimizeEnable=0;swapeffectupgradeenable=0;AutoHDREnable=1;").unwrap();
        assert_eq!(state(tw), State::Off);
        ok(&apply_script(tw));
        assert_eq!(key.get_value::<String, _>("Settings").unwrap(), "VRROptimizeEnable=0;AutoHDREnable=1;SwapEffectUpgradeEnable=1;");
        assert_eq!(state(tw), State::On);
        ok(&undo_script(&defaults(tw)));
        assert_eq!(key.get_value::<String, _>("Settings").unwrap(), "VRROptimizeEnable=0;AutoHDREnable=1;");
        assert_eq!(state(tw), State::Off);
        assert!(!watchable(tw));
    }

    #[test]
    fn a_task_is_off_only_by_its_own_setting() {
        let xml = |trigger: &str, own: &str| format!("<Task><Triggers><LogonTrigger><Enabled>{trigger}</Enabled></LogonTrigger></Triggers><Settings><Priority>7</Priority>{own}</Settings></Task>");
        let utf16le = |s: &str| [0xFF, 0xFE].into_iter().chain(s.encode_utf16().flat_map(|u| u.to_le_bytes())).collect::<Vec<u8>>();
        assert!(task_xml_enabled(&utf16le(&xml("false", ""))), "a trigger turned off isn't the task turned off");
        assert!(task_xml_enabled(&utf16le(&xml("true", "<Enabled>true</Enabled>"))));
        assert!(!task_xml_enabled(&utf16le(&xml("true", "<Enabled>false</Enabled>"))));
        assert!(!task_xml_enabled(xml("true", "<Enabled>\r\n false </Enabled>").replace(' ', "").as_bytes()));
        // Tasks signed-in users can read, as Windows ships them.
        let root = std::env::var("SystemRoot").unwrap();
        if std::path::Path::new(&format!(r"{root}\System32\Tasks\Microsoft\Windows\Defrag\ScheduledDefrag")).exists() {
            assert!(task_enabled(r"\Microsoft\Windows\Defrag\ScheduledDefrag").is_some());
        }
        assert_eq!(task_enabled(r"\Microsoft\Windows\argus-no-such-task"), None);
    }

    #[test]
    fn rules_and_tasks_undo_to_what_they_were() {
        let asr = extra_saved(&Extra::Asr("56A863A9-875E-4185-98A7-B882C64B5CE5"), |_| None, |_| None);
        let s = undo_script(&asr);
        assert!(s.contains("Remove-MpPreference -AttackSurfaceReductionRules_Ids '56a863a9-875e-4185-98a7-b882c64b5ce5'"), "{s}");
        let audit = extra_saved(&Extra::Asr("x"), |_| Some(2), |_| None);
        assert!(undo_script(&audit).contains("-AttackSurfaceReductionRules_Actions 2"));
        assert!(asr_script("x", Some(1)).contains("-AttackSurfaceReductionRules_Actions 1"));
        let tasks = extra_saved(
            &Extra::Tasks(&[r"\A\On", r"\A\Off", r"\A\Gone"]),
            |_| None,
            |t| match t {
                r"\A\On" => Some(true),
                r"\A\Off" => Some(false),
                _ => None,
            },
        );
        let s = undo_script(&tasks);
        assert!(s.contains("Enable-ScheduledTask -TaskPath '\\A\\' -TaskName 'On'"), "{s}");
        assert!(s.contains("Disable-ScheduledTask -TaskPath '\\A\\' -TaskName 'Off'"), "{s}");
        assert!(!s.contains("'Gone'"), "a task that wasn't there is left alone");
        assert!(reg_file(&[("t".into(), [asr, tasks].concat())]).lines().count() == 1, "neither goes in a .reg file");
        // A task missing from this PC is skipped rather than failing the rest.
        ok(&task_script(r"\Microsoft\Windows\argus-no-such-task", false));
    }

    #[test]
    fn undo_to_defaults_sets_or_removes_each_value() {
        let (t, key) = TestKey::new("optdefaults");
        let path = t.path("");
        let tw = tweak(vec![Change { path, name: "MouseThreshold1", value: Val::Text("0") }, Change { path, name: "DisableAIFeatures", value: Val::Dword(1) }]);
        ok(&apply_script(tw));
        assert_eq!(state(tw), State::On);
        ok(&undo_script(&defaults(tw)));
        assert_eq!(key.get_value::<String, _>("MouseThreshold1").unwrap(), "6");
        assert!(key.get_value::<u32, _>("DisableAIFeatures").is_err());
        assert!(key.open_subkey("").is_ok(), "the key stays");
        assert_eq!(state(tw), State::Off);
    }

    #[test]
    fn paths_are_well_formed() {
        for t in TWEAKS {
            for c in t.changes {
                assert!(!c.path.contains(r"\\") && (c.path.starts_with(r"HKCU\") || c.path.starts_with(r"HKLM\") || c.path.starts_with(r"HKU\.DEFAULT\")), "{}: {}", t.id, c.path);
            }
        }
    }

    #[test]
    fn scripts_never_replace_whole_keys() {
        for t in TWEAKS {
            let s = apply_script(t);
            assert!(!s.lines().any(|l| l.starts_with("New-Item ")), "{}: {s}", t.id);
        }
    }

    #[test]
    fn apply_is_idempotent_and_undo_round_trips() {
        let (t, key) = TestKey::new("opt");
        key.set_value("Keep", &"other value").unwrap();
        key.set_value("Num", &7u32).unwrap();
        let path = t.path("");
        let tw = tweak(vec![Change { path, name: "Num", value: Val::Dword(0) }, Change { path, name: "New it's [1]*", value: Val::Text("0") }]);
        let saved = snapshot(tw);
        assert_eq!(state(tw), State::Off);
        ok(&apply_script(tw));
        key.set_value("Num", &7u32).unwrap();
        assert_eq!(state(tw), State::Partly);
        ok(&apply_script(tw));
        ok(&apply_script(tw));
        assert_eq!(state(tw), State::On);
        assert_eq!(key.get_value::<String, _>("New it's [1]*").unwrap(), "0");
        assert_eq!(key.get_value::<String, _>("Keep").unwrap(), "other value", "other values in the key survive");
        ok(&undo_script(&saved));
        assert_eq!(key.get_value::<u32, _>("Num").unwrap(), 7);
        assert!(key.get_value::<String, _>("New it's [1]*").is_err(), "a value that didn't exist is removed again");
        assert_eq!(key.get_value::<String, _>("Keep").unwrap(), "other value");
        assert_eq!(state(tw), State::Off);
    }

    #[test]
    fn undo_removes_only_keys_argus_created_and_left_empty() {
        let (t, key) = TestKey::new("optkeys");
        key.create_subkey("Existing").unwrap();
        let fresh = tweak(vec![Change { path: t.path(r"\Fresh"), name: "A", value: Val::Dword(1) }, Change { path: t.path(r"\Fresh"), name: "B", value: Val::Dword(1) }]);
        let existing = tweak(vec![Change { path: t.path(r"\Existing"), name: "V", value: Val::Dword(1) }]);
        let used = tweak(vec![Change { path: t.path(r"\Used"), name: "V", value: Val::Dword(1) }]);
        let (s1, s2, s3) = (snapshot(fresh), snapshot(existing), snapshot(used));
        assert!(!s1[0].key_existed && s2[0].key_existed);
        for tw in [fresh, existing, used] {
            ok(&apply_script(tw));
        }
        // Something else writes to the key argus created, so it isn't argus's to delete any more.
        key.open_subkey_with_flags("Used", winreg::enums::KEY_WRITE).unwrap().set_value("Theirs", &1u32).unwrap();
        for s in [&s1, &s2, &s3] {
            ok(&undo_script(s));
        }
        assert!(key.open_subkey("Fresh").is_err(), "a key argus created is removed again");
        assert!(key.open_subkey("Existing").is_ok(), "a key that was there stays, even empty");
        assert_eq!(key.open_subkey("Used").unwrap().get_value::<u32, _>("Theirs").unwrap(), 1);
        assert!(undo_script(&s1).matches("Remove-Item -LiteralPath").count() == 1, "one removal for a key with two values");
    }

    #[test]
    fn undo_also_removes_empty_parents_argus_created() {
        let (t, key) = TestKey::new("optparents");
        let deep = tweak(vec![Change { path: t.path(r"\Outer\Inner"), name: "V", value: Val::Dword(1) }]);
        let saved = snapshot(deep);
        assert_eq!(saved[0].created_from.as_deref(), Some(t.path(r"\Outer")));
        ok(&apply_script(deep));
        ok(&undo_script(&saved));
        assert!(key.open_subkey("Outer").is_err(), "both levels argus created are gone");
        assert!(key.open_subkey("").is_ok(), "the key that was there before stays");
    }

    #[test]
    fn topmost_missing_stops_at_the_first_existing_key() {
        let exists = |p: &str| [r"HKCU\Software", r"HKCU\Software\A"].contains(&p);
        assert_eq!(topmost_missing(r"HKCU\Software\A\B\C", exists).as_deref(), Some(r"HKCU\Software\A\B"));
        assert_eq!(topmost_missing(r"HKCU\Software\A", exists), None);
        assert_eq!(topmost_missing(r"HKCU\Software\X", exists).as_deref(), Some(r"HKCU\Software\X"));
        assert_eq!(topmost_missing(r"HKCU\Nope\Y", |_| false).as_deref(), Some(r"HKCU\Nope"), "the hive itself is never counted");
    }

    #[test]
    fn undo_restores_each_value_type_exactly() {
        let (t, key) = TestKey::new("opttypes");
        let originals = [
            ("Str it's [1] ü", RegType::REG_SZ, utf16z(&["it's ü 日本 $x `n"])),
            ("Empty", RegType::REG_SZ, utf16z(&[""])),
            ("Exp", RegType::REG_EXPAND_SZ, utf16z(&[r"%TEMP%\x"])),
            ("Multi", RegType::REG_MULTI_SZ, utf16z(&["a'b", "c ü", ""])),
            ("Q", RegType::REG_QWORD, 0x1_0000_0002u64.to_le_bytes().to_vec()),
            ("Bin", RegType::REG_BINARY, vec![0, 1, 255]),
            ("Dw", RegType::REG_DWORD, 7u32.to_le_bytes().to_vec()),
        ];
        for (name, vtype, bytes) in &originals {
            key.set_raw_value(name, &RegValue { bytes: bytes.clone().into(), vtype: vtype.clone() }).unwrap();
        }
        let path = t.path("");
        let mut changes: Vec<Change> = originals.iter().map(|(name, ..)| Change { path, name, value: Val::Dword(1) }).collect();
        changes.push(Change { path, name: "Gone [x]*", value: Val::Dword(1) });
        let tw = tweak(changes);
        let saved = snapshot(tw);
        ok(&apply_script(tw));
        assert_eq!(state(tw), State::On);
        ok(&undo_script(&saved));
        for (name, vtype, bytes) in &originals {
            let v = key.get_raw_value(name).unwrap();
            assert_eq!((&v.vtype, v.bytes.as_ref()), (vtype, bytes.as_slice()), "{name}");
        }
        assert!(key.get_raw_value("Gone [x]*").is_err());
    }

    #[test]
    fn bits_off_clears_only_its_bit_and_undo_puts_the_value_back() {
        let (t, key) = TestKey::new("optbits");
        key.set_value("On", &"511").unwrap();
        let path = t.path("");
        let tw = tweak(vec![Change { path, name: "On", value: Val::BitsOff { mask: 4, default: 510 } }, Change { path, name: "Missing", value: Val::BitsOff { mask: 4, default: 126 } }]);
        let saved = snapshot(tw);
        assert_eq!(state(tw), State::Off);
        ok(&apply_script(tw));
        assert_eq!(key.get_value::<String, _>("On").unwrap(), "507", "the feature's own on bit stays");
        assert_eq!(key.get_value::<String, _>("Missing").unwrap(), "122", "a missing value starts from Windows' default");
        assert_eq!(state(tw), State::On);
        ok(&apply_script(tw));
        assert_eq!(key.get_value::<String, _>("On").unwrap(), "507", "applying again changes nothing");
        ok(&undo_script(&saved));
        assert_eq!(key.get_value::<String, _>("On").unwrap(), "511");
        assert!(key.get_value::<String, _>("Missing").is_err());
        assert_eq!(state(tw), State::Off);
    }

    #[test]
    fn undo_to_defaults_only_sets_the_bits_back() {
        let (t, key) = TestKey::new("optbitsundo");
        key.set_value("F", &"507").unwrap();
        let tw = tweak(vec![Change { path: t.path(""), name: "F", value: Val::BitsOff { mask: 4, default: 510 } }]);
        assert_eq!(state(tw), State::On);
        assert!(watchable(tw), "a bits check watches it");
        ok(&undo_script(&defaults(tw)));
        assert_eq!(key.get_value::<String, _>("F").unwrap(), "511", "the feature's own on bit stays on");
        assert_eq!(state(tw), State::Off);
    }

    #[test]
    fn timing_is_the_takes_effect_sentence() {
        assert_eq!(find("mouse-acceleration").and_then(timing), Some("Takes effect after you sign out and back in."));
        assert_eq!(find("search-highlights").and_then(timing), Some(EXPLORER_RESTART));
        assert_eq!(find("telemetry-service").and_then(timing), Some("Takes effect after a restart."));
        assert_eq!(find("transparency").and_then(timing), None);
    }

    #[test]
    fn firmware_tables_read_and_hku_is_a_provider_path() {
        // Every ACPI PC has a FACP table, which proves the signatures are read the right way round.
        use windows_sys::Win32::System::SystemInformation::{EnumSystemFirmwareTables, ACPI};
        let size = unsafe { EnumSystemFirmwareTables(ACPI, std::ptr::null_mut(), 0) };
        let mut buf = vec![0u8; size as usize];
        unsafe { EnumSystemFirmwareTables(ACPI, buf.as_mut_ptr(), size) };
        assert!(firmware_tables(&buf).iter().any(|s| s == b"FACP"), "{:?}", firmware_tables(&buf).iter().map(|s| String::from_utf8_lossy(s).into_owned()).collect::<Vec<_>>());
        let _ = firmware_has_wpbt();
        assert_eq!(ps_path(r"HKU\.DEFAULT\Control Panel\Keyboard"), r"Registry::HKEY_USERS\.DEFAULT\Control Panel\Keyboard");
        assert!(crate::checks::reg_read(r"HKU\.DEFAULT\Control Panel\Keyboard", "InitialKeyboardIndicators").is_some(), "HKU is readable");
    }

    #[test]
    fn utc_clock_counts_a_qword_as_applied() {
        // Set as a QWORD by other tools; the same 1 means the same.
        let (t, key) = TestKey::new("optutc");
        key.set_raw_value("RealTimeIsUniversal", &RegValue { bytes: 1u64.to_le_bytes().to_vec().into(), vtype: RegType::REG_QWORD }).unwrap();
        let tw = tweak(vec![Change { path: t.path(""), name: "RealTimeIsUniversal", value: Val::Dword(1) }]);
        assert_eq!(state(tw), State::On);
        assert_eq!(find("utc-clock").and_then(timing), Some("Takes effect after a restart; if the clock is off then, sync it under Settings > Time & language > Date & time."));
    }

    #[test]
    fn a_refused_value_is_named_in_the_error() {
        let tw = tweak(vec![Change { path: r"HKXX\Nowhere", name: "Blocked it's", value: Val::Dword(1) }]);
        let text = crate::fix::run_wrapped(&apply_script(tw));
        assert!(text.starts_with("FAILED: Blocked it's: "), "{text}");
        assert_eq!(protected_setting("widgets").map(|p| p.1), Some("ms-settings:taskbar"));
        assert!(TWEAKS.iter().filter(|t| protected_setting(t.id).is_some()).count() >= 1);
    }

    #[test]
    fn a_failed_restore_point_doesnt_stop_the_change() {
        // A stand-in for Checkpoint-Computer failing, so the test never makes a real restore point when run as admin.
        let (t, key) = TestKey::new("optrp");
        let tw = tweak(vec![Change { path: t.path(""), name: "V", value: Val::Dword(1) }]);
        let text = crate::fix::run_wrapped(&format!("{}\n{}", not_fatal("throw 'Attempted to perform an unauthorized operation.'"), apply_script(tw)));
        assert!(text.starts_with("OK") && text.contains(&format!("{NO_RESTORE_POINT}: Attempted to perform an unauthorized operation.")), "{text}");
        assert_eq!(key.get_value::<u32, _>("V").unwrap(), 1, "the change went ahead");
        assert!(restore_point_before("x").contains("Checkpoint-Computer"));
    }

    #[test]
    fn restore_all_carries_on_past_a_failure_and_names_it() {
        let (t, key) = TestKey::new("optall");
        key.set_value("A", &7u32).unwrap();
        let path = t.path("");
        let good = tweak(vec![Change { path, name: "A", value: Val::Dword(0) }]);
        let saved = snapshot(good);
        ok(&apply_script(good));
        assert!(!is_back(&saved[0]));
        let bad = vec![Saved { path: r"HKXX\Nowhere".into(), name: "V".into(), value: Some(SavedValue { kind: 4, bytes: 1u32.to_le_bytes().to_vec() }), key_existed: true, created_from: None }];
        let script = restore_all_script(&[("Broken one".into(), bad), ("Good one".into(), saved.clone())]);
        let text = crate::fix::run_wrapped(&script);
        assert!(text.starts_with("FAILED: not put back: Broken one:"), "{text}");
        assert!(!text.contains("Good one"), "{text}");
        assert_eq!(key.get_value::<u32, _>("A").unwrap(), 7, "the good one was still put back");
        assert!(is_back(&saved[0]));
    }

    #[test]
    fn reg_file_puts_every_value_type_back() {
        let (t, key) = TestKey::new("optreg");
        let originals = [
            ("Str \"q\" \\ it's ü", RegType::REG_SZ, utf16z(&[r#"C:\x "y" ü"#])),
            ("Exp", RegType::REG_EXPAND_SZ, utf16z(&[r"%TEMP%\x"])),
            ("Multi", RegType::REG_MULTI_SZ, utf16z(&["a", "b ü", ""])),
            ("Q", RegType::REG_QWORD, 0x1_0000_0002u64.to_le_bytes().to_vec()),
            ("Bin", RegType::REG_BINARY, vec![0, 1, 255]),
            ("Dw", RegType::REG_DWORD, 7u32.to_le_bytes().to_vec()),
        ];
        for (name, vtype, bytes) in &originals {
            key.set_raw_value(name, &RegValue { bytes: bytes.clone().into(), vtype: vtype.clone() }).unwrap();
        }
        let path = t.path("");
        let mut changes: Vec<Change> = originals.iter().map(|(name, ..)| Change { path, name, value: Val::Dword(1) }).collect();
        changes.push(Change { path, name: "Gone", value: Val::Dword(1) });
        let tw = tweak(changes);
        let saved = snapshot(tw);
        ok(&apply_script(tw));
        let dir = std::env::temp_dir().join(format!("argus-test-{}-export", std::process::id()));
        export(&[("Test tweak".into(), saved.clone())], &dir).unwrap();
        let reg = dir.join("values.reg").display().to_string().replace('\'', "''");
        ok(&format!("$ErrorActionPreference = 'Continue'\n& reg.exe import '{reg}' 2>&1 | Out-Null\nif ($LASTEXITCODE) {{ throw \"reg import: $LASTEXITCODE\" }}"));
        for (name, vtype, bytes) in &originals {
            let v = key.get_raw_value(name).unwrap();
            assert_eq!((&v.vtype, v.bytes.as_ref()), (vtype, bytes.as_slice()), "{name}");
        }
        assert!(key.get_raw_value("Gone").is_err(), "a value that wasn't there is deleted again");
        assert!(saved.iter().all(is_back));
        ok(&apply_script(tw));
        let ps = std::fs::read(dir.join("restore.ps1")).unwrap();
        assert!(ps.starts_with(&[0xEF, 0xBB, 0xBF]));
        ok(std::str::from_utf8(&ps[3..]).unwrap());
        assert!(saved.iter().all(is_back), "restore.ps1 puts them back too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undo_script_quotes_previous_values() {
        let saved = vec![
            Saved { path: r"HKCU\A".into(), name: "Gone".into(), value: None, key_existed: true, created_from: None },
            Saved { path: r"HKCU\A".into(), name: "Num".into(), value: Some(SavedValue { kind: 4, bytes: 2u32.to_le_bytes().to_vec() }), key_existed: true, created_from: None },
            Saved { path: r"HKCU\A".into(), name: "Txt".into(), value: Some(SavedValue { kind: 1, bytes: utf16z(&["it's"]) }), key_existed: true, created_from: None },
        ];
        let s = undo_script(&saved);
        assert!(s.contains("Remove-ItemProperty -LiteralPath 'HKCU:\\A' -Name 'Gone'"), "{s}");
        assert!(s.contains("-Name 'Num' -Value 2 -PropertyType DWord"), "{s}");
        assert!(s.contains("-Name 'Txt' -Value 'it''s' -PropertyType String"), "{s}");
        assert!(!s.contains("Remove-Item "), "keys that existed are never removed: {s}");
    }

    #[test]
    fn battery_tweak_goes_through_powercfg_and_undo_sets_the_saved_index() {
        let t = find("battery-turbo").unwrap();
        let p = t.power.as_ref().unwrap();
        let s = apply_script(t);
        assert!(s.starts_with(&format!("powercfg /setdcvalueindex SCHEME_CURRENT {} {} 0\n{CHECK}\npowercfg /setactive SCHEME_CURRENT\n{CHECK}", p.subgroup, p.setting)), "{s}");
        let saved = |value: Option<u32>| Saved {
            path: format!("powercfg:{}:{}", p.subgroup, p.setting),
            name: t.name.into(),
            value: value.map(|v| SavedValue { kind: 4, bytes: v.to_le_bytes().to_vec() }),
            key_existed: true,
            created_from: None,
        };
        let s = undo_script(&[saved(Some(2))]);
        assert!(s.contains(&format!("powercfg /setdcvalueindex SCHEME_CURRENT {} {} 2\n", p.subgroup, p.setting)) && s.contains("back to Aggressive on battery"), "{s}");
        assert_eq!(undo_script(&[saved(None)]), "", "nothing saved, nothing changed");
    }
}
