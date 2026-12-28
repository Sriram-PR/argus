# argus

Named after Argus, the hundred-eyed watchman of Greek myth. A small Windows tray app that notices when Windows quietly undoes your settings or reinstalls apps you removed.

Windows Home gives you little control over updates, startup apps and bundled software. You turn something off, and a later update or updater turns it back on without telling you. This app checks those settings on a schedule and tells you when one changes back.

Checking is read-only. The app changes nothing unless you press **Fix…** and confirm.

**Tested on:** Windows 11 Home 25H2. Other versions haven't been tried.

> **This is set up for one specific PC.** The bundled checks reflect that machine's apps and choices: Samsung Magician, FxSound, a Linux dual boot, OneDrive removed, and so on. On another PC, many checks will show "can't check" or "changed", and the Fix buttons would apply settings you never chose. Before using it, replace the checks in `checks.toml` with your own (see [Check types](#check-types)). The app itself has nothing specific to that PC.

## What it does

- **Checks on a schedule.** Runs every check once an hour by default, plus on demand. The next check is always one interval after the latest one, including one you started. While a full-screen game is running, it postpones the check by 10 minutes at a time.
- **Tray icon status.** Grey means not checked yet, light means everything is as you set it, and orange means something changed back or there's something new to look at.
- **Notifications.** One line each, under the app's own name; clicking one opens the window on the matching tab. You get one when a check newly goes wrong, a daily reminder while it stays wrong, a warning 3 days before the Windows Update pause ends, and a monthly "still running" notice.
- **Findings.** It reports new startup apps, new Store apps, driver updates and new drivers, new services and scheduled tasks (with the program they run and who signed it; Windows' own, signed by Microsoft, are skipped), hardware errors Windows logs (WHEA), and removed Store apps that Windows downloaded, reinstalled or added to the default apps for new accounts. It reads the AppX deployment event log for these, so no admin rights are needed.
- **Overview.** The window opens on a short summary: checks, new findings, the update pause, Defender, hardware errors, Keep awake and leftover folders, each one click from its tab.
- **Window.** Shows the checks with what each one found, the findings, a filterable log, and settings. Muted checks still run but never notify.
- **Fix buttons.** They show the exact PowerShell that will run before you confirm. Admin fixes go through the normal Windows admin prompt. Every fix script you run is kept, with its result, in the `fixes` folder. Some fixes only open the right Settings page, such as uninstalling a program.
- **Maintenance tab.** Shows Defender's status (real-time protection, definition age, last quick and full scan, detections) with buttons for a quick scan, a full scan and a definitions update; these run as you, no admin prompt. Shows the Windows Update pause and install mode (read-only), with a link to Windows Update settings, the number of hardware errors in the last 30 days, and Game Mode, Game Bar recording and hardware-accelerated GPU scheduling, each with a button to its Settings page. Also lists the installed drivers that don't come from Microsoft.
- **Cleanup tab.** On request, scans for leftover folders: top-level folders in AppData, ProgramData, Program Files and your user folder's dot-folders that no installed program, driver, service, running app or PATH entry uses. Each can be opened, ignored, or moved to the Recycle Bin after a confirm. Ignored folders can be listed and unignored one by one, and folders deleted here can be restored from the Recycle Bin.
- **Keep awake.** From the tray menu or Settings: keep the PC awake until turned off or for 30 minutes to 4 hours, optionally with the screen on. It only asks Windows not to sleep; power settings aren't changed.
- **Game warnings.** When a full-screen game starts on battery or with a VPN connected (a connected network adapter whose name contains one of a few words you can edit, by default "vpn" or "wireguard"), it plays the system alert sound and shows a notification (Windows holds notifications back during games, the sound isn't). At most once every 30 minutes.
- **Updates.** Once a day, and when you press Check for updates in Settings, argus looks at this repo's GitHub releases. Only releases tagged `vX.Y.Z` that carry `argus.exe` and `argus.exe.sha256` count. A newer one shows a notification; nothing installs until you press Update, which downloads the exe, checks it against the published SHA-256, swaps it in and restarts argus. Tested with local files; not yet with a real GitHub release.
- **Copilot key as Right Ctrl.** Optional. On laptops where the Copilot key sends Win+Shift+F23, the tray app turns it into Right Ctrl while it's held.

## Check types

Checks are defined in `checks.toml`, so you can add or change them without rebuilding.

| kind | passes when |
|---|---|
| `registry` | a registry value equals the expected value |
| `registry_absent` | a registry value doesn't exist |
| `startup_run` | a Run-key startup entry exists and is disabled |
| `startup_folder` | a Startup-folder shortcut exists and is disabled |
| `task_disabled` | a scheduled task exists and is disabled |
| `tasks_absent` | no scheduled task matches the name |
| `service` | a service has the expected start type |
| `delivery_optimization` | Delivery Optimization is in the expected mode |
| `known_folder` | a user folder (Documents, Pictures…) points where expected |
| `json_flag` | a value in a JSON settings file matches |
| `store_apps_absent` | no installed Store app matches a regex |
| `programs_absent` | no installed program matches a regex |
| `process_absent` | a process isn't running |
| `disk_free` | a drive has at least `min_gb` GB free |

The bundled `checks.default.toml` has the checks for my own setup:
- Windows Update in notify-only mode, with driver updates blocked
- no silent "suggested" app installs, and Store auto-updates off
- OneDrive gone, with Documents and Pictures kept local
- selected startup apps and services kept off
- the dual-boot clock fix, and Fast Startup kept off
- at least 50 GB free on C:
- removed apps like Microsoft 365 Copilot and Teams kept removed

On first run it's copied to the data folder as `checks.toml`.

## Usage

```
argus.exe                tray icon; runs the checks on a timer
argus.exe --window [tab] open the window, optionally on checks, findings, maintenance, cleanup, log or settings
argus.exe --check        run all checks once and exit
argus.exe --keytest      log every key event for 20 seconds to keytest.log
```

To start it at sign-in, use the window's Settings tab (it adds an HKCU Run entry).

Data lives in `%USERPROFILE%\Tools\argus`:
- `checks.toml`: your checks
- `app-state.json`: results, findings, mutes and settings
- `argus.log`: changes, fixes and a daily summary
- `fixes\`: the fix and maintenance scripts you confirmed, with their results

## Releases

Pushing a tag `vX.Y.Z` that matches the version in `Cargo.toml` makes CI build `argus.exe`, write its SHA-256 to `argus.exe.sha256`, and publish both as a GitHub release. Other pushes are only built, linted and tested.

## Roadmap

Planned work lives in [TODO.md](TODO.md):

- **Planned**: things that will be built, roughly in order
- **Ideas**: things that might be built, not committed to
- **Done**: shipped items, with the commit that shipped them

To add an item, add a `- [ ]` line under Planned or Ideas. One line per item: say what it does and why, not how. When it ships, tick it (`- [x]`), move it to Done, and add the commit hash.

## Build

Requires Rust (MSVC toolchain, which needs Visual Studio Build Tools with the C++ workload).

```
cargo build --release
```

The binary is `target\release\argus.exe`. Quit the running app before replacing it.

## Credits

- **Typeface:** [IBM Plex](https://github.com/IBM/plex) Sans and Mono, © 2017 IBM Corp., under the SIL Open Font License 1.1. The font files and licence are in `assets/fonts`, and the app shows the licence in Settings > About.
- **Rust libraries:** eframe/egui, tray-icon, windows, windows-sys, serde, serde_json, toml, regex and chrono (MIT or Apache-2.0), and winreg (MIT). With their own dependencies, about 160 libraries are compiled in, all under permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, Unlicense). `cargo tree --target x86_64-pc-windows-msvc -e normal` lists them.

## License

Copyright 2026 Sriram-PR. Licensed under the [Apache License 2.0](LICENSE). The bundled IBM Plex fonts are under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`).
