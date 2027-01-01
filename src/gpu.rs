use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

/// Where Settings > System > Display > Graphics keeps its per-app choice, keyed by exe path.
const KEY: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
const POWER_SAVING: u8 = 1;
const HIGH_PERFORMANCE: u8 = 2;

/// The exes an entry stands for. Apps like Discord keep each version in its own `app-x.y.z` folder and
/// Windows keys the preference by full path, so every version folder next to the entry's is included.
pub fn targets(entry: &str) -> Vec<PathBuf> {
    let path = Path::new(entry);
    let (Some(dir), Some(file)) = (path.parent(), path.file_name()) else { return vec![] };
    let is_versioned = dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("app-"));
    // A launcher beside the version folders (Discord's Start menu shortcut points at one) stands for them too.
    let has_versions = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().starts_with("app-") && e.path().join(file).is_file());
    let root = if is_versioned { dir.parent() } else { Some(dir).filter(|d| has_versions(d)) };
    let Some(root) = root else {
        return if path.is_file() { vec![path.to_path_buf()] } else { vec![] };
    };
    let mut out: Vec<PathBuf> =
        std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("app-")).map(|e| e.path().join(file)).filter(|p| p.is_file()).collect();
    out.sort();
    out
}

/// A short name: the app folder for versioned apps (Discord), otherwise the exe name.
pub fn display_name(entry: &str) -> String {
    let path = Path::new(entry);
    let dir = path.parent();
    if let Some(app) = dir.filter(|d| d.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("app-"))).and_then(|d| d.parent()).and_then(|r| r.file_name()) {
        return app.to_string_lossy().into_owned();
    }
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| entry.to_string())
}

/// The stored value can hold other settings too (`GpuPreference=2;AutoHDREnable=1;`); only GpuPreference changes.
fn with_preference(value: &str, pref: Option<u8>) -> String {
    let mut parts: Vec<String> = value.split(';').filter(|p| !p.is_empty() && !p.starts_with("GpuPreference=")).map(str::to_string).collect();
    if let Some(p) = pref {
        parts.insert(0, format!("GpuPreference={p}"));
    }
    parts.iter().map(|p| format!("{p};")).collect()
}

fn wants_discrete(entry: &String, always_discrete: &[String], always_integrated: &[String], plugged_in: bool) -> bool {
    !always_integrated.contains(entry) && (plugged_in || always_discrete.contains(entry))
}

/// Sets each listed app's GPU: fixed for apps in `always_discrete` or `always_integrated`, otherwise the discrete
/// GPU when plugged in and the integrated one on battery. Returns each app whose setting changed, with the GPU it got.
pub fn apply(entries: &[String], always_discrete: &[String], always_integrated: &[String], plugged_in: bool) -> Vec<(String, &'static str)> {
    let Ok((key, _)) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY) else { return vec![] };
    let mut changed = vec![];
    for entry in entries {
        let discrete = wants_discrete(entry, always_discrete, always_integrated, plugged_in);
        let pref = if discrete { HIGH_PERFORMANCE } else { POWER_SAVING };
        let mut any = false;
        for exe in targets(entry) {
            let name = exe.display().to_string();
            let old: String = key.get_value(&name).unwrap_or_default();
            let new = with_preference(&old, Some(pref));
            if old != new && key.set_value(&name, &new).is_ok() {
                any = true;
            }
        }
        if any {
            changed.push((display_name(entry), if discrete { "discrete" } else { "integrated" }));
        }
    }
    changed
}

/// Hands an app back to Windows' default choice.
pub fn clear(entry: &str) {
    let Ok(key) = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(KEY, KEY_READ | KEY_SET_VALUE) else { return };
    for exe in targets(entry) {
        let name = exe.display().to_string();
        let Ok(old) = key.get_value::<String, _>(&name) else { continue };
        let new = with_preference(&old, None);
        let _ = if new.is_empty() { key.delete_value(&name) } else { key.set_value(&name, &new) };
    }
}

