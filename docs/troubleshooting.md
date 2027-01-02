# Troubleshooting

## A check says "can't check"

argus couldn't read what the check looks at. Usually the thing is gone: a startup entry, service or settings file was renamed or uninstalled. Hover the check to see what it reads, then **Edit** or **Remove** it in Checks, or mute it.

## Checks says "Your checks can't be read"

The checks file has a mistake, usually from editing it by hand. **Restore the last good copy** puts back the newest backup that reads correctly; **Start from** a preset replaces your checks with a ready-made set. Either way the unreadable file is kept in the backups folder. **Open the file** is there if you'd rather fix it yourself, then Settings → Checks → Edit the file (advanced) → Reload.

## A check keeps saying "changed" after I changed the setting on purpose

The check still expects the old value. Press **Accept** on it under **Needs attention** in Checks, and it expects the new value from then on. Checks that have no value to compare, such as a startup entry or a removed app, have no Accept: mute or remove them instead.

## "Tray app closed: no automatic checks"

The window works on its own, but checks on a timer, notifications, game warnings, Keep awake and the Copilot key all need the tray app. Start it from **Settings** (Start it, at the top), or turn on **Start with Windows** in **Settings → General**, or by running `argus.exe` with no arguments.

## Replacing argus.exe fails

Windows won't overwrite an exe that's running. Quit the tray app (right-click → **Quit (stop watching)**) and close the window first. **Update** in Settings handles this for you.

## No notifications while gaming

Windows holds notifications back while a full-screen game runs and shows them afterwards in the notification centre. Game warnings also play the system alert sound for that reason.

## A notification doesn't open argus

Clicking one runs the `argus:` link registered by the tray app when it starts. If argus was moved or renamed, start the tray app once from its new place to register the link again.

## System says "reading…" for a while

The Defender section asks PowerShell, which can take several seconds, longer the first time after sign-in. The other sections load on their own and don't wait for it.

## argus started fresh and my mutes and findings are gone

If `app-state.json` can't be read, argus moves it aside as `app-state.bad-<date>.json`, starts with a fresh one, and writes an ERROR line to the log. The old file is still in the data folder.

## Where to look

- **Log**, or `argus.log` in the data folder: everything argus noticed or did, with times.
- **`fixes\`**: each confirmed script, with its output in a `.log` next to it.
- `argus.exe --check` runs all checks once from a terminal and exits.
