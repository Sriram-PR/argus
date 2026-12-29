//! Deep, reversible Windows 10/11 optimizations and Potato PC presets.
//! Tweak registry paths and service defaults are adapted from MIT-licensed
//! Sophia Script for Windows and Chris Titus Tech WinUtil, verified for safety.

use crate::checks;
use crate::config;
use crate::fix::{Action, Plan};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Visuals,
    Power,
    Background,
    Privacy,
}

impl Category {
    pub const ALL: &'static [Category] = &[Category::Visuals, Category::Power, Category::Background, Category::Privacy];

    pub fn title(self) -> &'static str {
        match self {
            Category::Visuals => "Visuals & responsiveness",
            Category::Power => "CPU, power & kernel",
            Category::Background => "Background & services",
            Category::Privacy => "Privacy & telemetry",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Potato,
    Gaming,
    Privacy,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Profile::Potato => "Potato PC",
            Profile::Gaming => "Gaming",
            Profile::Privacy => "Privacy",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Profile::Potato => {
                "Low-end Windows profile: disables animations, transparency, logon blur, Widgets, Bing search, background Store apps, svchost splitting, telemetry, consumer promos, activity history and P2P updates. Leaves Search Indexing, Power Plan and Hibernation optional."
            }
            Profile::Gaming => {
                "Low-latency profile: snappy UI animations, Transparency off, Game Mode on, Widgets/Bing/background apps off, High Performance power plan, P2P updates off and taskbar End Task enabled."
            }
            Profile::Privacy => {
                "Reduces data collection: disables telemetry, Advertising ID, tailored experiences, Activity History, Windows consumer promos, Location tracking, Windows AI policies, Bing search and P2P updates."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TweakState {
    Applied,
    Default,
    Partial,
    Unknown,
}

pub struct Tweak {
    pub id: &'static str,
    pub category: Category,
    pub name: &'static str,
    pub impact: &'static str,
    pub detail: &'static str,
    pub caution: &'static str,
    pub admin: bool,
    pub drastic: bool,
    pub needs_restart: bool,
    pub profiles: &'static [Profile],
    pub watch_id: &'static str,
    pub watch_toml: &'static str,
    pub apply_ps: &'static str,
    pub revert_ps: &'static str,
}

pub struct MemInfo {
    pub total_mb: u64,
    pub avail_mb: u64,
    pub load_pct: u32,
}

impl MemInfo {
    pub fn used_mb(&self) -> u64 { self.total_mb.saturating_sub(self.avail_mb) }
}

#[derive(Clone, Debug)]
pub struct ProcMem {
    pub pid: u32,
    pub name: String,
    pub working_set_mb: u64,
    pub can_end: bool,
}

#[derive(Clone, Debug)]
pub struct RestorePointInfo {
    pub description: String,
    pub created: String,
    pub age_days: Option<i64>,
}

#[derive(Serialize)]
struct BackupEntry {
    id: String,
    name: String,
    state: String,
}

#[derive(Serialize)]
struct BackupFile {
    timestamp: String,
    label: String,
    entries: Vec<BackupEntry>,
}

pub fn memory_info() -> Option<MemInfo> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut st: MEMORYSTATUSEX = std::mem::zeroed();
        st.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut st) == 0 {
            return None;
        }
        Some(MemInfo {
            total_mb: st.ullTotalPhys / (1024 * 1024),
            avail_mb: st.ullAvailPhys / (1024 * 1024),
            load_pct: st.dwMemoryLoad,
        })
    }
}

fn is_protected_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "system" | "registry" | "smss.exe" | "csrss.exe" | "wininit.exe" | "services.exe" | "lsass.exe"
            | "winlogon.exe" | "svchost.exe" | "dwm.exe" | "explorer.exe" | "argus.exe" | "memory compression"
            | "fontdrvhost.exe" | "sihost.exe"
    )
}

/// Top memory-using processes via native Win32 (no PowerShell spawn).
pub fn top_memory_processes(limit: usize) -> Vec<ProcMem> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcesses, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut pids = vec![0u32; 1024];
    let mut bytes_returned = 0u32;
    let ok = unsafe { K32EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut bytes_returned) };
    if ok == 0 {
        return vec![];
    }
    let count = (bytes_returned as usize / 4).min(pids.len());
    let mut grouped: std::collections::HashMap<String, (u32, u64)> = std::collections::HashMap::new();

    for &pid in &pids[..count] {
        if pid <= 4 {
            continue;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                continue;
            }
            let mut buf = [0u16; 260];
            let mut size = buf.len() as u32;
            let got_name = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) != 0;
            let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let got_mem = K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0;
            CloseHandle(h);
            if !got_name || !got_mem {
                continue;
            }
            let full = String::from_utf16_lossy(&buf[..size as usize]);
            let name = full.rsplit('\\').next().unwrap_or(&full).to_string();
            let mb = pmc.WorkingSetSize as u64 / (1024 * 1024);
            let entry = grouped.entry(name).or_insert((pid, 0));
            entry.1 += mb;
        }
    }

    let mut rows: Vec<ProcMem> = grouped
        .into_iter()
        .map(|(name, (pid, mb))| {
            let can_end = !is_protected_process(&name);
            ProcMem { pid, name, working_set_mb: mb, can_end }
        })
        .collect();
    rows.sort_by(|a, b| b.working_set_mb.cmp(&a.working_set_mb));
    rows.truncate(limit);
    rows
}