/// Set by Windows the moment the PC is plugged in or unplugged; the tray loop picks it up within a quarter second.
pub static POWER_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asks Windows to call back on every switch between mains and battery, instead of polling for it.
pub fn watch_power_source() {
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Power::{PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS};
    use windows_sys::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;
    const GUID_ACDC_POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
    unsafe extern "system" fn on_change(_: *const core::ffi::c_void, _: u32, _: *const core::ffi::c_void) -> u32 {
        POWER_CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
        0
    }
    // Windows reads these parameters for as long as the registration lives, which is the tray app's lifetime.
    let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(on_change), Context: std::ptr::null_mut() }));
    let mut handle = std::ptr::null_mut();
    unsafe {
        PowerSettingRegisterNotification(&GUID_ACDC_POWER_SOURCE, DEVICE_NOTIFY_CALLBACK, params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS as *mut core::ffi::c_void, &mut handle);
    }
}

#[derive(serde::Deserialize, Clone)]
pub struct App {
    pub name: String,
    pub path: String,
}

/// Apps from the Start menu, with each shortcut resolved to the exe it starts.
pub fn start_menu_apps() -> Result<Vec<App>, String> {
    let script = r#"$shell = New-Object -ComObject WScript.Shell
$best = @{}
foreach ($d in @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('CommonPrograms'))) {
    Get-ChildItem -Path $d -Recurse -Filter *.lnk -ErrorAction SilentlyContinue | ForEach-Object {
        $l = $shell.CreateShortcut($_.FullName)
        $t = $l.TargetPath
        if ($t -notlike '*.exe' -or -not (Test-Path -LiteralPath $t)) { return }
        if ((Split-Path $t -Leaf) -ieq 'Update.exe' -and $l.Arguments -match '--processStart\s+"?([^"\s]+)') {
            $t = Join-Path (Split-Path $t) $Matches[1]
        }
        if ($_.BaseName -match 'uninstall|readme|help|website|manual|reset' -or $t -match '\\Windows\\') { return }
        $key = $t.ToLower()
        if (-not $best.ContainsKey($key) -or $_.BaseName.Length -lt $best[$key].name.Length) { $best[$key] = [pscustomobject]@{ name = $_.BaseName; path = $t } }
    }
}
ConvertTo-Json -Compress -InputObject @($best.Values | Sort-Object name)"#;
    crate::maint::powershell_json(script, std::time::Duration::from_secs(60))
}

/// Opens Windows' file picker for an exe. Runs on a worker thread; the picker is kept on top of argus.
pub fn pick_exe() -> Result<Option<String>, String> {
    let script = "Add-Type -AssemblyName System.Windows.Forms\n$owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }\n$d = New-Object System.Windows.Forms.OpenFileDialog -Property @{ Filter = 'Programs (*.exe)|*.exe'; Title = 'Choose an app' }\nif ($d.ShowDialog($owner) -eq 'OK') { $d.FileName }";
    let out = crate::checks::powershell().args(["-NoProfile", "-STA", "-Command", script]).output().map_err(|e| e.to_string())?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!path.is_empty()).then_some(path))
}

/// The graphics chips Windows would pick, which decides whether choosing per app means anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chips {
    /// A power-saving chip and a separate high-performance one, as in most gaming laptops.
    Two { integrated: String, discrete: String },
    /// One chip does both, so there's nothing to switch between.
    One(String),
    /// Windows couldn't say; everything stays available rather than hidden by mistake.
    Unknown,
}

/// Asks DXGI which chip it uses for minimum power and which for high performance, once per run.
pub fn chips() -> &'static Chips {
    static CHIPS: std::sync::OnceLock<Chips> = std::sync::OnceLock::new();
    CHIPS.get_or_init(read_chips)
}

