/// Store apps Windows, other companies or the PC maker preinstall that can be removed without breaking Windows.
/// Game Bar and the Xbox sign-in parts stay off this list: games and Game Mode use them. So do PC-maker apps that
/// control hardware (fans, battery, GPU mode, hotkeys, audio, display) or deliver drivers and BIOS updates.
/// Every package name was checked against at least two sources (the Microsoft Store catalog and debloat lists).
pub struct Preinstalled {
    pub label: &'static str,
    pub names: &'static [&'static str],
    pub group: Group,
    /// What removing it costs, shown beside it; empty when nothing.
    pub note: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Microsoft,
    OtherCompanies,
    PcMaker,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Microsoft => "From Microsoft",
            Group::OtherCompanies => "From other companies",
            Group::PcMaker => "From the PC maker",
        }
    }
}

const fn ms(label: &'static str, names: &'static [&'static str]) -> Preinstalled {
    Preinstalled { label, names, group: Group::Microsoft, note: "" }
}

const fn other(label: &'static str, names: &'static [&'static str]) -> Preinstalled {
    Preinstalled { label, names, group: Group::OtherCompanies, note: "" }
}

const fn maker(label: &'static str, names: &'static [&'static str]) -> Preinstalled {
    Preinstalled { label, names, group: Group::PcMaker, note: "" }
}

impl Preinstalled {
    const fn note(self, note: &'static str) -> Self {
        Preinstalled { note, ..self }
    }
}

pub const PREINSTALLED: &[Preinstalled] = &[
    ms("Copilot", &["Microsoft.Copilot", "Microsoft.Windows.Ai.Copilot.Provider"]),
    ms("Microsoft 365 Copilot", &["Microsoft.MicrosoftOfficeHub"]),
    ms("News", &["Microsoft.BingNews"]),
    ms("Weather", &["Microsoft.BingWeather"]),
    ms("Bing Search", &["Microsoft.BingSearch"]),
    ms("Clipchamp", &["Clipchamp.Clipchamp"]),
    ms("Microsoft Teams", &["MSTeams", "MicrosoftTeams"]),
    ms("Outlook (new)", &["Microsoft.OutlookForWindows"]),
    ms("Mail and Calendar", &["microsoft.windowscommunicationsapps"]),
    ms("Microsoft To Do", &["Microsoft.Todos"]),
    ms("Power Automate", &["Microsoft.PowerAutomateDesktop"]),
    ms("Sticky Notes", &["Microsoft.MicrosoftStickyNotes"]),
    ms("OneNote for Windows 10", &["Microsoft.Office.OneNote"]).note("not OneNote from Office"),
    ms("Microsoft Journal", &["Microsoft.MicrosoftJournal"]),
    ms("Microsoft Whiteboard", &["Microsoft.Whiteboard"]),
    ms("Office Lens", &["Microsoft.OfficeLens"]),
    ms("Get Help", &["Microsoft.GetHelp"]).note("Windows 11 troubleshooters run in it"),
    ms("Tips", &["Microsoft.Getstarted"]),
    ms("Feedback Hub", &["Microsoft.WindowsFeedbackHub"]),
    ms("Phone Link", &["Microsoft.YourPhone"]).note("the phone panel in Start needs it"),
    ms("Cross Device Experience Host", &["MicrosoftWindows.CrossDevice"]).note("using your phone as a webcam and Mobile devices in Settings need it; Windows may bring it back"),
    ms("Microsoft 365 companions", &["Microsoft.M365Companions"]).note("the People, Files and Calendar taskbar apps"),
    ms("Microsoft Start feed", &["Microsoft.StartExperiencesApp"]).note("the news feed in Widgets; turning the feed off in Widgets settings is gentler"),
    ms("Skype", &["Microsoft.SkypeApp"]),
    ms("Messaging", &["Microsoft.Messaging"]),
    ms("Microsoft Family", &["MicrosoftCorporationII.MicrosoftFamily"]),
    ms("Quick Assist", &["MicrosoftCorporationII.QuickAssist"]),
    ms("Dev Home", &["Microsoft.Windows.DevHome"]),
    ms("PC Manager", &["Microsoft.MicrosoftPCManager"]),
    ms("Network Speed Test", &["Microsoft.NetworkSpeedTest"]),
    ms("Mobile Plans", &["Microsoft.OneConnect"]),
    ms("Microsoft Pay", &["Microsoft.Wallet"]),
    ms("Media Player", &["Microsoft.ZuneMusic"]),
    ms("Movies & TV", &["Microsoft.ZuneVideo"]),
    ms("Maps", &["Microsoft.WindowsMaps"]),
    ms("People", &["Microsoft.People"]),
    ms("Sound Recorder", &["Microsoft.WindowsSoundRecorder"]),
    ms("Clock", &["Microsoft.WindowsAlarms"]),
    ms("MSN Money", &["Microsoft.BingFinance"]),
    ms("MSN Sports", &["Microsoft.BingSports"]),
    ms("MSN Travel", &["Microsoft.BingTravel"]),
    ms("MSN Food & Drink", &["Microsoft.BingFoodAndDrink"]),
    ms("MSN Health & Fitness", &["Microsoft.BingHealthAndFitness"]),
    ms("Paint 3D", &["Microsoft.MSPaint"]).note("not Paint"),
    ms("3D Viewer", &["Microsoft.Microsoft3DViewer"]),
    ms("Print 3D", &["Microsoft.Print3D"]),
    ms("Solitaire Collection", &["Microsoft.MicrosoftSolitaireCollection"]),
    ms("Xbox app", &["Microsoft.GamingApp"]).note("PC Game Pass games install through it"),
    ms("Xbox Console Companion", &["Microsoft.XboxApp"]),
    ms("Mixed Reality Portal", &["Microsoft.MixedReality.Portal"]),
    ms("Cortana", &["Microsoft.549981C3F5F10"]),
    ms("3D Builder", &["Microsoft.3DBuilder"]),
    ms("Translator", &["Microsoft.BingTranslator"]),
    ms("Power BI", &["Microsoft.MicrosoftPowerBIForWindows"]),
    ms("Sway", &["Microsoft.Office.Sway"]),
    other("LinkedIn", &["7EE7776C.LinkedInforWindows"]),
    other("Spotify", &["SpotifyAB.SpotifyMusic"]),
    other("WhatsApp", &["5319275A.WhatsAppDesktop"]).note("its chats on this PC go with it"),
    other("Facebook", &["Facebook.Facebook"]),
    other("Instagram", &["Facebook.InstagramBeta"]),
    other("TikTok", &["BytedancePte.Ltd.TikTok"]),
    other("X (Twitter)", &["9E2F88E3.Twitter"]),
    other("Netflix", &["4DF9E0F8.Netflix"]),
    other("Disney+", &["Disney.37853FC22B2CE"]),
    other("Prime Video", &["AmazonVideo.PrimeVideo"]),
    other("Hulu", &["HuluLLC.HuluPlus"]),
    other("Sling TV", &["SlingTVLLC.SlingTV"]),
    other("Plex", &["CAF9E577.Plex"]),
    other("Pandora", &["PandoraMediaInc.29680B314EFC2"]),
    other("iHeartRadio", &["ClearChannelRadioDigital.iHeartRadio"]),
    other("Candy Crush Saga", &["king.com.CandyCrushSaga"]),
    other("Candy Crush Soda Saga", &["king.com.CandyCrushSodaSaga"]),
    other("Bubble Witch 3 Saga", &["king.com.BubbleWitch3Saga"]),
    other("March of Empires", &["A278AB0D.MarchofEmpires", "A278AB0D.59409702A30C3"]),
    other("Asphalt 8", &["GAMELOFTSA.Asphalt8Airborne", "A278AB0D.Asphalt8AirborneWP"]),
    other("Royal Revolt", &["flaregamesGmbH.RoyalRevolt2", "flaregamesGmbH.RoyalRevolt"]),
    other("Hidden City", &["828B5831.HiddenCityMysteryofShadows"]),
    other("FarmVille 2", &["D52A8D61.FarmVille2CountryEscape"]),
    other("Duolingo", &["D5EA27B7.Duolingo-LearnLanguagesforFree"]),
    other("Adobe Express", &["AdobeSystemsIncorporated.AdobeCreativeCloudExpress"]),
    other("Photoshop Express", &["AdobeSystemsIncorporated.AdobePhotoshopExpress"]),
    other("Picsart", &["2FE3CB00.PicsArt-PhotoStudio"]),
    other("Polarr", &["613EBCEA.PolarrPhotoEditorAcademicEdition"]),
    other("Phototastic Collage", &["ThumbmunkeysLtd.PhototasticCollage"]),
    other("Autodesk SketchBook", &["89006A2E.AutodeskSketchBook"]),
    other("Drawboard PDF", &["Drawboard.DrawboardPDF"]),
    other("CyberLink MediaSuite Essentials", &["DB6EA5DB.CyberLinkMediaSuiteEssentials"]),
    other("Code Writer", &["ActiproSoftwareLLC.562882FEEB491"]),
    other("Eclipse Manager", &["46928bounde.EclipseManager"]),
    other("Fitbit Coach", &["Fitbit.FitbitCoach"]),
    other("McAfee (trial)", &["5A894077.McAfeeSecurity"]),
    other("Glance by Mirametrix", &["MirametrixInc.GlancebyMirametrix"]),
    other("ACG Player", &["41038Axilesoft.ACGMediaPlayer"]),
    other("Amazon", &["Amazon.com.Amazon"]),
    other("Caesars Slots", &["Playtika.CaesarsSlotsFreeCasino"]),
    other("Cooking Fever", &["Nordcurrent.CookingFever"]),
    other("Disney Magic Kingdoms", &["A278AB0D.DisneyMagicKingdoms"]),
    other("Flipboard", &["Flipboard.Flipboard"]),
    other("NYT Crossword", &["TheNewYorkTimes.NYTCrossword"]),
    other("One Calendar", &["64885BlueEdge.OneCalendar"]),
    other("TuneIn Radio", &["TuneIn.TuneInRadio"]),
    other("WinZip Universal", &["WinZipComputing.WinZipUniversal"]),
    maker("HP JumpStarts", &["AD2F1837.HPJumpStarts"]),
    maker("HP Explore", &["AD2F1837.HPWelcome"]),
    maker("HP Registration", &["AD2F1837.HPRegistration"]),
    maker("HP Privacy Settings", &["AD2F1837.HPPrivacySettings"]),
    maker("HP System Information", &["AD2F1837.HPSystemInformation"]),
    maker("HP Desktop Support Utilities", &["AD2F1837.HPDesktopSupportUtilities"]),
    maker("HP PC Hardware Diagnostics", &["AD2F1837.HPPCHardwareDiagnosticsWindows"]),
    maker("HP WorkWell", &["AD2F1837.HPWorkWell"]),
    maker("HP QuickDrop", &["AD2F1837.HPQuickDrop"]),
    maker("HP Easy Clean", &["AD2F1837.HPEasyClean"]),
    maker("HP AI Companion", &["AD2F1837.HPAIExperienceCenter"]),
    maker("HP Connected Music", &["AD2F1837.HPConnectedMusic"]),
    maker("HP Connected Drive", &["AD2F1837.HPFileViewer"]),
    maker("Snapfish (HP)", &["AD2F1837.HPConnectedPhotopoweredbySnapfish"]),
    maker("Dell Partner Promo", &["DellInc.PartnerPromo"]),
    maker("Dell Customer Connect", &["DellInc.DellCustomerConnect"]),
    maker("Dell Digital Delivery", &["DellInc.DellDigitalDelivery"]),
    maker("Dell Product Registration", &["DellInc.DellProductRegistration"]),
    maker("Dell Help & Support", &["DellInc.DellHelpSupport"]),
    maker("Acer Product Registration", &["AcerIncorporated.AcerRegistration"]),
    maker("ASUS GiftBox", &["B9ECED6F.ASUSGIFTBOX"]),
    maker("ASUS GlideX", &["B9ECED6F.Glidex"]),
    maker("ASUS eManual", &["B9ECED6F.eManual"]),
    maker("Galaxy Book Experience", &["SAMSUNGELECTRONICSCO.LTD.SamsungWelcome"]),
    maker("Samsung Notes", &["SAMSUNGELECTRONICSCoLtd.SamsungNotes"]),
    maker("Samsung Flow", &["SAMSUNGELECTRONICSCoLtd.SamsungFlux"]),
    maker("Samsung Quick Share", &["SAMSUNGELECTRONICSCoLtd.SamsungQuickShare"]),
    maker("Samsung Multi Control", &["SAMSUNGELECTRONICSCoLtd.MultiControl"]),
    maker("Samsung Second Screen", &["SAMSUNGELECTRONICSCoLtd.SecondScreen"]),
    maker("Samsung Gallery", &["SAMSUNGELECTRONICSCO.LTD.PCGallery"]),
    maker("Samsung Studio", &["SAMSUNGELECTRONICSCO.LTD.SamsungStudio", "SAMSUNGELECTRONICSCO.LTD.StudioPlus"]),
    maker("Samsung Screen Recorder", &["SAMSUNGELECTRONICSCO.LTD.SamsungScreenRecording"]),
    maker("Samsung Cloud", &["SAMSUNGELECTRONICSCO.LTD.SamsungCloudPlatformManag"]),
    maker("Samsung PENUP", &["SAMSUNGELECTRONICSCO.LTD.PENUP"]),
    maker("Bixby", &["SAMSUNGELECTRONICSCO.LTD.Bixby"]),
    maker("SmartThings", &["SAMSUNGELECTRONICSCO.LTD.SmartThingsWindows"]),
    maker("Live Wallpaper (Samsung)", &["Sidia.LiveWallpaper"]),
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

    #[test]
    fn no_name_sits_inside_another_apps_name() {
        // Removed apps are watched by unanchored patterns, so one name inside another would flag the wrong app.
        for a in PREINSTALLED {
            for b in PREINSTALLED.iter().filter(|b| b.label != a.label) {
                for n in a.names {
                    for m in b.names {
                        assert!(!m.to_ascii_lowercase().contains(&n.to_ascii_lowercase()), "{n} ({}) is inside {m} ({})", a.label, b.label);
                    }
                }
            }
        }
    }

    #[test]
    fn groups_stay_together_and_labels_are_unique() {
        let mut seen: Vec<Group> = vec![];
        for p in PREINSTALLED {
            if seen.last() != Some(&p.group) {
                assert!(!seen.contains(&p.group), "{} splits the {:?} group", p.label, p.group);
                seen.push(p.group);
            }
            assert_eq!(PREINSTALLED.iter().filter(|q| q.label == p.label).count(), 1, "{} is listed twice", p.label);
        }
    }

    #[test]
    fn nothing_that_controls_hardware_or_delivers_drivers() {
        let names: Vec<String> = PREINSTALLED.iter().flat_map(|p| p.names.iter().map(|n| n.to_ascii_lowercase())).collect();
        let kept = [
            "E046963F.LenovoCompanion",
            "E046963F.LenovoSettingsforEnterprise",
            "E0469640.LenovoUtility",
            "E0469640.SmartAppearance",
            "E0469640.TrackPointQuickMenu",
            "B9ECED6F.ASUSPCAssistant",
            "B9ECED6F.ArmouryCrate",
            "B9ECED6F.ASUSKeyboardHotkeys",
            "B9ECED6F.ScreenPadMaster",
            "B9ECED6F.Splendid",
            "B9ECED6F.ASUSBatteryHealthCharging",
            "9426MICRO-STARINTERNATION.MSICenter",
            "9426MICRO-STARINTERNATION.DragonCenter",
            "AD2F1837.myHP",
            "AD2F1837.HPSupportAssistant",
            "AD2F1837.HPPowerManager",
            "AD2F1837.HPThermalControl",
            "AD2F1837.OMENCommandCenter",
            "AD2F1837.HPPrinterControl",
            "RealtekSemiconductorCorp.HPAudioControl",
            "DellInc.DellSupportAssistforPCs",
            "DellInc.MyDell",
            "DellInc.DellPowerManager",
            "DellInc.DellCommandUpdate",
            "DellInc.DellUpdate",
            "DellInc.AlienwareCommandCenter",
            "AcerIncorporated.AcerCareCenterS",
            "AcerIncorporated.QuickAccess",
            "AcerIncorporated.AcerSense",
            "AcerIncorporated.PredatorSenseV30",
            "SAMSUNGELECTRONICSCO.LTD.SamsungUpdate",
            "SAMSUNGELECTRONICSCO.LTD.SamsungRecovery",
            "DolbyLaboratories.DolbyAccess",
            "RealtekSemiconductorCorp.RealtekAudioControl",
            "A-Volute.Nahimic",
            "Microsoft.GamingServices",
        ];
        for k in kept {
            assert!(!names.contains(&k.to_ascii_lowercase()), "{k} controls hardware, delivers drivers or runs games");
        }
        assert!(!names.iter().any(|n| n.contains("samsungsettings")), "Samsung Settings controls battery and keyboard");
    }
}
