use crate::checks::{encoded_command, expand_env, Task};
use regex::Regex;
use serde::Deserialize;

pub struct Item {
    pub key: String,
    pub label: String,
    pub exe: String,
    /// Microsoft's own tasks and services; skipped when Microsoft signed the program.
    pub windows_part: bool,
}

/// Per-user services get a random suffix (CDPUserSvc_1a2b3) that changes between sign-ins.
pub fn base_service_name(name: &str) -> String {
    Regex::new(r"_[0-9a-fA-F]{4,8}$").unwrap().replace(name, "").to_string()
}

pub fn program_path(cmd: &str) -> String {
    let cmd = expand_env(cmd.trim());
    let cmd = cmd.trim_start_matches(r"\??\");
    let path = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        let lower = cmd.to_ascii_lowercase();
        match [".exe", ".sys", ".dll"].iter().filter_map(|e| lower.find(e).map(|i| i + e.len())).min() {
            Some(end) => cmd[..end].to_string(),
            None => cmd.split(' ').next().unwrap_or("").to_string(),
        }
    };
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    if let Some(rest) = path.strip_prefix(r"\SystemRoot\").or_else(|| path.strip_prefix(r"\systemroot\")) {
        format!(r"{windir}\{rest}")
    } else if path.to_ascii_lowercase().starts_with(r"system32\") {
        format!(r"{windir}\{path}")
    } else {
        path
    }
}

fn under_windows(path: &str) -> bool {
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_ascii_lowercase();
    path.to_ascii_lowercase().starts_with(&format!("{windir}\\"))
}

pub fn services() -> Vec<Item> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let Ok(root) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ) else { return vec![] };
    let mut out = vec![];
    for name in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey_with_flags(&name, KEY_READ) else { continue };
        let Ok(image) = k.get_value::<String, _>("ImagePath") else { continue };
        let start = match k.get_value::<u32, _>("Start") {
            Ok(0 | 1) => "boot",
            Ok(2) => "automatic",
            Ok(3) => "manual",
            Ok(4) => "disabled",
            _ => "unknown start",
        };
        let base = base_service_name(&name);
        let exe = program_path(&image);
        out.push(Item { key: base.clone(), label: format!("New service: {base} ({start})"), windows_part: under_windows(&exe), exe });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out.dedup_by(|a, b| a.key == b.key);
    out
}

pub fn tasks(list: &[Task]) -> Vec<Item> {
    list.iter()
        // Windows creates these per account for its tips and notifications, with new names over time; they run no program.
        .filter(|t| !(t.path.to_ascii_lowercase().starts_with(r"\softlanding\") && program_path(&t.run).is_empty()))
        .map(|t| {
            let key = format!("{}{}", t.path, t.name);
            let exe = program_path(&t.run);
            let windows_part = t.path.starts_with(r"\Microsoft\") || under_windows(&exe);
            let state = if t.state.eq_ignore_ascii_case("disabled") { "disabled" } else { "enabled" };
            Item { label: format!("New scheduled task: {key} ({state})"), key, exe, windows_part }
        })
        .collect()
}

#[derive(Deserialize)]
struct Sig {
    path: String,
    status: String,
    signer: Option<String>,
}

/// Signer name per program path: Some(name), or None if unsigned, missing or not checkable.
pub fn signers(paths: &[String]) -> std::collections::HashMap<String, Option<String>> {
    let mut out = std::collections::HashMap::new();
    let list: Vec<&String> = paths.iter().filter(|p| !p.is_empty()).collect();
    if list.is_empty() {
        return out;
    }
    let quoted = list.iter().map(|p| format!("'{}'", p.replace('\'', "''"))).collect::<Vec<_>>().join(",");
    let script = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8\nConvertTo-Json -Compress -InputObject @(@({quoted}) | ForEach-Object {{\n  $p = $_\n  if (Test-Path -LiteralPath $p) {{\n    $s = Get-AuthenticodeSignature -LiteralPath $p\n    @{{ path = $p; status = \"$($s.Status)\"; signer = $(if ($s.SignerCertificate) {{ $s.SignerCertificate.GetNameInfo('SimpleName', $false) }} else {{ $null }}) }}\n  }} else {{ @{{ path = $p; status = 'Missing'; signer = $null }} }}\n}})"
    );
    let Ok(o) = crate::checks::powershell()
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded_command(&script)])
        .output()
    else {
        return out;
    };
    let text = String::from_utf8_lossy(&o.stdout);
    if let Ok(sigs) = serde_json::from_str::<Vec<Sig>>(text.trim().trim_start_matches('\u{feff}')) {
        for s in sigs {
            let signer = (s.status == "Valid").then_some(s.signer).flatten();
            out.insert(s.path, signer);
        }
    }
    out
}

/// Windows' own items signed by Microsoft are left out.
pub fn new_items(now: &[Item], known: &[String]) -> Vec<String> {
    let known: std::collections::HashSet<&String> = known.iter().collect();
    let fresh: Vec<&Item> = now.iter().filter(|i| !known.contains(&i.key)).collect();
    if fresh.is_empty() {
        return vec![];
    }
    let sigs = signers(&fresh.iter().map(|i| i.exe.clone()).collect::<Vec<_>>());
    let mut out = vec![];
    for i in fresh {
        let signer = sigs.get(&i.exe).cloned().flatten();
        if i.windows_part && signer.as_deref().is_some_and(|s| s.starts_with("Microsoft")) {
            continue;
        }
        let what = if i.exe.is_empty() { "no program (COM handler)".to_string() } else { i.exe.clone() };
        let sig = match (&signer, i.exe.is_empty()) {
            (_, true) => String::new(),
            (Some(s), _) => format!(", signed by {s}"),
            (None, _) => ", unsigned or not checkable".into(),
        };
        out.push(format!("{}, runs {what}{sig}", i.label));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_paths() {
        assert_eq!(program_path(r#""C:\Program Files\Foo\foo.exe" --bar"#), r"C:\Program Files\Foo\foo.exe");
        assert_eq!(program_path(r"C:\Tools\a b\x.exe -k"), r"C:\Tools\a b\x.exe");
        assert!(program_path(r"\SystemRoot\System32\drivers\x.sys").ends_with(r"\System32\drivers\x.sys"));
        assert!(program_path(r"System32\drivers\y.sys").to_ascii_lowercase().ends_with(r"\system32\drivers\y.sys"));
        assert_eq!(program_path(r"\??\C:\Foo\z.sys"), r"C:\Foo\z.sys");
        assert_eq!(program_path(""), "");
    }

    #[test]
    fn windows_tip_tasks_skipped_unless_they_run_a_program() {
        let t = |path: &str, run: &str| Task { path: path.into(), name: "T".into(), state: "Ready".into(), run: run.into() };
        let items = tasks(&[t(r"\SoftLanding\S-1-5-21-1\", ""), t(r"\SoftLanding\S-1-5-21-1\", r"C:\Users\x\evil.exe"), t(r"\", "")]);
        let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, [r"\SoftLanding\S-1-5-21-1\T", r"\T"]);
    }

    #[test]
    fn per_user_suffix_dropped() {
        assert_eq!(base_service_name("CDPUserSvc_1a2b3"), "CDPUserSvc");
        assert_eq!(base_service_name("Steam Client Service"), "Steam Client Service");
    }
}