fn read_chips() -> Chips {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
    };
    // SAFETY: plain DXGI calls with no pointers of ours; every result is checked.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory6>() else { return Chips::Unknown };
        let first = |pref: DXGI_GPU_PREFERENCE| -> Option<(String, i64)> {
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByGpuPreference(0, pref).ok()?;
            let desc = adapter.GetDesc1().ok()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return None;
            }
            let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            let luid = ((desc.AdapterLuid.HighPart as i64) << 32) | desc.AdapterLuid.LowPart as i64;
            Some((String::from_utf16_lossy(&desc.Description[..len]).trim().to_string(), luid))
        };
        match (first(DXGI_GPU_PREFERENCE_MINIMUM_POWER), first(DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)) {
            (Some(low), Some(high)) if low.1 != high.1 => Chips::Two { integrated: low.0, discrete: high.0 },
            (Some(one), Some(_)) => Chips::One(one.0),
            _ => Chips::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_windows_for_the_graphics_chips() {
        // Whatever the machine has, including none on a CI runner, reading it mustn't fail.
        match chips() {
            Chips::Two { integrated, discrete } => assert!(!integrated.is_empty() && !discrete.is_empty()),
            Chips::One(name) => assert!(!name.is_empty()),
            Chips::Unknown => {}
        }
    }

    #[test]
    fn each_mode_picks_its_gpu() {
        let (game, chat, other) = ("game".to_string(), "chat".to_string(), "other".to_string());
        let (d, i) = (vec![game.clone()], vec![chat.clone()]);
        for plugged in [true, false] {
            assert!(wants_discrete(&game, &d, &i, plugged), "always discrete");
            assert!(!wants_discrete(&chat, &d, &i, plugged), "always integrated");
            assert_eq!(wants_discrete(&other, &d, &i, plugged), plugged, "by power source");
            assert!(!wants_discrete(&game, &d, &d, plugged), "in both lists, integrated wins");
        }
    }

    #[test]
    fn only_the_gpu_preference_changes() {
        assert_eq!(with_preference("", Some(2)), "GpuPreference=2;");
        assert_eq!(with_preference("GpuPreference=1;AutoHDREnable=1;", Some(2)), "GpuPreference=2;AutoHDREnable=1;");
        assert_eq!(with_preference("AppStatus=0;", Some(1)), "GpuPreference=1;AppStatus=0;");
        assert_eq!(with_preference("GpuPreference=2;", None), "");
        assert_eq!(with_preference("GpuPreference=2;AppStatus=0;", None), "AppStatus=0;");
        assert_eq!(with_preference("AutoHDREnable=1", Some(1)), "GpuPreference=1;AutoHDREnable=1;");
        assert_eq!(with_preference("GpuPreference=1;GpuPreference=2;", Some(2)), "GpuPreference=2;");
        assert_eq!(with_preference("", None), "");
    }

    #[test]
    fn versioned_apps_cover_every_version() {
        let root = std::env::temp_dir().join(format!("argus-gpu-test-{}", std::process::id()));
        for v in ["app-1.0.1", "app-1.0.2", "packages"] {
            std::fs::create_dir_all(root.join(v)).unwrap();
        }
        for v in ["app-1.0.1", "app-1.0.2"] {
            std::fs::write(root.join(v).join("Discord.exe"), b"").unwrap();
        }
        let entry = root.join("app-1.0.1").join("Discord.exe").display().to_string();
        let found = targets(&entry);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(display_name(&entry), root.file_name().unwrap().to_string_lossy());
        std::fs::write(root.join("Discord.exe"), b"").unwrap();
        assert_eq!(targets(&root.join("Discord.exe").display().to_string()).len(), 2, "a launcher beside the versions stands for them");
        let plain = root.join("packages").join("tool.exe");
        std::fs::write(&plain, b"").unwrap();
        assert_eq!(targets(&plain.display().to_string()), vec![plain.clone()]);
        assert_eq!(display_name(&plain.display().to_string()), "tool");
        std::fs::create_dir_all(root.join("app-0.9")).unwrap();
        assert_eq!(targets(&entry).len(), 2, "a version folder without the exe is left out");
        assert!(targets(&root.join("gone.exe").display().to_string()).is_empty(), "a missing exe stands for nothing");
        let _ = std::fs::remove_dir_all(&root);
    }
}
