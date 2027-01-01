use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
        "$failed = @()\nforeach ($id in @({list})) {{\n    winget upgrade --id $id --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null\n    if ($LASTEXITCODE -eq 0) {{ \"updated $id\" }} else {{ \"could not update $id (winget exit code $LASTEXITCODE)\"; $failed += $id }}\n}}\n$global:LASTEXITCODE = 0\nif ($failed) {{ throw \"could not update $($failed -join ', ')\" }}"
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
        assert_eq!(found[1].available, "7.3.0 (55)");
        assert_eq!(found[2].name, "CrystalDiskInfo 9.7.2");
        assert_eq!(found[2].source, "msstore");
    }

    #[test]
    fn no_table_means_nothing_to_update() {
        assert!(parse("").is_empty());
        assert!(parse("No installed package found matching input criteria.").is_empty());
        assert!(parse("-------------------------\r\nGit Git.Git 1 2 winget").is_empty(), "no header line");
        assert!(parse("Name Id Version\r\n-----------------\r\nGit Git.Git 1\r\n").is_empty(), "too few columns");
    }

    #[test]
    fn columns_count_characters_not_bytes() {
        // Names winget shortened end in "…", and names can have accents: each is one column wide.
        let text = "Name                 Id                Version Available Source\n\
-------------------------------------------------------------\n\
Microsoft Visual C…  Microsoft.VCRedi… 14.38   14.44     winget\n\
Café Müller Tool     Cafe.Muller       1.0     1.1       winget\n";
        let found = parse(text);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].name.as_str(), found[0].id.as_str(), found[0].version.as_str()), ("Microsoft Visual C…", "Microsoft.VCRedi…", "14.38"));
        assert_eq!((found[1].name.as_str(), found[1].id.as_str(), found[1].available.as_str(), found[1].source.as_str()), ("Café Müller Tool", "Cafe.Muller", "1.1", "winget"));
    }

    #[test]
    fn header_after_progress_output() {
        // The spinner winget draws before the table ends in a carriage return on the header's line.
        let text = "   - \r   \\ \rName   Id      Version Available Source\r\n--------------------------------------\r\nGit    Git.Git 2.50.0  2.56.1    winget\r\n";
        let found = parse(text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].id.as_str(), found[0].available.as_str()), ("Git.Git", "2.56.1"));
    }

    #[test]
    fn stops_at_the_end_of_the_first_table() {
        // The second table lists apps that need --id to update; only the first is read.
        let text = "Name   Id      Version Available Source\n\
--------------------------------------\n\
Git    Git.Git 2.50.0  2.56.1    winget\n\
1 upgrades available.\n\
\n\
The following packages have an upgrade available, but require explicit targeting for upgrade:\n\
Name   Id      Version Available Source\n\
--------------------------------------\n\
Tool   Tool.X  1.0     2.0       winget\n";
        let ids: Vec<String> = parse(text).into_iter().map(|u| u.id).collect();
        assert_eq!(ids, ["Git.Git"]);
    }

    #[test]
    fn rows_without_an_available_version_are_skipped() {
        let text = "Name   Id      Version Available Source\n\
--------------------------------------\n\
Odd    Odd.App 1.0               winget\n\
Git    Git.Git 2.50.0  2.56.1    winget\n";
        let ids: Vec<String> = parse(text).into_iter().map(|u| u.id).collect();
        assert_eq!(ids, ["Git.Git"]);
    }

    #[test]
    fn upgrade_script_quotes_ids() {
        let script = upgrade_script(&["Git.Git".into(), "Odd'Id".into()]);
        assert!(script.contains("foreach ($id in @('Git.Git', 'Odd''Id'))"), "{script}");
        assert!(script.contains("if ($failed) { throw"), "one failed app fails the whole run: {script}");
        assert!(crate::maint::ps_syntax_errors(&script).is_empty());
    }
}
