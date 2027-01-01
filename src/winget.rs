use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// An app winget can update.
#[derive(Debug, Clone, PartialEq)]
pub struct Upgrade {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: String,
}

/// Apps with an update available. winget has no JSON output for this, so the table it prints is read
/// by the columns its header and dashed line set out; redirected, it doesn't shorten anything.
pub fn list() -> Result<Vec<Upgrade>, String> {
    let out = std::process::Command::new("winget").args(["upgrade", "--accept-source-agreements", "--disable-interactivity"]).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "winget isn't installed (it comes with App Installer from the Microsoft Store)".to_string()
        } else {
            format!("could not start winget: {e}")
        }
    })?;
    let text = String::from_utf8_lossy(&out.stdout);
    let found = parse(&text);
    if found.is_empty() && !text.contains("----") && !out.status.success() {
        let line = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("no output");
        return Err(format!("winget: {line}"));
    }
    Ok(found)
}

pub fn parse(text: &str) -> Vec<Upgrade> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
    let Some(dash) = lines.iter().position(|l| l.len() > 10 && l.chars().all(|c| c == '-')) else { return vec![] };
    let Some(header) = dash.checked_sub(1).map(|i| lines[i]) else { return vec![] };
    // The header can follow progress output on the same line.
    let header: Vec<char> = header.rsplit('\r').next().unwrap_or(header).chars().collect();
    let starts: Vec<usize> = (0..header.len()).filter(|&i| header[i] != ' ' && (i == 0 || header[i - 1] == ' ')).collect();
    if starts.len() < 4 {
        return vec![];
    }
    let mut out = vec![];
    for line in &lines[dash + 1..] {
        let chars: Vec<char> = line.chars().collect();
        if line.trim().is_empty() || chars.len() < starts[starts.len() - 1] {
            break;
        }
        let col = |n: usize| -> String {
            let a = starts[n].min(chars.len());
            let b = starts.get(n + 1).copied().unwrap_or(chars.len()).min(chars.len());
            chars[a..b].iter().collect::<String>().trim().to_string()
        };
        let u = Upgrade { name: col(0), id: col(1), version: col(2), available: col(3), source: if starts.len() > 4 { col(4) } else { String::new() } };
        if u.id.is_empty() || u.available.is_empty() {
            continue;
        }
        out.push(u);
    }
    out
}

/// Updates the apps one after another as you, so an installer that needs admin asks for it itself.
pub fn upgrade_script(ids: &[String]) -> String {
    let list = ids.iter().map(|i| format!("'{}'", i.replace('\'', "''"))).collect::<Vec<_>>().join(", ");
    format!(
        "foreach ($id in @({list})) {{\n    winget upgrade --id $id --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null\n    if ($LASTEXITCODE -eq 0) {{ \"updated $id\" }} else {{ \"could not update $id (winget exit code $LASTEXITCODE)\" }}\n}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_table() {
        let text = "Name                         Id                     Version    Available  Source\r\n\
---------------------------------------------------------------------------------\r\n\
Git                          Git.Git                2.50.0     2.56.1.2   winget\r\n\
Zoom Workplace               Zoom.Zoom.EXE          6.7.2 (26) 7.3.0 (55) winget\r\n\
CrystalDiskInfo 9.7.2        XP8K4RGX25G3GM         9.7.2      9.9.6      msstore\r\n\
3 upgrades available.\r\n";
        let found = parse(text);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0], Upgrade { name: "Git".into(), id: "Git.Git".into(), version: "2.50.0".into(), available: "2.56.1.2".into(), source: "winget".into() });
        assert_eq!(found[1].version, "6.7.2 (26)");
        assert_eq!(found[2].source, "msstore");
        assert!(parse("No installed package found matching input criteria.").is_empty());
    }
}
