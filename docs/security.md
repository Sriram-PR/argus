# What argus reads, changes and sends

## Reading

Checking is read-only. On each run argus reads:

- registry values named in your checks, startup entries and their on/off state, installed programs, services and driver versions, all from the registry;
- scheduled tasks, installed Store apps, running processes, the Delivery Optimization mode, and new entries in two Windows event logs (Store app installs, and hardware errors from WHEA-Logger), through one hidden PowerShell call;
- the signature of any new service's or scheduled task's program (only when there's something new).

The System section also reads Defender's status and detection count, and lists leftover folders and adds up their sizes. None of this needs admin rights.

Activity reads start, shutdown, sleep, wake and sign-in events from the System log when you open it, which needs no admin. Its **Show** for unlocks and failed sign-ins reads the Security log as admin, after a confirm; it only reads, and what it finds stays in the window until you close it.

## Changing

argus only changes something when you ask it to:

| action | how | admin |
|---|---|---|
| **Fix** on a check | runs the PowerShell shown in the confirm dialog | when the setting needs it: under `HKLM`, or a policy under `HKCU\Software\Policies` |
| Quick scan, full scan, update definitions | Defender's own commands | no |
| Pause 35 days (Windows Update) | writes the six Windows Update pause values under `HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings` | yes |
| **Delete** in System | moves the folder to the Recycle Bin | for folders outside your user folder |
| **Restore** in System | asks the Recycle Bin to put the folder back | as for Delete |
| **Update** | downloads, verifies and swaps the exe | no |
| **Apply** / **Undo** in Tweaks | sets the registry values shown in the confirm dialog; Undo restores the values saved before the first change | for settings under `HKLM` |
| **Turn off** / **Turn on** in Startup apps | sets the entry's on/off value under `StartupApproved`, as Task Manager does | for entries for all users |
| Apps in **Graphics per app** | sets each app's GPU choice under `HKCU`, again whenever the power source changes | no |
| **Turn off** / **Turn on** in Scheduled tasks | enables or disables the task; nothing is deleted | yes |
| **Turn on** / **Turn off** in Windows features | `Enable-` or `Disable-WindowsOptionalFeature`; nothing is removed | yes |
| **Remove N** in Preinstalled apps | removes the Store apps for all accounts and from the default set for new accounts | yes |
| **Uninstall** in Installed programs | runs the program's own uninstaller | for programs installed for every account |
| **Remove N** after an uninstall or for a portable program | folders and shortcuts to the Recycle Bin; firewall rules, tasks, services and Run entries saved to `removed\` first, with Put back and `restore.ps1` | when any of it needs it |
| **Use** in DNS | sets the adapter's DNS servers (and encrypted DNS where chosen) | yes |
| **Repair** (Windows files) | runs DISM `/RestoreHealth` then `sfc /scannow` | yes |
| **Reset** (Windows Update) | stops BITS, Windows Update and Cryptographic Services, renames their folders with a dated `.bak`, starts them again | yes |
| **Clean** and **Move to Recycle Bin** in Temporary files | deletes temp files unchanged for a day; error reports, crash dumps and old Windows Update folders go to the Recycle Bin | for Windows' own folders |
| **Uninstall…** in Settings | removes argus's own `HKCU` keys and Start menu shortcut, then moves its data folder and exe to the Recycle Bin | no |

Admin steps go through the normal Windows admin prompt; argus never stores or asks for a password. Every script you confirm is saved with its result in the `fixes` folder, and each run is written to the log.

On its own account, argus also writes a few keys under `HKCU` (its startup entry, its notification name and icon, and the `argus:` link notifications open; see [Installing](install.md#removing-argus)), and the files in its data folder.

## Network

argus has no telemetry or analytics. The only network use is:

- **checking for updates:** once a day, and when you press Check in Settings → Updates, it asks GitHub's public API for this repository's releases;
- **updating:** when you press Update, it downloads `argus.exe` and `argus.exe.sha256` from that release.

Some actions you press use Windows' own tools, which go online themselves: **Update** in App updates runs winget, **Repair** (Windows files) has DISM fetch files from Windows Update, Defender's **Update definitions** downloads signatures, and **Open in Store** opens the Microsoft Store. argus itself sends nothing in these.

## Updates

A release only counts if it's tagged `vX.Y.Z` and has both files. The downloaded exe must match the published SHA-256, or nothing is changed. Releases are built by this repository's CI from a tag, and only the repository owner can create `v*` tags.

Since v0.1.6 each release also has a signed build provenance attestation, listed under the repository's [Attestations](https://github.com/Sriram-PR/argus/attestations): it records that the exe with that SHA-256 was built by this repository's CI from that tag.

The checksum protects against a broken or altered download, not against a compromised GitHub account. The exe isn't code-signed, so Windows SmartScreen may warn the first time you run a new copy.

## Keyboard

With **Copilot key as Right Ctrl** on, the tray app installs a low-level keyboard hook. It acts only on F23, and on the Win and Shift the Copilot key sends, and passes every other key through untouched. Nothing is recorded. The only thing that writes keys anywhere is `argus.exe --keytest`, which you run yourself, and it stops after 20 seconds.
