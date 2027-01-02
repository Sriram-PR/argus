//! Windows' optional features, as in "Turn Windows features on or off": listed, switched on or off, never removed.
use crate::fix::q;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
pub struct Feature {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Caption", default)]
    pub caption: String,
    #[serde(rename = "On")]
    pub on: bool,
}

/// What the script prints when Windows needs a restart to finish.
pub const RESTART: &str = "RESTART";

/// Every feature this edition has. Win32_OptionalFeature reads without admin, unlike Get-WindowsOptionalFeature;
/// InstallState 1 is on and 2 off, and 3 (absent: its files aren't on the PC) is left out. Features an edition
/// lacks, like Windows Sandbox on Home, aren't listed at all.
pub fn list() -> Result<Vec<Feature>, String> {
    let script = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
ConvertTo-Json -Compress -InputObject @(Get-CimInstance Win32_OptionalFeature | Where-Object { $_.InstallState -in 1, 2 } | Sort-Object Caption | ForEach-Object {
  @{ Name = $_.Name; Caption = "$($_.Caption)"; On = ($_.InstallState -eq 1) }
})"#;
    crate::maint::powershell_json(script, std::time::Duration::from_secs(60))
}

/// `-All` also turns on the features this one needs; turning off leaves the ones it needed alone.
pub fn switch_script(name: &str, on: bool) -> String {
    let (verb, all) = if on { ("Enable", " -All") } else { ("Disable", "") };
    format!(
        "$r = {verb}-WindowsOptionalFeature -Online -FeatureName {n}{all} -NoRestart -ErrorAction Stop\nif ($r.RestartNeeded) {{ Write-Output '{RESTART}' }}\nWrite-Output {}",
        q(&format!("{name}: {}", if on { "on" } else { "off" })),
        n = q(name),
    )
}

/// Why a feature that's on is worth turning off, for the ones Microsoft says so about or that send plain text.
pub fn risky(name: &str) -> Option<&'static str> {
    if name.starts_with("SMB1Protocol") {
        Some("SMB 1.0 is deprecated; Microsoft says it shouldn't be installed or turned on.")
    } else if name.starts_with("MicrosoftWindowsPowerShellV2") {
        Some("PowerShell 2.0 is deprecated and Microsoft has removed it from current Windows 11.")
    } else if name == "TelnetClient" || name == "TFTP" {
        Some("An old tool that sends everything unencrypted; off unless you use it.")
    } else {
        None
    }
}

/// What may stop working if this feature is turned off, for the confirm.
pub fn needed_by(name: &str) -> Option<&'static str> {
    Some(match name {
        "VirtualMachinePlatform" | "Microsoft-Windows-Subsystem-Linux" => "WSL may stop working.",
        "HypervisorPlatform" => "Virtual machine apps and Android emulators that use it may stop working.",
        "NetFx3" => "Older apps and games that need .NET 3.5 may stop working.",
        "Printing-PrintToPDFServices-Features" => "The Microsoft Print to PDF printer goes.",
        "MediaPlayback" => "Windows Media Player Legacy and some media parts may stop working.",
        "SearchEngine-Client-Package" => "Windows Search may stop finding files.",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_names_the_feature_and_reports_a_restart() {
        let on = switch_script("It's-X", true);
        assert!(on.contains("Enable-WindowsOptionalFeature -Online -FeatureName 'It''s-X' -All -NoRestart"), "{on}");
        assert!(on.contains("RestartNeeded") && on.contains(RESTART));
        let off = switch_script("NetFx3", false);
        assert!(off.contains("Disable-WindowsOptionalFeature -Online -FeatureName 'NetFx3' -NoRestart") && !off.contains("-All"), "{off}");
    }

    #[test]
    fn flags() {
        assert!(risky("SMB1Protocol-Client").is_some() && risky("TelnetClient").is_some() && risky("NetFx3").is_none());
        assert!(needed_by("Microsoft-Windows-Subsystem-Linux").is_some() && needed_by("TelnetClient").is_none());
    }

    #[test]
    #[ignore = "reads this PC's features"]
    fn lists_without_admin() {
        let l = list().unwrap();
        assert!(l.iter().any(|f| f.name == "NetFx3"), "{l:?}");
    }
}