pub fn active_power_scheme() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("powercfg")
        .arg("/getactivescheme")
        .creation_flags(checks::CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if let (Some(a), Some(b)) = (text.find('('), text.rfind(')')) {
        if b > a {
            return Some(text[a + 1..b].trim().to_string());
        }
    }
    Some(text.trim().to_string())
}

pub fn latest_restore_point() -> Result<Option<RestorePointInfo>, String> {
    let ps = r#"
$ErrorActionPreference = 'Stop'
try {
    $rp = Get-ComputerRestorePoint | Sort-Object SequenceNumber -Descending | Select-Object -First 1
    if ($null -eq $rp) { Write-Output 'NONE'; exit 0 }
    $dt = [System.Management.ManagementDateTimeConverter]::ToDateTime($rp.CreationTime)
    $days = [int][math]::Floor(((Get-Date) - $dt).TotalDays)
    Write-Output ("RP|{0}|{1}|{2}" -f ($rp.Description -replace '\|',' '), $dt.ToString('dd MMM yyyy HH:mm'), $days)
} catch {
    Write-Output ("ERR|{0}" -f $_.Exception.Message)
}
"#;
    let out = checks::powershell().args(["-NoProfile", "-Command", ps]).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines().map(str::trim) {
        if line == "NONE" {
            return Ok(None);
        }
        if let Some(rest) = line.strip_prefix("RP|") {
            let parts: Vec<&str> = rest.splitn(3, '|').collect();
            if parts.len() == 3 {
                return Ok(Some(RestorePointInfo {
                    description: parts[0].to_string(),
                    created: parts[1].to_string(),
                    age_days: parts[2].parse().ok(),
                }));
            }
        }
        if let Some(err) = line.strip_prefix("ERR|") {
            return Err(err.to_string());
        }
    }
    Err("Could not read restore points (may require administrator rights or System Restore may be turned off).".into())
}

pub fn create_restore_point_script(desc: &str) -> String {
    let safe = desc.replace('\'', "''");
    format!(
        r#"Write-Output "Ensuring System Restore is enabled on $env:SystemDrive..."
Enable-ComputerRestore -Drive "$env:SystemDrive\" -ErrorAction SilentlyContinue
Write-Output "Creating restore point: '{safe}'..."
Write-Output "Note: Windows limits automatic restore points to once every 24 h by default."
Checkpoint-Computer -Description '{safe}' -RestorePointType 'MODIFY_SETTINGS' -WarningAction Continue
Write-Output "Restore point step finished.""#
    )
}

pub fn prepend_restore_point(plan: &Plan, desc: &str) -> Plan {
    match &plan.action {
        Action::Script { script, .. } => Plan {
            summary: format!("Creates a System Restore Point ('{desc}') first, then: {}", plan.summary),
            action: Action::Script {
                script: format!("{}\r\n\r\n{}", create_restore_point_script(desc), script),
                admin: true,
            },
        },
        Action::Open { .. } => plan.clone(),
    }
}

