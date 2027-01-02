# Installing, updating and removing argus

## Requirements

Windows 11 on x64. argus has only been tested on Windows 11 Home 25H2.

## Install

### With one command

In PowerShell (no admin needed):

```powershell
irm https://raw.githubusercontent.com/Sriram-PR/argus/main/install.ps1 | iex
```

The script ([install.ps1](../install.ps1)) looks up the latest release on GitHub, downloads `argus.exe` and `argus.exe.sha256`, and refuses the exe unless its SHA-256 matches. It then puts it in `%LOCALAPPDATA%\Programs\argus` (or the folder in the `ARGUS_INSTALL_DIR` environment variable, if set) and starts it, which opens the welcome. If argus is already running, the script stops without changing anything: argus updates itself (see [Updating](#updating)), and to reinstall, quit it from its tray icon first. Files downloaded this way don't get the "Windows protected your PC" prompt.

### By hand

1. Download `argus.exe` from the [Releases](https://github.com/Sriram-PR/argus/releases) page.
2. Put it in a folder of your own.
3. Run it. A small dot appears in the tray, and the first time the window opens with a welcome: pick the checks to start with (**Basic**, **Privacy**, **No ads**, **No AI**, **Security** or **Gaming**), and whether argus starts with Windows, appears in Start and Windows search, and shows notifications (all three on at first). It also says that argus comes without warranty and that you use it at your own risk. **Start** runs the first check.
4. Adjust the checks to your PC later if you like: see [Checks](checks.md).

argus isn't code-signed yet, so the first time you run it Windows may show **"Windows protected your PC"** (SmartScreen). Choose **More info**, then **Run anyway**. Check the download first if you want to be sure it's the real one.

To check a download yourself, compare its SHA-256 with the `argus.exe.sha256` file on the same release:

```powershell
Get-FileHash .\argus.exe -Algorithm SHA256
```

## Data folder

Everything argus keeps is in `%LOCALAPPDATA%\argus` (`C:\Users\<you>\AppData\Local\argus`), wherever the exe itself is. Earlier versions used `%USERPROFILE%\Tools\argus`; on first start a newer version moves everything from there except exe files, and the log notes the move.

| file | what it is |
|---|---|
| `checks.toml` | your checks |
| `app-state.json` | results, findings, mutes, ignored folders and settings |
| `argus.log` | what changed and when; trimmed to the last 2,000 lines |
| `fixes\` | every fix and maintenance script you confirmed, with its result |
| `icon.png` | the icon notifications use |
| `backups\` | your previous `checks.toml`, each time a preset, a restore, an import, Accept, Edit or removing a check changed it |
| `tweak-backups\` | only after **Export** in Settings → Tweak backups: `values.reg` and `restore.ps1` with the values you had before argus changed each tweak |
| `removed\` | only after removing what a program left behind: its backup and `restore.ps1` |
| `app-state.bad-*.json` | only if `app-state.json` couldn't be read: the unreadable copy, kept aside |
| `keytest.log` | only after running `argus.exe --keytest` |

Settings → Backups → Clean up moves old backups from `backups\`, `tweak-backups\` and `removed\` to the Recycle Bin.

## Updating

Once a day the tray app looks for a newer release, and **Check** on the **Settings → Updates** line looks on demand. Only releases tagged `vX.Y.Z` that carry both `argus.exe` and `argus.exe.sha256` count. When one is found you get one notification for that version (the daily look waits while a full-screen app or game is running), and the window shows *argus X is available* at the top with **See update** and **Not now**, which hides it until the next version. Nothing installs until you press **Update** and confirm.

The update downloads the new exe, refuses it if its SHA-256 doesn't match the published one, renames the running exe to `argus.old.exe`, puts the new one in its place, restarts argus and reopens the window on Settings. The old exe is deleted the next time argus starts. Your data folder isn't touched.

## Command line

```
argus.exe                     tray icon; runs the checks on a timer
argus.exe --window [section]  open the window, optionally on checks, findings, apps,
                              system, activity, tweaks, log or settings (Home otherwise)
argus.exe --check             run all checks once and exit
argus.exe --keytest           log every key event for 20 seconds to keytest.log
```

## Removing argus

**Settings → Updates → Uninstall…** does all of this for you after a confirm: it removes the startup entry, the Start menu shortcut and the notification and link registration, closes argus, and moves its data folder and the exe to the Recycle Bin. What argus changed in Windows (tweaks, removed apps, startup apps and tasks turned off) stays. To do it by hand instead:

1. In **Settings → General**, turn off **Start with Windows** and **Show in Start menu**.
2. Right-click the tray icon and choose **Quit (stop watching)**.
3. Delete `argus.exe` and the `%LOCALAPPDATA%\argus` folder.
4. Remove what argus registered for your account (all under `HKCU`, no admin needed):

```powershell
reg delete "HKCU\Software\Classes\argus" /f
reg delete "HKCU\Software\Classes\AppUserModelId\argus" /f
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v argus /f
```

The first is the `argus:` link notifications open, the second gives notifications their name and icon, and the third is the startup entry (already gone if you did step 1).
