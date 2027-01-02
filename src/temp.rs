//! Temporary files Windows and apps leave behind, which Storage Sense would otherwise clear.

use std::path::PathBuf;

pub struct Sizes {
    pub user: u64,
    /// The part of `user` that cleaning would remove: items in the folder untouched for a day.
    pub user_cleanable: u64,
    /// None when the folder can't be read without admin.
    pub windows: Option<u64>,
    pub updates: Option<u64>,
    /// Crash dumps Windows saved for apps that crashed, newest first.
    pub dumps: Vec<Dump>,
    /// The copy of the previous Windows a feature update keeps for going back; None when there isn't one.
    pub windows_old: Option<u64>,
    /// Error reports Windows has already sent or queued, in its report folders.
    pub error_reports: u64,
    /// What a Windows Update reset set aside (argus's or Microsoft's manual steps), with their total size.
    pub update_leftovers: (Vec<PathBuf>, u64),
}

/// The folders and queue files a Windows Update reset renamed with .bak: `DataStore.bak…` and `Download.bak…` in
/// SoftwareDistribution, `catroot2.bak…` in System32 and `qmgr*.dat.bak…` in the download queue folder.
/// Only names that start that way are listed, so nothing Windows uses is.
pub fn update_leftovers() -> Vec<PathBuf> {
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    let places: [(PathBuf, &[&str]); 3] = [
        (windows_dir().join("SoftwareDistribution"), &["datastore.bak", "download.bak"]),
        (windows_dir().join("System32"), &["catroot2.bak"]),
        (PathBuf::from(pd).join(r"Microsoft\Network\Downloader"), &["qmgr"]),
    ];
    let mut found = vec![];
    for (dir, starts) in places {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            let qmgr = name.starts_with("qmgr") && name.contains(".dat.bak");
            if qmgr || starts.iter().any(|s| *s != "qmgr" && name.starts_with(s)) {
                found.push(e.path());
            }
        }
    }
    found.sort();
    found
}

/// Moves each to the Recycle Bin. They're in Windows' own folders, so this runs as admin.
pub fn update_leftovers_script(paths: &[PathBuf]) -> String {
    let list = paths.iter().map(|p| crate::fix::q(&p.display().to_string())).collect::<Vec<_>>().join(", ");
    format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic\n$moved = 0\nforeach ($p in @({list})) {{\n    if (Test-Path -LiteralPath $p -PathType Container) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin'); $moved++ }}\n    elseif (Test-Path -LiteralPath $p) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin'); $moved++ }}\n}}\nWrite-Output \"moved $moved to the Recycle Bin\""
    )
}

/// Where Windows Error Reporting keeps reports it has sent (ReportArchive) or is waiting to send (ReportQueue).
pub fn report_dirs() -> Vec<PathBuf> {
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    ["ReportArchive", "ReportQueue"].iter().map(|d| PathBuf::from(&pd).join(r"Microsoft\Windows\WER").join(d)).collect()
}

/// Moves each report folder to the Recycle Bin; reports Windows keeps for the system, which need admin, are left.
pub fn reports_script() -> String {
    let dirs = report_dirs().iter().map(|p| format!("'{}'", p.display().to_string().replace('\'', "''"))).collect::<Vec<_>>().join(", ");
    format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic\n$moved = 0; $left = 0\nforeach ($d in @({dirs})) {{\n    if (-not (Test-Path -LiteralPath $d)) {{ continue }}\n    foreach ($r in @(Get-ChildItem -LiteralPath $d -Directory -Force -ErrorAction SilentlyContinue)) {{\n        try {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($r.FullName, 'OnlyErrorDialogs', 'SendToRecycleBin'); $moved++ }} catch {{ $left++ }}\n    }}\n}}\nWrite-Output (\"moved $moved reports to the Recycle Bin\" + $(if ($left) {{ \"; $left belong to Windows and were left\" }} else {{ '' }}))"
    )
}

pub struct Dump {
    pub path: PathBuf,
    /// The app that crashed, from the file name, like `explorer.exe`.
    pub app: String,
    pub bytes: u64,
    pub modified: Option<std::time::SystemTime>,
}

/// Where Windows Error Reporting saves apps' crash dumps by default. Nothing argus reports comes from these:
/// its crash findings read the event log.
pub fn dumps_dir() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("CrashDumps")
}

/// Crash dumps are named like `app.exe.1234.dmp`, after the app and its process id.
fn dump_app(name: &str) -> String {
    let stem = name.strip_suffix(".dmp").unwrap_or(name);
    match stem.rsplit_once('.') {
        Some((app, pid)) if pid.chars().all(|c| c.is_ascii_digit()) => app.to_string(),
        _ => stem.to_string(),
    }
}

pub fn dumps() -> Vec<Dump> {
    let mut out: Vec<Dump> = std::fs::read_dir(dumps_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dmp")))
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            Some(Dump { app: dump_app(&e.file_name().to_string_lossy()), path: e.path(), bytes: md.len(), modified: md.modified().ok() })
        })
        .collect();
    out.sort_by_key(|d| std::cmp::Reverse(d.modified));
    out
}

