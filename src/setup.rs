use crate::time::Time;
use crate::{config, state};
use serde::{Deserialize, Serialize};

/// Everything you set up in argus, for another PC or after reinstalling Windows: your checks, which are
/// muted and your settings. What argus has learned about this PC (findings, known apps) stays behind.
#[derive(Serialize, Deserialize)]
pub struct Setup {
    pub argus_setup: u32,
    pub exported: String,
    pub checks: String,
    pub muted: Vec<String>,
    pub settings: state::Settings,
}

impl Setup {
    pub fn summary(&self) -> String {
        let checks = config::parse(&self.checks).map(|c| c.checks.len()).unwrap_or(0);
        let s = &self.settings;
        let gpu = s.gpu_by_power.len();
        format!("{checks} checks, {} muted, {gpu} app{} in Graphics per app, exported {}", self.muted.len(), if gpu == 1 { "" } else { "s" }, self.exported)
    }
}

pub fn current() -> Result<Setup, String> {
    let checks = std::fs::read_to_string(config::checks_file()).map_err(|e| format!("could not read checks.toml: {e}"))?;
    let st = state::load();
    let mut settings = st.settings.clone();
    settings.awake_until = None;
    Ok(Setup { argus_setup: 1, exported: Time::now().format("%d %b %Y").to_string(), checks, muted: st.muted.clone(), settings })
}

pub fn read(text: &str) -> Result<Setup, String> {
    let s: Setup = serde_json::from_str(text).map_err(|e| format!("not an argus setup file ({e})"))?;
    if s.argus_setup != 1 {
        return Err(format!("made by a newer argus (setup format {})", s.argus_setup));
    }
    config::parse(&s.checks).map_err(|e| format!("its checks don't load: {e}"))?;
    Ok(s)
}

/// Replaces checks.toml (backing it up first), the muted list and settings. Returns the backup's path.
pub fn apply(s: &Setup) -> Result<Option<std::path::PathBuf>, String> {
    let backup = config::backup_current()?;
    // Apps leaving Graphics per app go back to Windows deciding, as Remove does there.
    let old = state::load().settings;
    for app in old.gpu_by_power.iter().filter(|a| !s.settings.gpu_by_power.contains(a)) {
        crate::gpu::clear(app);
    }
    std::fs::write(config::checks_file(), &s.checks).map_err(|e| format!("could not write checks.toml: {e}"))?;
    state::update(|st| {
        st.settings = s.settings.clone();
        st.muted = s.muted.clone();
    })?;
    Ok(backup)
}

fn file_dialog(kind: &str, extra: &str) -> Result<Option<String>, String> {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms\n$owner = New-Object System.Windows.Forms.Form -Property @{{ TopMost = $true }}\n$d = New-Object System.Windows.Forms.{kind} -Property @{{ Filter = 'argus setup (*.json)|*.json'; Title = 'argus setup'{extra} }}\nif ($d.ShowDialog($owner) -eq 'OK') {{ $d.FileName }}"
    );
    let out = crate::checks::powershell().args(["-NoProfile", "-STA", "-Command", &script]).output().map_err(|e| e.to_string())?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!path.is_empty()).then_some(path))
}

/// Asks where to save, then writes the setup there. None if you cancelled.
pub fn export_to_file() -> Result<Option<String>, String> {
    let setup = current()?;
    let Some(path) = file_dialog("SaveFileDialog", "; FileName = 'argus-setup.json'")? else { return Ok(None) };
    let text = serde_json::to_string_pretty(&setup).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("could not save {path}: {e}"))?;
    Ok(Some(path))
}

/// Asks for a setup file and reads it, without applying anything yet.
pub fn pick_file() -> Result<Option<(String, Setup)>, String> {
    let Some(path) = file_dialog("OpenFileDialog", "")? else { return Ok(None) };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("could not read {path}: {e}"))?;
    Ok(Some((path, read(text.trim_start_matches('\u{feff}'))?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Setup {
        let mut settings = state::Settings { gpu_by_power: vec![r"C:\Games\x.exe".into()], winget_skip: vec!["Vendor.App".into()], theme: "paper".into(), ..Default::default() };
        settings.quiet_hours = false;
        settings.quiet_from = 1;
        Setup { argus_setup: 1, exported: "31 Dec 2026".into(), checks: crate::config::PRESETS[0].toml.to_string(), muted: vec!["disk-c".into()], settings }
    }

    #[test]
    fn export_then_import_gives_the_same_setup() {
        let s = sample();
        let back = read(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(back.checks, s.checks);
        assert_eq!(back.muted, s.muted);
        assert_eq!(back.exported, s.exported);
        assert_eq!(serde_json::to_value(&back.settings).unwrap(), serde_json::to_value(&s.settings).unwrap());
    }

    #[test]
    fn summary_counts() {
        let mut s = sample();
        let n = crate::config::parse(&s.checks).unwrap().checks.len();
        assert_eq!(s.summary(), format!("{n} checks, 1 muted, 1 app in Graphics per app, exported 31 Dec 2026"));
        s.settings.gpu_by_power.push("y.exe".into());
        s.checks = "broken [".into();
        assert!(s.summary().starts_with("0 checks, 1 muted, 2 apps in"));
    }

    fn refusal(text: &str) -> String {
        read(text).err().expect("refused")
    }

    #[test]
    fn bad_files_are_refused() {
        assert!(refusal("not json").starts_with("not an argus setup file"));
        assert!(read("{\"argus_setup\":1}").is_err());
        let mut v = serde_json::to_value(sample()).unwrap();
        v["argus_setup"] = 2.into();
        assert!(refusal(&v.to_string()).contains("newer argus"));
        v["argus_setup"] = 1.into();
        v["checks"] = "[[check]]\nid = \"a\"\n".into();
        assert!(refusal(&v.to_string()).starts_with("its checks don't load"));
    }

    #[test]
    fn older_setup_file_gets_default_settings() {
        let text = r#"{"argus_setup":1,"exported":"1 Dec 2026","checks":"","muted":[],"settings":{"interval_minutes":15}}"#;
        let s = read(text).unwrap();
        assert_eq!((s.settings.interval_minutes, s.settings.quiet_from, s.settings.theme.as_str()), (15, 23, "paper"));
    }
}
