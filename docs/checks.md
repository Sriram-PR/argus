# Checks

A check watches one setting and tells you when it stops being the way you set it. Almost everything below is done in the app; `checks.toml`, where checks are stored, only needs opening for the few things the app doesn't build (see [The checks.toml file](#the-checkstoml-file)).

## Where checks come from

On first start argus sets up its bundled **Basic** set: free space on C:, suggested apps, advertising ID, tailored experiences, update peer sharing and Game Bar recording. After that, checks come from:

- **Add check** on the Checks page: a service's start type, a registry value, a scheduled task that should stay off, free space on a drive, a program that should stay uninstalled, a process that shouldn't be running, a Store app that should stay removed, where updates come from (**Update sharing**: Microsoft only, or also PCs on your network or the internet), a scheduled task that should stay gone (**Task gone**, by name, `*` allowed, in any folder), where a folder such as Documents, Pictures or Downloads is (**Folder**, so you hear if it moves, say into OneDrive), or a value in an app's JSON settings file (**App setting**: the file, %VARIABLES% allowed, and a path into it like `/enabled/Peek`; the check expects the value it has now).
- **Watch** on a tweak (Tweaks, or Ads and suggestions and AI features on Apps), on a startup app you've turned off (Apps → Startup apps), or on a removed Store app (Apps → Preinstalled apps). Removing Store apps from Preinstalled apps also watches them.
- **Settings → Start from a preset**, which replaces all your checks with a ready-made set: **Basic**, **Privacy**, **No ads**, **No AI**, **Security** or **Gaming** (see [Presets](#presets)).

## Presets

**Settings → Checks → Start from a preset** replaces all your checks with a ready-made set, after a confirm that lists what it watches; your current checks are copied to the backups folder first. The **?** beside the buttons opens this section. Every preset is **Basic** plus a few tweaks from the Tweaks and Apps pages. Each of those becomes the tweak's own watch check: it reads the tweak's first value, shows as a problem until the tweak is applied, and its **Fix** applies the whole tweak, setting every value listed below (with the admin prompt where the tweak needs admin). Nothing changes until you press Fix, and a tweak you've already applied is simply *ok*. Undo for a tweak stays on the Tweaks page.

### Basic

What a new install starts with. It only reads:

- **Enough free space on C:**: at least 30 GB free, so updates and apps don't run out of space.
- **Suggested apps (silent installs) off**: `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SilentInstalledAppsEnabled` is 0.
- **Advertising ID off**: `HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo\Enabled` is 0.
- **Tailored experiences off**: `HKCU\Software\Microsoft\Windows\CurrentVersion\Privacy\TailoredExperiencesWithDiagnosticDataEnabled` is 0.
- **Peer sharing of updates off**: Delivery Optimization downloads updates only from Microsoft.
- **Game Bar background recording off** and **Game Bar app capture off**: `HKCU\System\GameConfigStore\GameDVR_Enabled` and `HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR\AppCaptureEnabled` are 0.

### Privacy

Basic, plus what Windows collects: diagnostic data, activity history, feedback requests, app-launch tracking, inking and typing, the language list, the typing dictionary and online speech recognition.

- **Limit diagnostic data to required**: Limits diagnostic data to the required level, the lowest Windows Home allows. Sets `HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection\AllowTelemetry`. Fix needs admin.
- **Turn off activity history**: Windows stops recording and uploading the apps and files you use. Sets `HKLM\SOFTWARE\Policies\Microsoft\Windows\System\PublishUserActivities`, `HKLM\SOFTWARE\Policies\Microsoft\Windows\System\UploadUserActivities`. Fix needs admin.
- **Stop Windows asking for feedback**: The same as setting Feedback frequency to Never, under Privacy & security > Diagnostics & feedback. Sets `HKCU\Software\Microsoft\Siuf\Rules\NumberOfSIUFInPeriod`, `HKCU\Software\Microsoft\Siuf\Rules\PeriodInNanoSeconds`.
- **Stop tracking which apps you open**: Turns off Let Windows improve Start and search results by tracking app launches, under Privacy & security > General. Start's Most used list empties and its switch greys out. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\Start_TrackProgs`.
- **Turn off Improve inking and typing**: Windows stops sending what you type and handwrite to Microsoft to improve recognition. The same as the switch under Privacy & security > Diagnostics & feedback. Sets `HKCU\Software\Microsoft\Input\TIPC\Enabled`.
- **Stop websites reading your language list**: Turns off Let websites show me locally relevant content by accessing my language list, under Privacy & security > General. Sets `HKCU\Control Panel\International\User Profile\HttpAcceptLanguageOptOut`.
- **Turn off the custom inking and typing dictionary**: Windows stops learning words from your typing, handwriting and contacts. The same as turning off Custom inking and typing dictionary, under Privacy & security > Inking & typing personalization. Sets `HKCU\Software\Microsoft\InputPersonalization\RestrictImplicitInkCollection`, `HKCU\Software\Microsoft\InputPersonalization\RestrictImplicitTextCollection`, `HKCU\Software\Microsoft\InputPersonalization\TrainedDataStore\HarvestContacts`.
- **Turn off online speech recognition**: Speech stays on the PC instead of going to Microsoft's online service. The same as turning off Online speech recognition, under Privacy & security > Speech. Sets `HKCU\Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy\HasAccepted`.

### No ads

Basic, plus Windows' suggestions and promotions: in Start, Settings, the lock screen, search, File Explorer, notifications, sharing and phone suggestions.

- **Turn off tips and promotions in Start**: Start stops recommending tips, shortcuts and new apps, and stops showing account notifications. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\Start_IrisRecommendations`, `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\Start_AccountNotifications`.
- **Turn off suggested content in Settings**: The same as turning off Show me suggested content in the Settings app, under Privacy & security > Recommendations & offers. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-338393Enabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-353694Enabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-353696Enabled`.
- **Turn off tips, welcome screens and setup reminders**: The same as turning off the three switches under System > Notifications > Additional settings: the welcome screen after updates, suggestions to finish setting up the PC, and tips. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-338389Enabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-310093Enabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement\ScoobeSystemSettingEnabled`.
- **Turn off tips on the lock screen**: Stops fun facts, tips and tricks on the lock screen. Windows shows them only when the lock screen is a picture or slideshow. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\RotatingLockScreenOverlayEnabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager\SubscribedContent-338387Enabled`.
- **Turn off OneDrive notices in File Explorer**: File Explorer stops showing notifications from sync providers such as OneDrive. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\ShowSyncProviderNotifications`.
- **Turn off search highlights**: Search stops showing daily highlights and trending content. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\SearchSettings\IsDynamicSearchBoxEnabled`.
- **Turn off Suggested notifications**: Stops notifications Windows sends to promote Microsoft apps and services. The same as turning off Suggested under System > Notifications. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested\Enabled`.
- **Turn off phone suggestions**: The same as turning off Show me suggestions for using my mobile device with Windows, under Bluetooth & devices > Mobile devices. Phone Link keeps working. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Mobility\OptedIn`.
- **Turn off suggested apps when sharing**: The same as turning off Show me suggested apps in share surfaces, under System > Share. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\CDP\EnablePromotionalAppsForShare`.

### No AI

Basic, plus Windows' AI features: Ask Copilot, Recall, the AI in Notepad and Paint, and Edge's AI model.

- **Remove Ask Copilot from right-click menus**: Hides the Ask Copilot entry the Copilot app adds to File Explorer's right-click menu. Copilot itself stays. Does nothing if the Copilot app isn't installed. Sets `HKCU\Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked\{CB3B0003-8088-4EDE-8769-8B354AB2FF8C}`.
- **Turn off Recall**: Recall stops saving snapshots of your screen, and the snapshots already saved are deleted. Only Copilot+ PCs have Recall. Sets `HKCU\Software\Policies\Microsoft\Windows\WindowsAI\DisableAIDataAnalysis`, `HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsAI\DisableAIDataAnalysis`. Fix needs admin.
- **Turn off AI in Notepad**: Removes Copilot, Rewrite, Summarize and the other AI features from Notepad. Sets `HKLM\SOFTWARE\Policies\WindowsNotepad\DisableAIFeatures`. Fix needs admin.
- **Turn off AI in Paint**: Turns off Cocreator, Image Creator and Generative fill, the AI features in Paint that Windows lets you turn off. Paint's Copilot button stays, and so do Remove background and Generative erase, which have no off switch. Sets `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint\DisableCocreator`, `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint\DisableImageCreator`, `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint\DisableGenerativeFill`. Fix needs admin.
- **Stop Edge downloading its AI model**: Microsoft Edge stops downloading the AI model it runs on the PC itself, and deletes it if it's already there, freeing disk space. Edge's other features stay. Sets `HKLM\SOFTWARE\Policies\Microsoft\Edge\GenAILocalFoundationalModelSettings`. Fix needs admin.

### Security

Basic, plus AutoRun off, Remote Assistance off and LLMNR off.

- **Turn off AutoRun**: Windows never runs the program a CD or DVD names in its autorun file when you insert it. Windows already ignores those files on USB drives. AutoPlay, which asks what to do with a new drive, stays as you set it. Sets `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer\NoAutorun`. Fix needs admin.
- **Turn off Remote Assistance**: Nobody can be invited to see or control this PC through Windows Remote Assistance. The same as unticking Allow Remote Assistance connections in System Properties. Quick Assist is separate and keeps working. Sets `HKLM\SYSTEM\CurrentControlSet\Control\Remote Assistance\fAllowToGetHelp`. Fix needs admin.
- **Turn off LLMNR name lookups**: Windows stops answering and asking for PC names on the local network through LLMNR, an old way of finding them that attackers on the same network can answer falsely to capture sign-in details. Microsoft is moving Windows to mDNS for this. Sets `HKLM\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient\EnableMulticast`. Fix needs admin.

### Gaming

Basic, which already keeps Game Bar recording off, plus mouse acceleration off and the Sticky, Filter and Toggle Keys shortcuts off, at your desktop and at sign-in, so a held or repeated key doesn't pop up a prompt mid-game.

- **Turn off mouse acceleration**: Turns off Enhance pointer precision, so the pointer moves the same distance however fast you move the mouse. Sets `HKCU\Control Panel\Mouse\MouseSpeed`, `HKCU\Control Panel\Mouse\MouseThreshold1`, `HKCU\Control Panel\Mouse\MouseThreshold2`.
- **Turn off the Sticky, Filter and Toggle Keys shortcuts**: Pressing Shift five times, holding Right Shift or holding Num Lock no longer pops up an accessibility prompt mid-game. The features themselves stay as you set them. Clears the shortcut bit (4) of `HKCU\Control Panel\Accessibility\StickyKeys\Flags`, `HKCU\Control Panel\Accessibility\Keyboard Response\Flags` and `HKCU\Control Panel\Accessibility\ToggleKeys\Flags`, leaving their other bits. Takes effect after you sign out and back in.
- **Turn off the Sticky, Filter and Toggle Keys shortcuts at sign-in**: The same shortcuts, turned off on the sign-in and lock screen, which has its own settings. Clears the same bit under `HKU\.DEFAULT\Control Panel\Accessibility`. Fix needs admin.

## Looking after them

On the Checks page, a check shows **ok**, **changed** when its setting differs from what it expects, or **can't check** when argus couldn't read it (for example, the startup entry or service no longer exists). Changed and can't check count as problems and show under **Needs attention**. Hover a check to see what it reads.

- **Accept** (under Needs attention) is for a setting you changed on purpose: the check then expects it as it is now. It's there for registry values, services, known folders and settings-file values; other checks have nothing to compare, so mute or remove those.
- **Edit** (on hover) changes a check's name, group, note and, for registry values, services, update sharing, folders, app settings and free space, what it expects; and its **Fix script**: PowerShell that runs when you press Fix, shown before it runs like every fix, with **Runs as admin**. Empty uses argus's own fix for that kind of check; `none` hides Fix. The check keeps its mutes and history.
- **Mute** keeps a check running but stops its notifications, and a muted check doesn't count as a problem on Home; **Unmute** undoes it.
- **Remove** (on hover) takes a check out after a confirm. Removed checks stay listed in their group, crossed out, with **Add back** and **Forget**.
- **Fix** changes the setting back, after showing the exact script. Checks are only read, never changed, unless you press Fix and confirm.

## Backups

Before a preset, a restore, an import, Accept, Edit or Remove changes your checks, argus copies `checks.toml` to `backups\checks-<date>-<time>.toml` in the data folder. **Settings → Backups → Restore** lists those copies by date with how many checks each has, and puts the one you pick back, again backing up the current file first. Presets are fixed sets built into argus; a backup is your own set as it was. **Settings → Backups → Clean up** lists every backup argus keeps (copies of your checks, tweak exports and the backups removals make for Put back) with its date and size; tick the ones you don't need, or use **Tick all but the newest 5 copies of your checks**, and they go to the Recycle Bin (Windows may ask you to confirm). A removal backup you clean up can't be put back any more.

## The checks.toml file

For what the app doesn't build, such as a Store-app pattern that matches several apps, a scheduled task check limited to one folder (`path`), a flag-bit check (`registry_bits_off`, which Watch and presets make for you), or `fix_admin` for argus's own fix, edit `checks.toml` in the data folder (`%LOCALAPPDATA%\argus`). After editing, open **Settings → Checks → Edit the file (advanced) → Reload**, or restart argus.

### Layout of a check

```toml
[[check]]
id = "hags"                                   # unique, used for mutes and history
name = "Hardware-accelerated GPU scheduling on"
group = "System"                              # checks with the same group are shown together
kind = "registry"                             # see the kinds below
path = 'HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers'
value = "HwSchMode"
expected = 2
note = "Shown when you hover the check."       # optional
```

Optional fields for any kind:

| field | meaning |
|---|---|
| `note` | Extra text shown when you hover the check. |
| `fix` | `"none"` hides the Fix button. Any other text is a PowerShell script to run instead of the default fix; it runs as administrator unless `fix_admin = false`. |
| `fix_admin` | `true` or `false`: overrides whether the fix runs as administrator. |

Use single quotes for paths (`'HKLM\SOFTWARE\...'`) so backslashes aren't treated as escapes.

### Kinds

| kind | fields | passes when | default Fix |
|---|---|---|---|
| `registry` | `path`, `value`, `expected` | the value equals `expected` (a number, text, or `true`/`false`) | sets the value, creating the key if needed (admin for `HKLM`, `HKU` and policies under `HKCU\Software\Policies`) |
| `registry_absent` | `path`, `value` | the value doesn't exist | deletes the value (admin for `HKLM`, `HKU` and policies under `HKCU\Software\Policies`) |
| `registry_bits_off` | `path`, `value`, `mask` | the number (DWORD or text) has every `mask` bit off; its other bits aren't looked at | clears those bits, keeping the rest (admin for `HKLM`, `HKU` and policies under `HKCU\Software\Policies`) |
| `startup_run` | `hive` (`HKCU`, `HKLM` or `HKLM32`), `value` | the Run-key entry exists and is turned off in Startup apps | turns it off the way Task Manager does; it stays installed |
| `startup_folder` | `scope` (`user` or `all`), `file` | the Startup-folder shortcut exists and is turned off | turns it off |
| `task_disabled` | `task` (`*` allowed), optionally `path`, the task's folder like `'\Acme\'` | a matching scheduled task exists and is disabled | disables the task without deleting it (admin) |
| `tasks_absent` | `task` (`*` allowed) | no scheduled task matches | none |
| `service` | `service`, `start` (`Automatic`, `Manual`, `Disabled`) | the service has that start type | sets the start type (admin); doesn't start or stop it |
| `delivery_optimization` | `expected` (for example `CdnOnly`) | Delivery Optimization is in that mode | opens its Settings page |
| `known_folder` | `value` (a User Shell Folders name such as `Personal`), `expected` (a path, `%VARIABLES%` allowed) | the folder points there | none |
| `json_flag` | `file`, `pointer` (a JSON pointer such as `/enabled/Peek`), `expected` | the value in the JSON file matches | none |
| `store_apps_absent` | `pattern` (regex on package names) | no installed Store app matches | removes matching apps for all accounts and from the defaults for new accounts (admin) |
| `programs_absent` | `pattern` (regex on installed program names) | no installed program matches | opens Settings → Installed apps |
| `process_absent` | `process` (name without `.exe`) | the process isn't running | closes it; doesn't uninstall it |
| `disk_free` | `drive` (for example `C:`), `min_gb` | the drive has at least that much free space | opens Settings → Storage |

If a `startup_run` or `startup_folder` entry is gone but an entry with the same name (ignoring case, spaces and `.lnk`) is in another place, the app moved it, as some updaters do. The check then reports on that entry, and its fix turns that one off.

A check shows **changed** when its setting differs from what you expect, and **can't check** when argus couldn't read it (for example, the startup entry or service no longer exists). Both count as problems; muted checks still run but never notify.

### Examples

```toml
[[check]]
id = "startup-steam"
name = "Steam does not start with Windows"
group = "Startup"
kind = "startup_run"
hive = "HKCU"
value = "Steam"

[[check]]
id = "onedrive-tasks"
name = "OneDrive scheduled tasks gone"
group = "OneDrive"
kind = "tasks_absent"
task = "OneDrive*"

[[check]]
id = "disk-c"
name = "Enough free space on C:"
group = "System"
kind = "disk_free"
drive = "C:"
min_gb = 50

[[check]]
id = "removed-programs"
name = "Removed programs stay removed"
group = "Removed apps"
kind = "programs_absent"
pattern = 'VirtualBox|Docker Desktop|^Copilot$'
```

### Watching for removed Store apps

Removing apps in Apps → Preinstalled apps, and Add check → Store app, keep this section up to date for you; edit it by hand only for a pattern of your own. The `[watch]` section tells argus which Store apps you removed on purpose. It reads Windows' app-install log and reports when Windows downloads, installs or adds one of them back for new accounts:

```toml
[watch]
removed_store_apps = 'MicrosoftTeams|Clipchamp|BingNews'
```

It's a regex on the package name, so a short part like `BingNews` matches any name that contains it. Apps argus removes itself are added as whole names, like `^Microsoft\.People$`, so they don't also match a longer name such as `Microsoft.PeopleExperienceHost`.