/// Moves the crash dumps to the Recycle Bin, each by its own path, so one that's gone or in use doesn't stop the rest.
pub fn dumps_script(paths: &[PathBuf]) -> String {
    let list = paths.iter().map(|p| format!("'{}'", p.display().to_string().replace('\'', "''"))).collect::<Vec<_>>().join(", ");
    format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic\n$moved = 0\n$failed = @()\nforeach ($f in @({list})) {{\n    if (-not (Test-Path -LiteralPath $f)) {{ continue }}\n    try {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($f, 'OnlyErrorDialogs', 'SendToRecycleBin'); $moved++ }} catch {{ $failed += (Split-Path -Leaf $f) }}\n}}\nWrite-Output \"moved $moved to the Recycle Bin\"\nif ($failed) {{ throw ('not moved: ' + ($failed -join ', ')) }}"
    )
}

fn windows_dir() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

fn readable_size(dir: &std::path::Path) -> Option<u64> {
    std::fs::read_dir(dir).ok()?;
    Some(crate::leftovers::size_of(dir))
}

/// Whether anything inside `dir`, at any depth, changed since `cut`. A folder's own time only changes when
/// an item directly in it is added or removed, not when a file deeper down is written.
fn changed_inside(dir: &std::path::Path, cut: std::time::SystemTime) -> bool {
    use std::os::windows::fs::MetadataExt;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.modified().is_ok_and(|t| t >= cut) {
                return true;
            }
            if md.is_dir() && md.file_attributes() & 0x400 == 0 {
                stack.push(e.path());
            }
        }
    }
    false
}

/// What `clean` would remove from `dir`.
fn cleanable_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let cut = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    entries
        .flatten()
        .filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < cut) && !(e.path().is_dir() && changed_inside(&e.path(), cut)))
        .map(|e| if e.path().is_dir() { crate::leftovers::size_of(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) })
        .sum()
}

pub fn sizes() -> Sizes {
    let temp = std::env::temp_dir();
    Sizes {
        user: crate::leftovers::size_of(&temp),
        user_cleanable: cleanable_size(&temp),
        windows: readable_size(&windows_dir().join("Temp")),
        updates: readable_size(&windows_dir().join(r"SoftwareDistribution\Download")),
        dumps: dumps(),
        windows_old: windows_old(),
        error_reports: report_dirs().iter().map(|d| crate::leftovers::size_of(d)).sum(),
        update_leftovers: {
            let l = update_leftovers();
            let size = l.iter().map(|p| if p.is_dir() { crate::leftovers::size_of(p) } else { p.metadata().map(|m| m.len()).unwrap_or(0) }).sum();
            (l, size)
        },
    }
}

fn windows_old() -> Option<u64> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let dir = PathBuf::from(format!(r"{drive}\Windows.old"));
    dir.is_dir().then(|| crate::leftovers::size_of(&dir))
}

/// Deletes what's in the folders and hasn't changed for a day, so files an open app or a running
/// installer uses stay; a folder goes only if nothing inside it changed either. Locked files are skipped.
/// Prints how much was freed.
fn clean(folders: &str) -> String {
    format!(
        "$cut = (Get-Date).AddDays(-1)\n$freed = 0\nforeach ($f in @({folders})) {{\n    if (-not (Test-Path -LiteralPath $f)) {{ continue }}\n    Get-ChildItem -LiteralPath $f -Force -ErrorAction SilentlyContinue | Where-Object {{ $_.LastWriteTime -lt $cut -and -not ($_.PSIsContainer -and (Get-ChildItem -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue | Where-Object {{ $_.LastWriteTime -ge $cut }} | Select-Object -First 1)) }} | ForEach-Object {{\n        $size = if ($_.PSIsContainer) {{ (Get-ChildItem -LiteralPath $_.FullName -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum }} else {{ $_.Length }}\n        Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue\n        if (-not (Test-Path -LiteralPath $_.FullName)) {{ $freed += [int64]$size }}\n    }}\n}}\n'freed {{0:N0}} MB' -f ($freed / 1MB)"
    )
}

pub fn user_script() -> String {
    clean("$env:TEMP")
}

