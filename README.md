# argus

A small Windows tray app that notices when Windows quietly undoes your settings or brings back apps you removed. Named after Argus, the hundred-eyed watchman of Greek myth.

<img width="1049" height="847" alt="image" src="https://github.com/user-attachments/assets/3149f7dc-1808-49df-8b34-ec124cbd1a02" />

<img width="1042" height="842" alt="image" src="https://github.com/user-attachments/assets/7325a3d7-e52d-4377-9b72-83b84c18de44" />

Windows switches things back without telling you: a startup entry here, a reinstalled app there, an update policy reset. argus checks the settings you care about on a schedule and tells you, in one line, when something changes.

## What it does

- **Watches your settings:** registry values, startup apps, services, scheduled tasks, removed apps, disk space and more, each defined in `checks.toml`.
- **Reports what's new:** new startup apps, Store apps, drivers, services and scheduled tasks (with who signed them), and hardware errors Windows logs.
- **Keeps an eye on the system:** Defender status and scans, the Windows Update pause, gaming settings, drivers.
- **Finds leftovers:** folders left behind by apps you removed, with delete to the Recycle Bin and restore.
- **Extras:** Keep awake, game warnings for battery or VPN, and the Copilot key as Right Ctrl.

## Safe by design

Checking is read-only. argus changes nothing unless you press a button and confirm. Fixes show the exact script first, admin steps go through the Windows prompt, deletes go to the Recycle Bin, and updates install only when you click Update after the download's checksum is verified. No telemetry. Details: [docs/security.md](docs/security.md).

## Install

1. Download `argus.exe` from [Releases](https://github.com/Sriram-PR/argus/releases) and put it in a folder of your own.
2. Run it, click the tray dot, and turn on **Settings → Start with Windows**.
3. Replace the bundled checks with your own ([how](docs/checks.md)).

> The bundled checks are set up for the author's PC (Samsung Magician, FxSound, a Linux dual boot, OneDrive removed…). On another PC many will show "can't check" or "changed", and their Fix buttons would apply settings you never chose.

Tested on Windows 11 Home 25H2. Other versions haven't been tried.

## Docs

- [Installing, updating and removing](docs/install.md)
- [Using argus](docs/using-argus.md): every tab, notifications and the tray
- [Writing checks](docs/checks.md): the full `checks.toml` reference
- [Gaming, Keep awake and the Copilot key](docs/gaming-and-keyboard.md)
- [What argus reads, changes and sends](docs/security.md)
- [Troubleshooting](docs/troubleshooting.md)
- [Development](docs/development.md): building, layout, CI and releases

## Build

```
cargo build --release
```

Needs Rust with the MSVC toolchain. See [docs/development.md](docs/development.md).

## License

Copyright 2026 Sriram-PR. Licensed under the [Apache License 2.0](LICENSE). The bundled IBM Plex fonts are under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`). argus is built with about 160 open-source Rust libraries, all under permissive licences; the app lists the main ones under Settings → Credits & licences.
