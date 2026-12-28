# TODO

## Planned

- [ ] Warn a few days before the Windows Update pause ends, so updates don't start downloading unnoticed
- [ ] Register the app's own notification identity, so notifications show as "Watchdog" instead of "Windows PowerShell"
- [ ] Clicking a notification opens the window
- [ ] Replace the hourly PowerShell snapshot with native APIs: Task Scheduler COM, `PackageManager`, `EvtQuery`, Delivery Optimization
- [ ] Reload `checks.toml` automatically when it's saved
- [ ] Fixes for `known_folder`, `json_flag` and `tasks_absent` checks
- [ ] Unit tests for check evaluation and log parsing

## Ideas

- [ ] Install/update script: quit the running app, copy the new exe, restart it
- [ ] GitHub Actions build that attaches `watchdog.exe` to a release
- [ ] Generate a full third-party licence file (e.g. with cargo-about) to ship with release builds
- [ ] Per-check history: when it changed back, and how often

## Done

- [x] Tray app, checks from `checks.toml`, findings, log, confirm-first fixes (`db041ab`)
- [x] README (`4022063`)