/// Windows' temp folder and Windows Update's downloads; Windows downloads an update again if it still
/// needs it. Windows Update is stopped while its folder is emptied. Needs admin.
pub fn system_script() -> String {
    let win = windows_dir().display().to_string().replace('\'', "''");
    format!(
        // Windows Update starts again whatever happens while its folder is emptied.
        "Stop-Service wuauserv -Force -ErrorAction SilentlyContinue\ntry {{\n{}\n}} finally {{\n    Start-Service wuauserv -ErrorAction SilentlyContinue\n}}",
        clean(&format!("'{win}\\Temp', '{win}\\SoftwareDistribution\\Download'"))
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn update_leftovers_script_only_recycles() {
        let s = super::update_leftovers_script(&[std::path::PathBuf::from(r"C:\Windows\System32\catroot2.bak-20270103-010203")]);
        assert!(s.contains("catroot2.bak-20270103-010203") && s.contains("SendToRecycleBin") && !s.contains("Remove-Item"), "{s}");
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", crate::fix::q(&s));
        assert!(crate::fix::run_wrapped(&check).starts_with("OK"));
    }

    fn q(p: &std::path::Path) -> String {
        format!("'{}'", p.display().to_string().replace('\'', "''"))
    }

    #[test]
    fn deletes_only_what_is_a_day_old() {
        // Characters a user folder name can have, and brackets, which -Path would read as a wildcard.
        let root = std::env::temp_dir().join(format!("argus-temp-test-{} O'Brien [ü 日本]", std::process::id()));
        let dir = root.join("target");
        std::fs::create_dir_all(dir.join("oldfolder")).unwrap();
        std::fs::create_dir_all(dir.join("busy").join("deep")).unwrap();
        std::fs::write(dir.join("old.tmp"), vec![0u8; 2048]).unwrap();
        std::fs::write(dir.join("old [x] it's.tmp"), b"0123456789").unwrap();
        std::fs::write(dir.join("oldfolder").join("x.tmp"), b"x").unwrap();
        std::fs::write(dir.join("new.tmp"), b"keep").unwrap();
        std::fs::write(root.join("outside.tmp"), b"not in the folder cleaned").unwrap();
        let live = dir.join("busy").join("deep").join("live.log");
        std::fs::write(&live, b"written now").unwrap();
        // Everything but new.tmp and live.log is aged; a file written inside an old folder leaves the folder's own time old.
        let aged = ["old.tmp", "old [x] it's.tmp", r"oldfolder\x.tmp", "oldfolder", r"busy\deep", "busy"].map(|p| dir.join(p));
        let age = aged.iter().chain([&root.join("outside.tmp")]).map(|p| format!("(Get-Item -LiteralPath {}).LastWriteTime = (Get-Date).AddDays(-2)", q(p))).collect::<Vec<_>>().join("\n");
        assert_eq!(crate::fix::run_wrapped(&age), "OK");
        assert_eq!(super::cleanable_size(&dir), 2048 + 10 + 1, "the size shown matches what cleaning removes");
        let text = crate::fix::run_wrapped(&super::clean(&q(&dir)));
        assert!(text.starts_with("OK\nfreed"), "{text}");
        assert!(!dir.join("old.tmp").exists() && !dir.join("old [x] it's.tmp").exists() && !dir.join("oldfolder").exists());
        assert!(dir.join("new.tmp").exists());
        assert!(live.exists(), "an old folder with something recent inside stays");
        assert!(root.join("outside.tmp").exists(), "nothing outside the folder is touched");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn crash_dumps_are_named_by_app_and_go_to_the_recycle_bin() {
        assert_eq!(super::dump_app("explorer.exe.12345.dmp"), "explorer.exe");
        assert_eq!(super::dump_app("Rainbow Six.exe.7.dmp"), "Rainbow Six.exe");
        assert_eq!(super::dump_app("odd.dmp"), "odd");
        let s = super::dumps_script(&[std::path::PathBuf::from(r"C:\x\it's.dmp")]);
        assert!(s.contains(r"foreach ($f in @('C:\x\it''s.dmp'))") && s.contains("'SendToRecycleBin'"), "{s}");
        // A dump already gone is skipped, not an error.
        assert_eq!(crate::fix::run_wrapped(&super::dumps_script(&[std::env::temp_dir().join("argus-no-such.dmp")])), "OK\nmoved 0 to the Recycle Bin");
        let _ = super::dumps();
    }

    #[test]
    fn error_reports_script_parses_and_names_both_folders() {
        let s = super::reports_script();
        assert!(s.contains(r"WER\ReportArchive") && s.contains(r"WER\ReportQueue") && s.contains("'SendToRecycleBin'"), "{s}");
        let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", crate::fix::q(&s));
        assert!(crate::fix::run_wrapped(&check).starts_with("OK"));
    }

    #[test]
    fn a_missing_folder_is_skipped() {
        let gone = std::env::temp_dir().join(format!("argus-temp-gone-{}", std::process::id()));
        assert_eq!(crate::fix::run_wrapped(&super::clean(&q(&gone))), "OK\nfreed 0 MB");
        assert_eq!(super::cleanable_size(&gone), 0);
    }

    #[test]
    fn scripts_clean_only_the_temp_folders() {
        assert!(super::user_script().contains("foreach ($f in @($env:TEMP))"));
        let win = super::windows_dir().display().to_string();
        let s = super::system_script();
        assert!(s.contains(&format!("foreach ($f in @('{win}\\Temp', '{win}\\SoftwareDistribution\\Download'))")), "{s}");
        assert!(
            s.starts_with("Stop-Service wuauserv") && s.contains("} finally {\n    Start-Service wuauserv -ErrorAction SilentlyContinue\n}"),
            "Windows Update is started again, whatever happens: {s}"
        );
    }
}
