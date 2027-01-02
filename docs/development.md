# Development

## Building

Needs Rust with the MSVC toolchain, which needs Visual Studio Build Tools with the C++ workload.

```
cargo build --release      # target\release\argus.exe
cargo test
cargo clippy --all-targets
cargo fmt                  # format, with the settings in rustfmt.toml; CI fails on unformatted code
```

Quit the running argus before replacing its exe. The code only builds and runs on Windows; on Linux or macOS you can edit it, and CI builds and tests every push.

## Layout

| file | what it does |
|---|---|
| `src/main.rs` | command-line entry: tray, `--window`, `--check`, `--keytest` |
| `src/cpu.rs` | which physical core and Windows CPU numbers an APIC ID belongs to |
| `src/config.rs` | `checks.toml` format and the data folder |
| `src/checks.rs` | evaluating checks, the PowerShell snapshot, findings, the check run |
| `src/temp.rs` | temporary file sizes and the scripts that clean them |
| `src/time.rs` | moments in time and the local clock, on jiff |
| `src/state.rs` | `app-state.json`, settings, the log, cross-process locks |
| `src/tray.rs` | tray icon and menu, the timer, game detection |
| `src/ui.rs` | the window |
| `src/notify.rs` | notifications and the `argus:` link |
| `src/fix.rs` | default fixes, running confirmed scripts (as admin when needed) |
| `src/activity.rs` | reading starts, sleeps, wakes, shutdowns and sign-ins from the event logs |
| `src/apps.rs` | the list of preinstalled apps Apps can remove |
| `src/winget.rs` | reading winget's update list and the update script |
| `src/setup.rs` | export and import of checks, mutes and settings |
| `src/maint.rs` | Defender, Windows Update pause, drivers, hardware errors |
| `src/autoruns.rs` | new services and scheduled tasks, signature checks |
| `src/leftovers.rs` | the leftover folders scan, Recycle Bin delete and restore |
| `src/game.rs` | game warnings: battery and VPN |
| `src/awake.rs` | Keep awake |
| `src/keys.rs` | Copilot key remap and `--keytest` |
| `src/optimize.rs` | the Tweaks section's settings, their state, saved values and scripts |
| `src/startup.rs` | the Startup apps list and switching entries on or off |
| `src/gpu.rs` | Graphics per app: GPU choice by power source, or always discrete or integrated |
| `src/update.rs` | checking GitHub releases and installing an update |
| `src/uninstall.rs` | Uninstall argus: its registrations, then its data folder and exe to the Recycle Bin |
| `src/dns.rs` | the DNS switcher: adapters, providers, encrypted DNS |
| `src/features.rs` | Windows features: listing and switching them, risky and needed-by notes |
| `src/tasks.rs` | the Scheduled tasks list and switching tasks on or off |
| `src/harmful.rs` | Worth undoing: harmful leftovers from tuning tools and their fixes |
| `src/programs.rs` | Installed programs and running their uninstallers |
| `src/traces.rs` | what an uninstalled or portable program left behind, removal and Put back |
| `src/portable.rs` | finding portable programs from what Windows records about programs you ran |
| `checks.default.toml` | the Basic checks, which every preset starts from, copied to the data folder on first start |
| `build.rs` | the version, from the newest `vX.Y.Z` tag, and the exe's icon and version details from `assets/argus.ico` and `assets/argus.rc.in` |

Windows PowerShell 5.1 is started with `PSModulePath` cleared, because a value inherited from PowerShell 7 makes 5.1 load the wrong modules.

## Releasing

Tag the commit with a short description, and push the tag:

```
git tag -a v0.2.0 -m "What changed, in a line or two."
git push origin v0.2.0
```

The version comes from the tag, not `Cargo.toml` (which stays at `0.0.0`). `build.rs` reads the newest `vX.Y.Z` tag with `git describe`. A build from a later commit keeps that number and shows as `v0.2.0 (dev <commit>)` in Settings. A build without git history, such as a source download, shows `v0.0.0 (dev)`.

CI checks the tag is `vX.Y.Z` and sits on the commit being built, builds `argus.exe`, writes its SHA-256 to `argus.exe.sha256`, and publishes both as a GitHub release, with the tag's message as its description and a link to the changes since the previous release. Installed copies offer it as an update the next time they check.

## Repository rules

`main` and `v*` tags are protected: changes reach `main` through a pull request that passes CI and is approved by the code owner, and only the owner can push tags. The owner can bypass both.

## Conventions

- Commit messages are one line with a `feat:` or `fix:` prefix, one commit per change.
- Comments only where the code can't explain itself or to record a design decision.
- Planned work lives in [TODO.md](../TODO.md): add a `- [ ]` line under Planned or Ideas; when it ships, tick it, move it to Done and add the commit hash.

## CI

Every push and pull request checks formatting (`cargo fmt --check`), builds, lints (`clippy` with warnings as errors) and tests on Windows, with the Rust version pinned in `rust-toolchain.toml`. A second job runs `cargo-deny` (`deny.toml`): no crate with a known vulnerability, only the listed licences, and crates only from crates.io. It also runs zizmor on the workflow itself, for injection, broad permissions and unpinned actions. That second job also runs every Monday, so a vulnerability published against a crate already in use shows up between pushes. A `vX.Y.Z` tag also builds the release and publishes `argus.exe`, its SHA-256 and a signed build provenance attestation. Bump `rust-toolchain.toml` by hand to move to a newer Rust. Dependabot checks crates and GitHub Actions once a month (`.github/dependabot.yml`) and, when there are newer versions at least a week old, opens one grouped PR for each.

Formatting-only commits are listed in `.git-blame-ignore-revs`, so blame skips them; GitHub does this on its own, and locally `git config blame.ignoreRevsFile .git-blame-ignore-revs` does the same.
