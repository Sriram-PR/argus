# Installing, updating and removing argus

## Requirements

Windows 11 on x64. argus has only been tested on Windows 11 Home 25H2.

## Install

1. Download `argus.exe` from the [Releases](https://github.com/Sriram-PR/argus/releases) page.
2. Put it in a folder of your own, for example `%USERPROFILE%\Tools\argus`.
3. Run it. A small dot appears in the tray.
4. Click the dot to open the window, go to **Settings → Startup** and turn on **Start with Windows**.
5. Replace the bundled checks with your own: see [Writing checks](checks.md).

To check a download yourself, compare its SHA-256 with the `argus.exe.sha256` file on the same release:

```powershell
Get-FileHash .\argus.exe -Algorithm SHA256
```

## Data folder

Everything argus keeps is in `%USERPROFILE%\Tools\argus`, wherever the exe itself is:

| file | what it is |
|---|---|
| `checks.toml` | your checks |
| `app-state.json` | results, findings, mutes, ignored folders and settings |
| `argus.log` | what changed and when; trimmed to the last 2,000 lines |
| `fixes\` | every fix and maintenance script you confirmed, with its result |
| `icon.png` | the icon notifications use |
| `app-state.bad-*.json` | only if `app-state.json` couldn't be read: the unreadable copy, kept aside |
| `keytest.log` | only after running `argus.exe --keytest` |

## Updating

Once a day the tray app looks for a newer release, and **Settings → Updates → Check for updates** looks on demand. Only releases tagged `vX.Y.Z` that carry both `argus.exe` and `argus.exe.sha256` count. When one is found you get a notification; nothing installs until you press **Update…** and confirm.

The update downloads the new exe, refuses it if its SHA-256 doesn't match the published one, renames the running exe to `argus.old.exe`, puts the new one in its place and restarts argus. The old exe is deleted the next time argus starts. Your data folder isn't touched.

## Command line

```
argus.exe                 tray icon; runs the checks on a timer
argus.exe --window [tab]  open the window, optionally on overview, checks, findings,
                          maintenance, cleanup, log or settings
argus.exe --check         run all checks once and exit
argus.exe --keytest       log every key event for 20 seconds to keytest.log
```

## Removing argus

1. In **Settings → Startup**, turn off **Start with Windows**.
2. Right-click the tray dot and choose **Quit (stop watching)**.
3. Delete `argus.exe` and the `%USERPROFILE%\Tools\argus` folder.
4. Remove what argus registered for your account (all under `HKCU`, no admin needed):

```powershell
reg delete "HKCU\Software\Classes\argus" /f
reg delete "HKCU\Software\Classes\AppUserModelId\argus" /f
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v argus /f
```

The first is the `argus:` link notifications open, the second gives notifications their name and icon, and the third is the startup entry (already gone if you did step 1).

## Coming from Settings Watchdog

argus was called Settings Watchdog until December 2026. On its first start argus moves `checks.toml`, `app-state.json`, `fixes\` and the log (renamed `argus.log`) from `%USERPROFILE%\Tools\watchdog`, removes the old startup entry, link and notification name, and adds its own startup entry if the old one was there.
