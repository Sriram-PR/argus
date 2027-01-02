# Writing checks

Checks live in `checks.toml` in the data folder (`%LOCALAPPDATA%\argus`). On first start argus copies its bundled **Common** set there: free space on C:, suggested apps, advertising ID, tailored experiences, update peer sharing and Game Bar recording.

**Settings → Start from a preset** replaces `checks.toml` with a ready-made set: **Common**, or **Author's setup** (the checks argus was built around, many of which only make sense on that PC). The current file is first copied to `backups\checks-<date>-<time>.toml` in the data folder.

**Settings → Backups → Restore** lists those copies by date with how many checks each has, and puts the one you pick back as `checks.toml`, again backing up the current file first. Presets are fixed sets built into argus; a backup is your own file as it was, edits included. Removing a check from Checks (**Remove**) also backs the file up first.

After editing, open **Settings → Your checks → Reload**, or restart argus. Checks are only read, never changed, unless you press a check's **Fix** button and confirm.

## Layout of a check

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

## Kinds

| kind | fields | passes when | default Fix |
|---|---|---|---|
| `registry` | `path`, `value`, `expected` | the value equals `expected` (a number, text, or `true`/`false`) | sets the value, creating the key if needed (admin for `HKLM`) |
| `registry_absent` | `path`, `value` | the value doesn't exist | deletes the value (admin for `HKLM`) |
| `startup_run` | `hive` (`HKCU`, `HKLM` or `HKLM32`), `value` | the Run-key entry exists and is turned off in Startup apps | turns it off the way Task Manager does; it stays installed |
| `startup_folder` | `scope` (`user` or `all`), `file` | the Startup-folder shortcut exists and is turned off | turns it off |
| `task_disabled` | `task` (`*` allowed) | a matching scheduled task exists and is disabled | disables the task without deleting it (admin) |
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

## Examples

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

## Watching for removed Store apps

The `[watch]` section tells argus which Store apps you removed on purpose. It reads Windows' app-install log and reports when Windows downloads, installs or adds one of them back for new accounts:

```toml
[watch]
removed_store_apps = 'MicrosoftTeams|Clipchamp|BingNews'
```

It's a regex on the package name, so a short part like `BingNews` matches any name that contains it. Apps argus removes itself are added as whole names, like `^Microsoft\.People$`, so they don't also match a longer name such as `Microsoft.PeopleExperienceHost`.

## When a setting changes on purpose

If you change a watched setting yourself, press **Accept** on it under **Needs attention** in Checks: the check then expects the setting as it is now (checks.toml is backed up first). Accept is there for registry values, services, known folders and settings-file values; for other checks, mute or remove them. Otherwise argus keeps reporting it as changed.
