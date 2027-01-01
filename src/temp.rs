//! Temporary files Windows and apps leave behind, which Storage Sense would otherwise clear.

use std::path::PathBuf;

pub struct Sizes {
    pub user: u64,
    /// The part of `user` that cleaning would remove: items in the folder untouched for a day.
    pub user_cleanable: u64,
    /// None when the folder can't be read without admin.
    pub windows: Option<u64>,
    pub updates: Option<u64>,
}

fn windows_dir() -> PathBuf {
    PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

fn readable_size(dir: &std::path::Path) -> Option<u64> {
    std::fs::read_dir(dir).ok()?;
    Some(crate::leftovers::size_of(dir))
}

/// What `clean` would remove from `dir`: its top-level items whose last change is over a day old.
fn cleanable_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let cut = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 60 * 60);
    entries
        .flatten()
        .filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < cut))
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
    }
}

/// Deletes what's in the folders and hasn't changed for a day, so files an open app or a running
/// installer uses stay; locked files are skipped. Prints how much was freed.
fn clean(folders: &str) -> String {
    format!(
        "$cut = (Get-Date).AddDays(-1)\n$freed = 0\nforeach ($f in @({folders})) {{\n    if (-not (Test-Path -LiteralPath $f)) {{ continue }}\n    Get-ChildItem -LiteralPath $f -Force -ErrorAction SilentlyContinue | Where-Object {{ $_.LastWriteTime -lt $cut }} | ForEach-Object {{\n        $size = if ($_.PSIsContainer) {{ (Get-ChildItem -LiteralPath $_.FullName -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum }} else {{ $_.Length }}\n        Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue\n        if (-not (Test-Path -LiteralPath $_.FullName)) {{ $freed += [int64]$size }}\n    }}\n}}\n'freed {{0:N0}} MB' -f ($freed / 1MB)"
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
        "Stop-Service wuauserv -Force -ErrorAction SilentlyContinue\n{}\nStart-Service wuauserv -ErrorAction SilentlyContinue",
        clean(&format!("'{win}\\Temp', '{win}\\SoftwareDistribution\\Download'"))
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn deletes_only_what_is_a_day_old() {
        let dir = std::env::temp_dir().join(format!("argus-temp-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("oldfolder")).unwrap();
        std::fs::write(dir.join("old.tmp"), vec![0u8; 2048]).unwrap();
        std::fs::write(dir.join("oldfolder").join("x.tmp"), b"x").unwrap();
        std::fs::write(dir.join("new.tmp"), b"keep").unwrap();
        let d = dir.display().to_string();
        let age = format!("(Get-Item -LiteralPath '{d}\\old.tmp').LastWriteTime = (Get-Date).AddDays(-2); (Get-Item -LiteralPath '{d}\\oldfolder').LastWriteTime = (Get-Date).AddDays(-2)");
        let script = format!("{age}\n{}", super::clean(&format!("'{d}'")));
        let out = crate::checks::powershell().args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.trim().starts_with("freed"), "{text}");
        assert!(!dir.join("old.tmp").exists() && !dir.join("oldfolder").exists());
        assert!(dir.join("new.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
