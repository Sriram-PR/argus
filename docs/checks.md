# Checks

A check watches one setting and tells you when it stops being the way you set it. Everything below can be done in the app; `checks.toml`, where checks are stored, only needs opening for the few things the app doesn't build (see [The checks.toml file](#the-checkstoml-file)).

## Where checks come from

On first start argus sets up its bundled **Common** set: free space on C:, suggested apps, advertising ID, tailored experiences, update peer sharing and Game Bar recording. After that, checks come from:

- **Add check** on the Checks page: a service's start type, a registry value, a scheduled task that should stay off, free space on a drive, a program that should stay uninstalled, a process that shouldn't be running, or a Store app that should stay removed.
- **Watch** on a tweak (Tweaks, or Ads and suggestions and AI features on Apps), on a startup app you've turned off (Apps → Startup apps), or on a removed Store app (Apps → Preinstalled apps). Removing Store apps from Preinstalled apps also watches them.
- **Settings → Start from a preset**, which replaces all your checks with a ready-made set: **Common**, or **Author's setup** (the checks argus was built around, many of which only make sense on that PC).

## Looking after them

On the Checks page, a check shows **ok**, **changed** when its setting differs from what it expects, or **can't check** when argus couldn't read it (for example, the startup entry or service no longer exists). Changed and can't check count as problems and show under **Needs attention**. Hover a check to see what it reads.

- **Accept** (under Needs attention) is for a setting you changed on purpose: the check then expects it as it is now. It's there for registry values, services, known folders and settings-file values; other checks have nothing to compare, so mute or remove those.
- **Edit** (on hover) changes a check's name, group, note and what it expects. The check keeps its mutes and history.
- **Mute** keeps a check running but stops its notifications.
- **Remove** (on hover) takes a check out after a confirm. Removed checks stay listed in their group, crossed out, with **Add back** and **Forget**.
- **Fix** changes the setting back, after showing the exact script. Checks are only read, never changed, unless you press Fix and confirm.

## Backups

Before a preset, a restore, an import, Accept, Edit or Remove changes your checks, argus copies `checks.toml` to `backups\checks-<date>-<time>.toml` in the data folder. **Settings → Backups → Restore** lists those copies by date with how many checks each has, and puts the one you pick back, again backing up the current file first. Presets are fixed sets built into argus; a backup is your own set as it was. **Settings → Backups → Clean up** lists every backup argus keeps (copies of your checks, tweak exports and the backups removals make for Put back) with its date and size; tick the ones you don't need, or use **Tick all but the newest 5 copies of your checks**, and they go to the Recycle Bin (Windows may ask you to confirm). A removal backup you clean up can't be put back any more.

## The checks.toml file

For what the app doesn't build, such as a Store-app pattern that matches several apps, a check that no scheduled task matches a name, a value in an app's JSON settings file, a known folder, Delivery Optimization's mode or a custom Fix script, edit `checks.toml` in the data folder (`%LOCALAPPDATA%\argus`). After editing, open **Settings → Checks → Edit the file (advanced) → Reload**, or restart argus.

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
| `registry` | `path`, `value`, `expected` | the value equals `expected` (a number, text, or `true`/`false`) | sets the value, creating the key if needed (admin for `HKLM`) |
| `registry_absent` | `path`, `value` | the value doesn't exist | deletes the value (admin for `HKLM`) |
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
