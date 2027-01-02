# argus

A Windows tray app that tells you when Windows quietly undoes your settings or brings back apps you removed. Tweaks with exact undo, app cleanup, and a log of what your PC did. Read-only unless you confirm. Named after Argus, the hundred-eyed watchman of Greek myth.

![argus home](docs/images/overview.png)

Windows switches things back without telling you: a startup entry here, a reinstalled app there, an update policy reset. argus checks the settings you care about on a schedule and tells you, in one line, when something changes.

## What it does

- **Watches your settings:** registry values, startup apps, services, scheduled tasks, removed apps, disk space, where your folders are, update sharing, app settings files and more, each added and edited in the app. What you turn off or apply in argus is watched from then on. Ready-made sets: Basic, Privacy, No ads, No AI, Security and Gaming.
- **Reports what's new:** new startup apps, Store apps, drivers, services and scheduled tasks (with who signed them), and hardware errors Windows logs.
- **Reports what changed after each Windows update:** everything above that turned up between the install and the next restart, in one list.
- **Keeps an eye on the system:** Defender status and scans, the Windows Update pause, System Restore, gaming settings, drivers and hardware errors.
- **Activity:** when the PC started, slept, woke, shut down and was signed into over the last week, and, with admin, unlocks and failed sign-ins.
- **Startup apps, scheduled tasks and Windows features:** turn them on or off like Task Manager or Turn Windows features on or off, and get told if a startup app or task turns back on.
- **Tweaks:** Windows settings that make the PC lighter, safer or more private, each with the exact script first and Undo, plus settings other tuning tools often leave behind that are worth undoing.
- **Updates apps through winget** when you press Update.
- **Exports and imports your setup** as one file, for another PC or a reinstall.
- **Uninstalls programs cleanly:** runs the program's own uninstaller, then finds what it left behind (folders, firewall rules, tasks, services, startup entries, shortcuts), also for portable programs, with the Recycle Bin and restore.
- **Removes preinstalled apps:** Copilot, News, Clipchamp, Teams and the like in one go, then watches that they stay removed.
- **Repairs:** Windows' own files (DISM and SFC), a Windows Update reset when updates keep failing, a DNS switcher, and temporary files, crash dumps and error reports to the Recycle Bin.
- **Tells you about new versions** once per version, and **uninstalls itself** from Settings.
- **Extras:** Keep awake, game warnings for battery or VPN, the Copilot key as Right Ctrl, and four colour themes.

## Safe by design

Checking is read-only. argus changes nothing unless you press a button and confirm. Fixes show the exact script first, admin steps go through the Windows prompt, deletes go to the Recycle Bin, and updates install only when you click Update after the download's checksum is verified. No telemetry. Details: [docs/security.md](docs/security.md).

## Install

In PowerShell:

```powershell
irm https://raw.githubusercontent.com/Sriram-PR/argus/main/install.ps1 | iex
```

This downloads the latest release's `argus.exe`, installs it only if its SHA-256 matches the release's `argus.exe.sha256`, puts it in `%LOCALAPPDATA%\Programs\argus` for your account (no admin) and starts it. The script is [install.ps1](install.ps1) in this repository; read it first if you like.

Or by hand:

1. Download `argus.exe` from [Releases](https://github.com/Sriram-PR/argus/releases) and put it in a folder of your own.
2. Run it.

The first time, a welcome asks which checks to start with and whether argus starts with Windows. Then adjust the checks to your PC ([how](docs/checks.md)).

> argus isn't code-signed yet, so when you download it by hand Windows may show **"Windows protected your PC"** the first time you run it. Choose **More info → Run anyway**. To be sure the file is the real one first, compare its SHA-256 with the release's `argus.exe.sha256` ([how](docs/install.md#install)).

> The **Basic** checks are a small safe set for any PC. Settings → Checks → Start from a preset switches to another set (Privacy, No ads, No AI, Security or Gaming), backing up your current file first; see [Presets](docs/checks.md#presets).

Tested on Windows 11 Home 25H2. Other versions haven't been tried.

### Other languages

argus has been tested on English Windows only, and its window is in English. Most of what it reads is language-independent: registry values, services, event IDs and their data fields. A few findings are read from the text of Windows' own messages, which Windows writes in its display language. On Windows in another language these may be less accurate:

- a Store app that Windows reinstalled may be missed,
- the name of a graphics driver that stopped responding shows as *unknown*.

If your Windows is in another language, help is welcome: open an issue with the text of such an event from Event Viewer (Windows Logs > System, or Applications and Services Logs > Microsoft > Windows > AppXDeployment-Server for Store installs), and argus can learn to read it. Translations of argus's own window are welcome too.

## Docs

- [Installing, updating and removing](docs/install.md)
- [Using argus](docs/using-argus.md): every section, notifications and the tray
- [Checks](docs/checks.md): adding, editing and accepting checks, and the full `checks.toml` reference
- [Gaming, graphics, Keep awake and the Copilot key](docs/gaming-and-keyboard.md)
- [What argus reads, changes and sends](docs/security.md)
- [Troubleshooting](docs/troubleshooting.md)
- [Development](docs/development.md): building, layout, CI and releases

## Build

```
cargo build --release
```

Needs Rust with the MSVC toolchain. See [docs/development.md](docs/development.md).

## Disclaimer

argus is provided "as is", without warranty of any kind. You use it at your own risk. The authors and contributors aren't liable for any damage, data loss or other problem that comes from using it, including from fixes, tweaks, app removals, deletions or updates you confirm in it.

argus changes nothing until you confirm, and it shows each script first. Read it before you run it, and create a System Restore point or a backup first if you're unsure. This is a summary; sections 7 and 8 of the [Apache License 2.0](LICENSE) are what apply.

## License

Copyright 2026–2027 Sriram-PR. Licensed under the [Apache License 2.0](LICENSE). The bundled IBM Plex fonts are under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`). argus is built with about 160 open-source Rust libraries, all under permissive licences; the app lists the main ones under Settings → Credits & licences.