/// Snapshot current optimize tweak states to optimize-backup.json before applying changes.
pub fn save_backup(label: &str) -> Result<std::path::PathBuf, String> {
    let entries = TWEAKS
        .iter()
        .map(|t| BackupEntry {
            id: t.id.to_string(),
            name: t.name.to_string(),
            state: format!("{:?}", read_state(t.id)),
        })
        .collect();
    let backup = BackupFile {
        timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        label: label.to_string(),
        entries,
    };
    let dir = config::data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("optimize-backup.json");
    let json = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn is_watched(t: &Tweak, cfg: &config::Config) -> bool {
    !t.watch_id.is_empty() && cfg.checks.iter().any(|c| c.id == t.watch_id)
}

pub fn watch_tweak(t: &Tweak) -> Result<bool, String> {
    if t.watch_toml.trim().is_empty() {
        return Err("This tweak doesn't have an automatic check yet.".into());
    }
    let cfg = config::load()?;
    if is_watched(t, &cfg) {
        return Ok(false);
    }
    let path = config::checks_file();
    let mut text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(t.watch_toml.trim());
    text.push('\n');
    // Validate before writing so we never corrupt checks.toml.
    let _: config::Config = toml::from_str(&text).map_err(|e| format!("watch entry invalid: {e}"))?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(true)
}

pub const TWEAKS: &[Tweak] = &[
    // ---------- Visuals & responsiveness ----------
    Tweak {
        id: "visual-fx-perf",
        category: Category::Visuals,
        name: "Visual effects: Best performance",
        impact: "SNAPPY UI",
        detail: "Turns off window/taskbar animations, shadows, Aero Peek and menu delay (10 WinUtil/Sophia keys).",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato],
        watch_id: "opt-visual-fx",
        watch_toml: "[[check]]\nid = \"opt-visual-fx\"\nname = \"Visual effects set for performance\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VisualEffects'\nvalue = \"VisualFXSetting\"\nexpected = 3",
        apply_ps: "\
New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VisualEffects' -Force | Out-Null
New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\DWM' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop' -Name 'DragFullWindows' -Value '0' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop' -Name 'MenuShowDelay' -Value '100' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop\\WindowMetrics' -Name 'MinAnimate' -Value '0' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Keyboard' -Name 'KeyboardDelay' -Value '0' -Type String
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ListviewAlphaSelect' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ListviewShadow' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarAnimations' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarMn' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VisualEffects' -Name 'VisualFXSetting' -Value 3 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\DWM' -Name 'EnableAeroPeek' -Value 0 -Type DWord
Write-Output 'Applied 10 visual effect keys.'",
        revert_ps: "\
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop' -Name 'DragFullWindows' -Value '1' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop' -Name 'MenuShowDelay' -Value '400' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Desktop\\WindowMetrics' -Name 'MinAnimate' -Value '1' -Type String
Set-ItemProperty -Path 'HKCU:\\Control Panel\\Keyboard' -Name 'KeyboardDelay' -Value '1' -Type String
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ListviewAlphaSelect' -Value 1 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'ListviewShadow' -Value 1 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarAnimations' -Value 1 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarMn' -Value 1 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VisualEffects' -Name 'VisualFXSetting' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\DWM' -Name 'EnableAeroPeek' -Value 1 -Type DWord
Write-Output 'Restored visual effects to Windows defaults.'",
    },
    Tweak {
        id: "transparency-off",
        category: Category::Visuals,
        name: "Transparency effects off",
        impact: "SNAPPY UI",
        detail: "Disables Mica/Acrylic transparency in Start, Taskbar and Settings to save GPU compositor overhead.",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming],
        watch_id: "opt-transparency",
        watch_toml: "[[check]]\nid = \"opt-transparency\"\nname = \"Transparency effects off\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize'\nvalue = \"EnableTransparency\"\nexpected = 0",
        apply_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize' -Name 'EnableTransparency' -Value 0 -Type DWord; Write-Output 'Transparency disabled.'",
        revert_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize' -Name 'EnableTransparency' -Value 1 -Type DWord; Write-Output 'Transparency enabled.'",
    },
    Tweak {
        id: "logon-blur-off",
        category: Category::Visuals,
        name: "Sign-in screen blur off",
        impact: "SNAPPY UI",
        detail: "Turns off the acrylic blur on the Windows sign-in screen.",
        caution: "",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato],
        watch_id: "opt-logon-blur",
        watch_toml: "[[check]]\nid = \"opt-logon-blur\"\nname = \"Sign-in screen blur off\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\System'\nvalue = \"DisableAcrylicBackgroundOnLogon\"\nexpected = 1",
        apply_ps: "New-Item -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Force | Out-Null; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'DisableAcrylicBackgroundOnLogon' -Value 1 -Type DWord; Write-Output 'Sign-in blur disabled.'",
        revert_ps: "Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'DisableAcrylicBackgroundOnLogon' -ErrorAction SilentlyContinue; Write-Output 'Sign-in blur restored.'",
    },
    Tweak {
        id: "widgets-off",
        category: Category::Visuals,
        name: "Taskbar Widgets off",
        impact: "HIGH RAM",
        detail: "Stops the WebView2-backed Windows Widgets host from running in the taskbar.",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming],
        watch_id: "opt-widgets",
        watch_toml: "[[check]]\nid = \"opt-widgets\"\nname = \"Taskbar Widgets off\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced'\nvalue = \"TaskbarDa\"\nexpected = 0",
        apply_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarDa' -Value 0 -Type DWord; Write-Output 'Taskbar Widgets disabled.'",
        revert_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'TaskbarDa' -Value 1 -Type DWord; Write-Output 'Taskbar Widgets enabled.'",
    },
    Tweak {
        id: "bing-search-off",
        category: Category::Visuals,
        name: "Start menu Bing web search off",
        impact: "SNAPPY UI",
        detail: "Makes Start search local-only and snappier (no web requests on every keystroke).",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming, Profile::Privacy],
        watch_id: "opt-bing-search",
        watch_toml: "[[check]]\nid = \"opt-bing-search\"\nname = \"Start menu Bing web search off\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Search'\nvalue = \"BingSearchEnabled\"\nexpected = 0",
        apply_ps: "New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Search' -Force | Out-Null; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Search' -Name 'BingSearchEnabled' -Value 0 -Type DWord; Write-Output 'Start Bing search disabled.'",
        revert_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Search' -Name 'BingSearchEnabled' -Value 1 -Type DWord; Write-Output 'Start Bing search enabled.'",
    },
    Tweak {
        id: "taskbar-end-task",
        category: Category::Visuals,
        name: "End Task on taskbar right-click",
        impact: "SNAPPY UI",
        detail: "Adds a quick 'End task' entry to the taskbar context menu (Sophia/WinUtil).",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming],
        watch_id: "opt-end-task",
        watch_toml: "[[check]]\nid = \"opt-end-task\"\nname = \"End Task on taskbar right-click\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\\TaskbarDeveloperSettings'\nvalue = \"TaskbarEndTask\"\nexpected = 1",
        apply_ps: "New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\\TaskbarDeveloperSettings' -Force | Out-Null; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\\TaskbarDeveloperSettings' -Name 'TaskbarEndTask' -Value 1 -Type DWord; Write-Output 'Taskbar End Task enabled.'",
        revert_ps: "Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced\\TaskbarDeveloperSettings' -Name 'TaskbarEndTask' -ErrorAction SilentlyContinue; Write-Output 'Taskbar End Task removed.'",
    },
    Tweak {
        id: "game-mode-on",
        category: Category::Visuals,
        name: "Windows Game Mode on",
        impact: "LOW LATENCY",
        detail: "Lets Windows prioritise active games and suppress update restarts during play.",
        caution: "",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Gaming],
        watch_id: "opt-game-mode",
        watch_toml: "[[check]]\nid = \"opt-game-mode\"\nname = \"Windows Game Mode on\"\ngroup = \"Gaming\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\GameBar'\nvalue = \"AutoGameModeEnabled\"\nexpected = 1",
        apply_ps: "New-Item -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Force | Out-Null; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Name 'AllowAutoGameMode' -Value 1 -Type DWord; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Name 'AutoGameModeEnabled' -Value 1 -Type DWord; Write-Output 'Game Mode enabled.'",
        revert_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Name 'AllowAutoGameMode' -Value 0 -Type DWord; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\GameBar' -Name 'AutoGameModeEnabled' -Value 0 -Type DWord; Write-Output 'Game Mode disabled.'",
    },
    // ---------- CPU, power & kernel ----------
    Tweak {
        id: "svchost-no-split",
        category: Category::Power,
        name: "Collapse svchost.exe splitting",
        impact: "HIGH RAM",
        detail: "Sets SvcHostSplitThresholdInKB above installed RAM to group services and cut idle RAM overhead.",
        caution: "Best on ≤12 GB RAM. May interfere with some Xbox services. Restart required.",
        admin: true,
        drastic: true,
        needs_restart: true,
        profiles: &[Profile::Potato],
        watch_id: "",
        watch_toml: "",
        apply_ps: "\
$kb = [uint32]([math]::Ceiling((Get-CimInstance Win32_PhysicalMemory | Measure-Object Capacity -Sum).Sum / 1KB))
Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control' -Name 'SvcHostSplitThresholdInKB' -Value $kb -Type DWord
Write-Output \"Set SvcHostSplitThresholdInKB to $kb KB (restart required).\"",
        revert_ps: "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control' -Name 'SvcHostSplitThresholdInKB' -Value 3670016 -Type DWord; Write-Output 'Restored default svchost split threshold (3670016 KB).'",
    },
    Tweak {
        id: "power-high-perf",
        category: Category::Power,
        name: "High Performance power plan",
        impact: "LOW LATENCY",
        detail: "Switches the active Windows power scheme to High Performance (revert sets Balanced).",
        caution: "Uses more battery and runs warmer on laptops.",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Gaming],
        watch_id: "",
        watch_toml: "",
        apply_ps: "powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c; Write-Output 'Switched to High Performance power plan.'",
        revert_ps: "powercfg /setactive 381b4222-f694-41f0-9685-ff5bb260df2e; Write-Output 'Switched to Balanced power plan.'",
    },
    Tweak {
        id: "hibernation-off",
        category: Category::Power,
        name: "Disable Hibernation (free SSD space)",
        impact: "DISK SPACE",
        detail: "Runs powercfg /h off to remove hiberfil.sys (often frees 3–12 GB on C:).",
        caution: "Also disables Fast Startup and Hibernate. Keep on if you hibernate your laptop.",
        admin: true,
        drastic: true,
        needs_restart: false,
        profiles: &[],
        watch_id: "",
        watch_toml: "",
        apply_ps: "powercfg /h off; Write-Output 'Hibernation disabled and hiberfil.sys removed.'",
        revert_ps: "powercfg /h on; Write-Output 'Hibernation enabled.'",
    },
    // ---------- Background & services ----------
    Tweak {
        id: "bg-apps-off",
        category: Category::Background,
        name: "Background Store apps off",
        impact: "HIGH RAM",
        detail: "Sets GlobalUserDisabled=1 so Microsoft Store apps stop waking up in the background.",
        caution: "Some Store apps (e.g. Phone Link, Store mail) won't push live background updates.",
        admin: false,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming],
        watch_id: "opt-bg-apps",
        watch_toml: "[[check]]\nid = \"opt-bg-apps\"\nname = \"Background Store apps off\"\ngroup = \"Optimize\"\nkind = \"registry\"\npath = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\BackgroundAccessApplications'\nvalue = \"GlobalUserDisabled\"\nexpected = 1",
        apply_ps: "New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\BackgroundAccessApplications' -Force | Out-Null; Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\BackgroundAccessApplications' -Name 'GlobalUserDisabled' -Value 1 -Type DWord; Write-Output 'Background Store apps disabled.'",
        revert_ps: "Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\BackgroundAccessApplications' -Name 'GlobalUserDisabled' -Value 0 -Type DWord; Write-Output 'Background Store apps enabled.'",
    },
    Tweak {
        id: "services-trim",
        category: Category::Background,
        name: "Trim non-essential services",
        impact: "HIGH RAM",
        detail: "Disables DiagTrack & CscService (Offline Files) and sets MapsBroker & StorSvc to Manual.",
        caution: "Stops Connected User Experiences telemetry and Offline Files sync.",
        admin: true,
        drastic: true,
        needs_restart: false,
        profiles: &[Profile::Potato],
        watch_id: "opt-diagtrack",
        watch_toml: "[[check]]\nid = \"opt-diagtrack\"\nname = \"DiagTrack telemetry service disabled\"\ngroup = \"Optimize\"\nkind = \"service\"\nservice = \"DiagTrack\"\nstart = \"Disabled\"",
        apply_ps: "\
foreach ($s in 'DiagTrack','CscService') { Stop-Service -Name $s -ErrorAction SilentlyContinue; Set-Service -Name $s -StartupType Disabled -ErrorAction SilentlyContinue; Write-Output \"Disabled $s\" }
foreach ($s in 'MapsBroker','StorSvc') { Set-Service -Name $s -StartupType Manual -ErrorAction SilentlyContinue; Write-Output \"Set $s to Manual\" }",
        revert_ps: "\
Set-Service -Name 'CscService' -StartupType Manual -ErrorAction SilentlyContinue; Write-Output 'Set CscService to Manual'
foreach ($s in 'DiagTrack','MapsBroker','StorSvc') { Set-Service -Name $s -StartupType Automatic -ErrorAction SilentlyContinue; Write-Output \"Set $s to Automatic\" }",
    },
    Tweak {
        id: "search-index-off",
        category: Category::Background,
        name: "Windows Search indexing off (WSearch)",
        impact: "DISK SPACE",
        detail: "Stops and disables WSearch to eliminate background disk indexing.",
        caution: "Mainly for HDDs or ultra-low-end PCs. File searches in Explorer/Start will be slower.",
        admin: true,
        drastic: true,
        needs_restart: false,
        profiles: &[],
        watch_id: "opt-wsearch",
        watch_toml: "[[check]]\nid = \"opt-wsearch\"\nname = \"Windows Search indexing off\"\ngroup = \"Optimize\"\nkind = \"service\"\nservice = \"WSearch\"\nstart = \"Disabled\"",
        apply_ps: "Stop-Service -Name 'WSearch' -ErrorAction SilentlyContinue; Set-Service -Name 'WSearch' -StartupType Disabled; Write-Output 'Disabled WSearch service.'",
        revert_ps: "Set-Service -Name 'WSearch' -StartupType Automatic; Start-Service -Name 'WSearch' -ErrorAction SilentlyContinue; Write-Output 'Restored WSearch service.'",
    },
    Tweak {
        id: "delivery-opt-off",
        category: Category::Background,
        name: "Delivery Optimization P2P off",
        impact: "PRIVACY",
        detail: "Sets DODownloadMode=0 so Windows won't share updates over your LAN or internet.",
        caution: "",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Gaming, Profile::Privacy],
        watch_id: "opt-do-policy",
        watch_toml: "[[check]]\nid = \"opt-do-policy\"\nname = \"Delivery Optimization P2P policy off\"\ngroup = \"Updates\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\DeliveryOptimization'\nvalue = \"DODownloadMode\"\nexpected = 0",
        apply_ps: "New-Item -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\DeliveryOptimization' -Force | Out-Null; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\DeliveryOptimization' -Name 'DODownloadMode' -Value 0 -Type DWord; Write-Output 'Delivery Optimization P2P disabled.'",
        revert_ps: "Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\DeliveryOptimization' -Name 'DODownloadMode' -ErrorAction SilentlyContinue; Write-Output 'Delivery Optimization P2P restored.'",
    },
    // ---------- Privacy & telemetry ----------
    Tweak {
        id: "telemetry-core",
        category: Category::Privacy,
        name: "Telemetry, ads & input collection off",
        impact: "PRIVACY",
        detail: "Disables AllowTelemetry, Advertising ID, tailored experiences, feedback prompts, ink/text harvesting and Start app tracking.",
        caution: "Windows Home may clamp AllowTelemetry to Required (1) instead of 0.",
        admin: true,
        drastic: true,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Privacy],
        watch_id: "opt-telemetry",
        watch_toml: "[[check]]\nid = \"opt-telemetry\"\nname = \"AllowTelemetry policy set to 0\"\ngroup = \"Privacy\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\DataCollection'\nvalue = \"AllowTelemetry\"\nexpected = 0",
        apply_ps: "\
New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Name 'Enabled' -Value 0 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Privacy' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Privacy' -Name 'TailoredExperiencesWithDiagnosticDataEnabled' -Value 0 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\Speech_OneCore\\Settings\\OnlineSpeechPrivacy' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Speech_OneCore\\Settings\\OnlineSpeechPrivacy' -Name 'HasAccepted' -Value 0 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\Input\\TIPC' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Input\\TIPC' -Name 'Enabled' -Value 0 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\InputPersonalization' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\InputPersonalization' -Name 'RestrictImplicitInkCollection' -Value 1 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\InputPersonalization' -Name 'RestrictImplicitTextCollection' -Value 1 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\InputPersonalization\\TrainedDataStore' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\InputPersonalization\\TrainedDataStore' -Name 'HarvestContacts' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced' -Name 'Start_TrackProgs' -Value 0 -Type DWord
New-Item -Path 'HKCU:\\Software\\Microsoft\\Siuf\\Rules' -Force | Out-Null
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Siuf\\Rules' -Name 'NumberOfSIUFInPeriod' -Value 0 -Type DWord
New-Item -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\DataCollection' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\DataCollection' -Name 'AllowTelemetry' -Value 0 -Type DWord
Write-Output 'Applied telemetry & ad tracking limits.'",
        revert_ps: "\
Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\DataCollection' -Name 'AllowTelemetry' -ErrorAction SilentlyContinue
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo' -Name 'Enabled' -Value 1 -Type DWord -ErrorAction SilentlyContinue
Set-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Privacy' -Name 'TailoredExperiencesWithDiagnosticDataEnabled' -Value 1 -Type DWord -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Siuf\\Rules' -Name 'NumberOfSIUFInPeriod' -ErrorAction SilentlyContinue
Write-Output 'Restored telemetry defaults.'",
    },
    Tweak {
        id: "activity-feed-off",
        category: Category::Privacy,
        name: "Activity History & cloud upload off",
        impact: "PRIVACY",
        detail: "Sets EnableActivityFeed, PublishUserActivities and UploadUserActivities to 0.",
        caution: "",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Privacy],
        watch_id: "opt-activity-feed",
        watch_toml: "[[check]]\nid = \"opt-activity-feed\"\nname = \"Activity History disabled\"\ngroup = \"Privacy\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\System'\nvalue = \"EnableActivityFeed\"\nexpected = 0",
        apply_ps: "\
New-Item -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'EnableActivityFeed' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'PublishUserActivities' -Value 0 -Type DWord
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name 'UploadUserActivities' -Value 0 -Type DWord
Write-Output 'Activity History disabled.'",
        revert_ps: "\
foreach ($n in 'EnableActivityFeed','PublishUserActivities','UploadUserActivities') {
  Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\System' -Name $n -ErrorAction SilentlyContinue
}
Write-Output 'Activity History restored.'",
    },
    Tweak {
        id: "consumer-features-off",
        category: Category::Privacy,
        name: "Windows Consumer Features off",
        impact: "PRIVACY",
        detail: "Stops Windows from automatically installing promotional third-party apps via CloudContent.",
        caution: "",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Potato, Profile::Privacy],
        watch_id: "opt-consumer-features",
        watch_toml: "[[check]]\nid = \"opt-consumer-features\"\nname = \"Windows Consumer Features off\"\ngroup = \"Privacy\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\CloudContent'\nvalue = \"DisableWindowsConsumerFeatures\"\nexpected = 1",
        apply_ps: "New-Item -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\CloudContent' -Force | Out-Null; Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\CloudContent' -Name 'DisableWindowsConsumerFeatures' -Value 1 -Type DWord; Write-Output 'Consumer Features disabled.'",
        revert_ps: "Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\CloudContent' -Name 'DisableWindowsConsumerFeatures' -ErrorAction SilentlyContinue; Write-Output 'Consumer Features restored.'",
    },
    Tweak {
        id: "location-off",
        category: Category::Privacy,
        name: "Location tracking & Maps auto-update off",
        impact: "PRIVACY",
        detail: "Denies global location consent and disables automatic offline map downloads.",
        caution: "Turns off location for apps like Weather, Maps and Find My Device.",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Privacy],
        watch_id: "opt-location",
        watch_toml: "[[check]]\nid = \"opt-location\"\nname = \"Location consent denied\"\ngroup = \"Privacy\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location'\nvalue = \"Value\"\nexpected = \"Deny\"",
        apply_ps: "\
New-Item -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location' -Name 'Value' -Value 'Deny' -Type String
New-Item -Path 'HKLM:\\SYSTEM\\Maps' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SYSTEM\\Maps' -Name 'AutoUpdateEnabled' -Value 0 -Type DWord
Write-Output 'Location tracking & Maps auto-update disabled.'",
        revert_ps: "\
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\location' -Name 'Value' -Value 'Allow' -Type String -ErrorAction SilentlyContinue
Set-ItemProperty -Path 'HKLM:\\SYSTEM\\Maps' -Name 'AutoUpdateEnabled' -Value 1 -Type DWord -ErrorAction SilentlyContinue
Write-Output 'Location tracking restored.'",
    },
    Tweak {
        id: "windows-ai-off",
        category: Category::Privacy,
        name: "Windows AI / Notepad AI policies off",
        impact: "PRIVACY",
        detail: "Sets DisableAIFeatures=1 for Notepad and hides AI Components in Settings.",
        caution: "",
        admin: true,
        drastic: false,
        needs_restart: false,
        profiles: &[Profile::Privacy],
        watch_id: "opt-windows-ai",
        watch_toml: "[[check]]\nid = \"opt-windows-ai\"\nname = \"Notepad AI features disabled\"\ngroup = \"Privacy\"\nkind = \"registry\"\npath = 'HKLM\\SOFTWARE\\Policies\\WindowsNotepad'\nvalue = \"DisableAIFeatures\"\nexpected = 1",
        apply_ps: "\
New-Item -Path 'HKLM:\\SOFTWARE\\Policies\\WindowsNotepad' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\WindowsNotepad' -Name 'DisableAIFeatures' -Value 1 -Type DWord
New-Item -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer' -Name 'SettingsPageVisibility' -Value 'hide:aicomponents' -Type String
Write-Output 'Windows AI policies disabled.'",
        revert_ps: "\
Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\WindowsNotepad' -Name 'DisableAIFeatures' -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\Explorer' -Name 'SettingsPageVisibility' -ErrorAction SilentlyContinue
Write-Output 'Windows AI policies restored.'",
    },
];

