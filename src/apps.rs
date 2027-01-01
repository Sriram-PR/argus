/// Store apps Windows or the PC maker preinstalls that can be removed without breaking Windows.
/// Game Bar and the Xbox sign-in parts stay off this list: games and Game Mode use them.
pub struct Preinstalled {
    pub label: &'static str,
    pub names: &'static [&'static str],
}

pub const PREINSTALLED: &[Preinstalled] = &[
    Preinstalled { label: "Copilot", names: &["Microsoft.Copilot", "Microsoft.Windows.Ai.Copilot.Provider"] },
    Preinstalled { label: "Microsoft 365 Copilot", names: &["Microsoft.MicrosoftOfficeHub"] },
    Preinstalled { label: "News", names: &["Microsoft.BingNews"] },
    Preinstalled { label: "Weather", names: &["Microsoft.BingWeather"] },
    Preinstalled { label: "Bing Search", names: &["Microsoft.BingSearch"] },
    Preinstalled { label: "Clipchamp", names: &["Clipchamp.Clipchamp"] },
    Preinstalled { label: "Microsoft Teams", names: &["MSTeams", "MicrosoftTeams"] },
    Preinstalled { label: "Outlook (new)", names: &["Microsoft.OutlookForWindows"] },
    Preinstalled { label: "Microsoft To Do", names: &["Microsoft.Todos"] },
    Preinstalled { label: "Power Automate", names: &["Microsoft.PowerAutomateDesktop"] },
    Preinstalled { label: "Sticky Notes", names: &["Microsoft.MicrosoftStickyNotes"] },
    Preinstalled { label: "Get Help", names: &["Microsoft.GetHelp"] },
    Preinstalled { label: "Tips", names: &["Microsoft.Getstarted"] },
    Preinstalled { label: "Feedback Hub", names: &["Microsoft.WindowsFeedbackHub"] },
    Preinstalled { label: "Phone Link", names: &["Microsoft.YourPhone"] },
    Preinstalled { label: "Microsoft Family", names: &["MicrosoftCorporationII.MicrosoftFamily"] },
    Preinstalled { label: "Quick Assist", names: &["MicrosoftCorporationII.QuickAssist"] },
    Preinstalled { label: "Dev Home", names: &["Microsoft.Windows.DevHome"] },
    Preinstalled { label: "Media Player", names: &["Microsoft.ZuneMusic"] },
    Preinstalled { label: "Movies & TV", names: &["Microsoft.ZuneVideo"] },
    Preinstalled { label: "Maps", names: &["Microsoft.WindowsMaps"] },
    Preinstalled { label: "People", names: &["Microsoft.People"] },
    Preinstalled { label: "Sound Recorder", names: &["Microsoft.WindowsSoundRecorder"] },
    Preinstalled { label: "Clock", names: &["Microsoft.WindowsAlarms"] },
    Preinstalled { label: "Solitaire Collection", names: &["Microsoft.MicrosoftSolitaireCollection"] },
    Preinstalled { label: "Xbox app", names: &["Microsoft.GamingApp"] },
    Preinstalled { label: "Mixed Reality Portal", names: &["Microsoft.MixedReality.Portal"] },
    Preinstalled { label: "Cortana", names: &["Microsoft.549981C3F5F10"] },
    Preinstalled { label: "LinkedIn", names: &["7EE7776C.LinkedInforWindows"] },
    Preinstalled { label: "Spotify", names: &["SpotifyAB.SpotifyMusic"] },
];

/// Store apps installed for this account, by package name.
pub fn installed() -> Result<Vec<String>, String> {
    crate::maint::powershell_json(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8\nConvertTo-Json -Compress @(Get-AppxPackage | Where-Object { -not $_.IsFramework } | Select-Object -ExpandProperty Name -Unique)",
        std::time::Duration::from_secs(60),
    )
}

/// The list's apps that are installed, each with its installed package names.
pub fn present(installed: &[String]) -> Vec<(&'static Preinstalled, Vec<String>)> {
    PREINSTALLED
        .iter()
        .filter_map(|p| {
            let names: Vec<String> = p.names.iter().filter(|n| installed.iter().any(|i| i.eq_ignore_ascii_case(n))).map(|n| n.to_string()).collect();
            (!names.is_empty()).then_some((p, names))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_installed_ones() {
        let found = present(&["Microsoft.BingNews".into(), "MSTeams".into(), "Microsoft.Paint".into()]);
        let labels: Vec<&str> = found.iter().map(|(p, _)| p.label).collect();
        assert_eq!(labels, vec!["News", "Microsoft Teams"]);
        assert_eq!(found[1].1, vec!["MSTeams"]);
        assert!(present(&[]).is_empty());
    }

    #[test]
    fn matches_ignore_case_and_keep_every_name() {
        let found = present(&["microsoft.windows.ai.copilot.provider".into(), "Microsoft.Copilot".into(), "Microsoft.Copilot".into()]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.label, "Copilot");
        assert_eq!(found[0].1, vec!["Microsoft.Copilot", "Microsoft.Windows.Ai.Copilot.Provider"]);
    }

    #[test]
    fn list_has_no_repeats_and_nothing_games_need() {
        let mut names: Vec<String> = PREINSTALLED.iter().flat_map(|p| p.names.iter().map(|n| n.to_ascii_lowercase())).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "a package is listed twice");
        for kept in ["microsoft.xboxgamingoverlay", "microsoft.xboxidentityprovider", "microsoft.xbox.tcui", "microsoft.xboxgamecallableui"] {
            assert!(!names.iter().any(|n| n == kept), "{kept} is needed by games");
        }
    }
}
