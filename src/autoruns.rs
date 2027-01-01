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
        // The extension has to end the path, so a folder like `Acme.Systems` isn't taken for one.
        let ends = |i: usize| lower[i..].chars().next().is_none_or(|c| c.is_whitespace() || c == ',');
        match [".exe", ".sys", ".dll"].iter().filter_map(|e| lower.match_indices(e).map(|(i, _)| i + e.len()).find(|&i| ends(i))).min() {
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
    let list: Vec<&String> = paths.iter().filter(|p| !p.is_empty()).collect();
    if list.is_empty() {
        return std::collections::HashMap::new();
    }
    let quoted = list.iter().map(|p| format!("'{}'", p.replace('\'', "''"))).collect::<Vec<_>>().join(",");
    let script = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8\nConvertTo-Json -Compress -InputObject @(@({quoted}) | ForEach-Object {{\n  $p = $_\n  if (Test-Path -LiteralPath $p) {{\n    $s = Get-AuthenticodeSignature -LiteralPath $p\n    @{{ path = $p; status = \"$($s.Status)\"; signer = $(if ($s.SignerCertificate) {{ $s.SignerCertificate.GetNameInfo('SimpleName', $false) }} else {{ $null }}) }}\n  }} else {{ @{{ path = $p; status = 'Missing'; signer = $null }} }}\n}})"
    );
    let Ok(o) = crate::checks::powershell().args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded_command(&script)]).output() else {
        return std::collections::HashMap::new();
    };
    parse_signers(&String::from_utf8_lossy(&o.stdout))
}

/// Only a valid signature names a signer: a file changed after signing still carries its certificate.
fn parse_signers(text: &str) -> std::collections::HashMap<String, Option<String>> {
    let mut out = std::collections::HashMap::new();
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
    report(&fresh, &sigs)
}

fn report(fresh: &[&Item], sigs: &std::collections::HashMap<String, Option<String>>) -> Vec<String> {
    let mut out = vec![];
    for &i in fresh {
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
        assert_eq!(base_service_name("OneSyncSvc_3f9e0b"), "OneSyncSvc");
        assert_eq!(base_service_name("Steam Client Service"), "Steam Client Service");
        assert_eq!(base_service_name("Intel_Audio"), "Intel_Audio");
    }

    #[test]
    fn program_path_ends_at_the_extension() {
        assert_eq!(program_path(r"C:\Program Files\Acme.Systems\agent.exe /run"), r"C:\Program Files\Acme.Systems\agent.exe");
        assert_eq!(program_path(r"C:\Tools\my.dll.files\x.EXE -k"), r"C:\Tools\my.dll.files\x.EXE");
        assert!(program_path(r"%SystemRoot%\system32\svchost.exe -k netsvcs -p").to_ascii_lowercase().ends_with(r"\system32\svchost.exe"));
        assert!(!program_path(r"%SystemRoot%\system32\svchost.exe").starts_with('%'));
        assert_eq!(program_path(r"C:\Scripts\run.bat now"), r"C:\Scripts\run.bat");
        assert_eq!(program_path(r"C:\Apps\x.dll,Start"), r"C:\Apps\x.dll");
    }

    #[test]
    fn task_labels_and_windows_parts() {
        let t = |path: &str, run: &str, state: &str| Task { path: path.into(), name: "T".into(), state: state.into(), run: run.into() };
        let items = tasks(&[t(r"\Microsoft\Windows\X\", r"C:\Tools\x.exe", "Ready"), t(r"\", r"%SystemRoot%\System32\x.exe", "Disabled"), t(r"\", r"C:\WindowsTools\x.exe", "Running")]);
        assert_eq!(items.iter().map(|i| i.windows_part).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(items[0].label, r"New scheduled task: \Microsoft\Windows\X\T (enabled)");
        assert_eq!(items[1].label, r"New scheduled task: \T (disabled)");
    }

    fn item(key: &str, exe: &str, windows_part: bool) -> Item {
        Item { key: key.into(), label: format!("New service: {key} (manual)"), exe: exe.into(), windows_part }
    }

    #[test]
    fn report_skips_only_windows_parts_microsoft_signed() {
        let sigs: std::collections::HashMap<String, Option<String>> = [
            (r"C:\Windows\a.exe".to_string(), Some("Microsoft Windows".to_string())),
            (r"C:\Apps\b.exe".to_string(), Some("Microsoft Corporation".to_string())),
            (r"C:\Windows\c.exe".to_string(), None),
        ]
        .into();
        let (a, b, c, d) = (item("A", r"C:\Windows\a.exe", true), item("B", r"C:\Apps\b.exe", false), item("C", r"C:\Windows\c.exe", true), item("D", "", false));
        assert_eq!(
            report(&[&a, &b, &c, &d], &sigs),
            [
                r"New service: B (manual), runs C:\Apps\b.exe, signed by Microsoft Corporation",
                r"New service: C (manual), runs C:\Windows\c.exe, unsigned or not checkable",
                "New service: D (manual), runs no program (COM handler)",
            ]
        );
    }

    #[test]
    fn known_items_are_not_new() {
        let now = [item("A", "", false), item("B", "", false)];
        assert_eq!(new_items(&now, &["A".into(), "B".into()]), Vec::<String>::new());
        assert_eq!(new_items(&now, &["A".into()]), ["New service: B (manual), runs no program (COM handler)"]);
    }

    #[test]
    fn only_a_valid_signature_names_the_signer() {
        let m = parse_signers("\u{feff}[{\"path\":\"a\",\"status\":\"Valid\",\"signer\":\"Valve Corp.\"},{\"path\":\"b\",\"status\":\"HashMismatch\",\"signer\":\"Valve Corp.\"},{\"path\":\"c\",\"status\":\"Missing\",\"signer\":null}]");
        assert_eq!(m.get("a"), Some(&Some("Valve Corp.".to_string())));
        assert_eq!(m.get("b"), Some(&None));
        assert_eq!(m.get("c"), Some(&None));
        assert!(parse_signers("").is_empty());
    }

    #[test]
    fn signers_checks_files_through_powershell() {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let (cmd, missing) = (format!(r"{windir}\System32\cmd.exe"), r"C:\argus-no-such-dir\it's.exe".to_string());
        let m = signers(&[cmd.clone(), missing.clone(), String::new()]);
        assert!(m.get(&cmd).is_some_and(|s| s.as_deref().is_some_and(|s| s.starts_with("Microsoft"))), "{m:?}");
        assert_eq!(m.get(&missing), Some(&None), "a quote in the path survives");
        assert_eq!(m.len(), 2);
    }
}