fn reg_eq_u32(path: &str, name: &str, want: u32) -> Option<bool> {
    checks::reg_read(path, name).map(|v| match v {
        checks::RegVal::Int(n) => n == want as i64,
        checks::RegVal::Text(s) => s.trim() == want.to_string(),
        checks::RegVal::Bin(_) => false,
    })
}

fn reg_eq_str(path: &str, name: &str, want: &str) -> Option<bool> {
    checks::reg_read(path, name).map(|v| match v {
        checks::RegVal::Text(s) => s.trim().eq_ignore_ascii_case(want),
        checks::RegVal::Int(n) => n.to_string() == want,
        checks::RegVal::Bin(_) => false,
    })
}

fn reg_u64(path: &str, name: &str) -> Option<u64> {
    match checks::reg_read(path, name)? {
        checks::RegVal::Int(n) => u64::try_from(n).ok(),
        checks::RegVal::Text(s) => s.trim().parse().ok(),
        checks::RegVal::Bin(_) => None,
    }
}

fn svc_start(service: &str) -> Option<u32> {
    reg_u64(&format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{service}"), "Start").and_then(|n| u32::try_from(n).ok())
}

pub fn read_state(id: &str) -> TweakState {
    match id {
        "visual-fx-perf" => {
            let a = reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects", "VisualFXSetting", 3);
            let b = reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarAnimations", 0);
            let c = reg_eq_str(r"HKCU\Control Panel\Desktop\WindowMetrics", "MinAnimate", "0");
            match (a, b, c) {
                (Some(true), Some(true), Some(true)) => TweakState::Applied,
                (Some(true), _, _) | (_, Some(true), _) | (_, _, Some(true)) => TweakState::Partial,
                _ => TweakState::Default,
            }
        }
        "transparency-off" => match reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "logon-blur-off" => match reg_eq_u32(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "DisableAcrylicBackgroundOnLogon", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "widgets-off" => match reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarDa", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "bing-search-off" => match reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "taskbar-end-task" => match reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", "TaskbarEndTask", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "game-mode-on" => match reg_eq_u32(r"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "svchost-no-split" => match reg_u64(r"HKLM\SYSTEM\CurrentControlSet\Control", "SvcHostSplitThresholdInKB") {
            Some(v) if v > 3_670_016 => TweakState::Applied,
            Some(_) => TweakState::Default,
            None => TweakState::Unknown,
        },
        "power-high-perf" => match active_power_scheme() {
            Some(s) if s.to_lowercase().contains("high") => TweakState::Applied,
            Some(_) => TweakState::Default,
            None => TweakState::Unknown,
        },
        "hibernation-off" => match reg_eq_u32(r"HKLM\SYSTEM\CurrentControlSet\Control\Power", "HibernateEnabled", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "bg-apps-off" => match reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", "GlobalUserDisabled", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "services-trim" => {
            let dt = svc_start("DiagTrack") == Some(4);
            let cs = svc_start("CscService") == Some(4);
            match (dt, cs) {
                (true, true) => TweakState::Applied,
                (true, false) | (false, true) => TweakState::Partial,
                _ => TweakState::Default,
            }
        }
        "search-index-off" => match svc_start("WSearch") {
            Some(4) => TweakState::Applied,
            Some(_) => TweakState::Default,
            None => TweakState::Unknown,
        },
        "delivery-opt-off" => match reg_eq_u32(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "telemetry-core" => {
            let t = reg_eq_u32(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "AllowTelemetry", 0) == Some(true);
            let a = reg_eq_u32(r"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0) == Some(true);
            match (t, a) {
                (true, true) => TweakState::Applied,
                (true, false) | (false, true) => TweakState::Partial,
                _ => TweakState::Default,
            }
        }
        "activity-feed-off" => match reg_eq_u32(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", 0) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "consumer-features-off" => match reg_eq_u32(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\CloudContent", "DisableWindowsConsumerFeatures", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "location-off" => match reg_eq_str(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location", "Value", "Deny") {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        "windows-ai-off" => match reg_eq_u32(r"HKLM\SOFTWARE\Policies\WindowsNotepad", "DisableAIFeatures", 1) {
            Some(true) => TweakState::Applied,
            _ => TweakState::Default,
        },
        _ => TweakState::Unknown,
    }
}

/// The service grouping suggestion is documented for machines up to 12 GB.
pub fn suitable_for_memory(t: &Tweak, total_mb: Option<u64>) -> bool {
    t.id != "svchost-no-split" || total_mb.is_some_and(|mb| mb <= 12 * 1024)
}

pub fn profile_plan(profile: Profile, total_mb: Option<u64>) -> Plan {
    let items: Vec<&Tweak> = TWEAKS.iter().filter(|t| t.profiles.contains(&profile) && suitable_for_memory(t, total_mb)).collect();
    let admin = items.iter().any(|t| t.admin);
    let mut script = String::from("$ErrorActionPreference = 'Continue'\r\n");
    for (idx, t) in items.iter().enumerate() {
        script.push_str(&format!(
            "\r\nWrite-Output \"[{}/{}] Applying: {}\"\r\n{}\r\n",
            idx + 1,
            items.len(),
            t.name,
            t.apply_ps
        ));
    }
    Plan {
        summary: format!(
            "Applies {} tweaks for the {} profile. {} You can review every line below and revert individually or with 'Restore defaults'.",
            items.len(),
            profile.name(),
            if items.iter().any(|t| t.needs_restart) { "A restart is recommended afterwards." } else { "" }
        ),
        action: Action::Script { script, admin },
    }
}

pub fn restore_all_plan() -> Plan {
    let mut script = String::from("$ErrorActionPreference = 'Continue'\r\n");
    for (idx, t) in TWEAKS.iter().enumerate() {
        script.push_str(&format!(
            "\r\nWrite-Output \"[{}/{}] Reverting: {}\"\r\n{}\r\n",
            idx + 1,
            TWEAKS.len(),
            t.name,
            t.revert_ps
        ));
    }
    Plan {
        summary: format!("Reverts all {} managed tweaks back toward standard Windows defaults.", TWEAKS.len()),
        action: Action::Script { script, admin: true },
    }
}

pub fn tweak_plan(t: &Tweak, apply: bool) -> Plan {
    Plan {
        summary: if apply {
            if t.caution.is_empty() { t.detail.into() } else { format!("{} Note: {}", t.detail, t.caution) }
        } else {
            format!("Reverts '{}' back toward its standard Windows default.", t.name)
        },
        action: Action::Script {
            script: (if apply { t.apply_ps } else { t.revert_ps }).to_string(),
            admin: t.admin,
        },
    }
}

/// Clean, original PowerShell/P-Invoke script for manual Standby List & working-set trim
/// using Windows native APIs (EmptyWorkingSet / NtSetSystemInformation).
pub fn trim_memory_script() -> String {
    r#"# Manual RAM cache trim: empties idle process working sets and purges the NTFS standby list.
Write-Output "Preparing native memory trim..."
Add-Type -TypeDefinition @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class ArgusMemTrim {
    [DllImport("psapi.dll")]
    public static extern bool EmptyWorkingSet(IntPtr hProcess);

    [DllImport("ntdll.dll")]
    public static extern int NtSetSystemInformation(int infoClass, ref int info, int length);

    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool OpenProcessToken(IntPtr hProcess, uint access, out IntPtr token);

    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool LookupPrivilegeValue(string host, string name, out long luid);

    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool AdjustTokenPrivileges(IntPtr token, bool disableAll, ref TOKEN_PRIVILEGES newState, int len, IntPtr prev, IntPtr retLen);

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    public struct TOKEN_PRIVILEGES {
        public int Count;
        public long Luid;
        public int Attr;
    }

    public static void EnablePrivilege(string name) {
        IntPtr tok;
        if (!OpenProcessToken(Process.GetCurrentProcess().Handle, 0x0028, out tok)) return;
        long luid;
        if (!LookupPrivilegeValue(null, name, out luid)) return;
        var tp = new TOKEN_PRIVILEGES { Count = 1, Luid = luid, Attr = 2 };
        AdjustTokenPrivileges(tok, false, ref tp, Marshal.SizeOf(tp), IntPtr.Zero, IntPtr.Zero);
    }

    public static int TrimWorkingSets() {
        EnablePrivilege("SeProfileSingleProcessPrivilege");
        EnablePrivilege("SeIncreaseQuotaPrivilege");
        int count = 0;
        foreach (var p in Process.GetProcesses()) {
            try { if (EmptyWorkingSet(p.Handle)) count++; } catch {}
        }
        return count;
    }

    public static int PurgeStandby() {
        // SystemMemoryListInformation = 80; MemoryPurgeStandbyList = 4
        int purgeStandby = 4;
        return NtSetSystemInformation(80, ref purgeStandby, sizeof(int));
    }
}
"@
$n = [ArgusMemTrim]::TrimWorkingSets()
Write-Output "Trimmed working sets for $n processes."
$rc = [ArgusMemTrim]::PurgeStandby()
Write-Output "Standby list purge status code: $rc (0 = success)."
"#
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tweak_ids_are_unique_and_non_empty() {
        let mut seen = std::collections::HashSet::new();
        for t in TWEAKS {
            assert!(!t.id.is_empty());
            assert!(seen.insert(t.id), "duplicate tweak id: {}", t.id);
            assert!(!t.apply_ps.trim().is_empty(), "empty apply_ps for {}", t.id);
            assert!(!t.revert_ps.trim().is_empty(), "empty revert_ps for {}", t.id);
        }
    }

    #[test]
    fn watch_toml_entries_parse_cleanly() {
        for t in TWEAKS {
            if !t.watch_toml.is_empty() {
                let parsed: config::Config = toml::from_str(t.watch_toml).unwrap_or_else(|e| panic!("{}: {e}", t.id));
                assert_eq!(parsed.checks.len(), 1);
                assert_eq!(parsed.checks[0].id, t.watch_id);
            }
        }
    }

    #[test]
    fn potato_profile_contains_core_low_end_tweaks() {
        let ids: Vec<&str> = TWEAKS.iter().filter(|t| t.profiles.contains(&Profile::Potato)).map(|t| t.id).collect();
        for must in ["visual-fx-perf", "transparency-off", "widgets-off", "bing-search-off", "svchost-no-split", "bg-apps-off"] {
            assert!(ids.contains(&must), "Potato profile missing {must}");
        }
        assert!(!ids.contains(&"search-index-off"));
        assert!(!ids.contains(&"hibernation-off"));
    }
}
