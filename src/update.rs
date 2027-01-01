use serde::Deserialize;

pub const CURRENT: &str = env!("ARGUS_VERSION");
pub const BUILD: &str = env!("ARGUS_BUILD");

#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    pub exe_url: String,
    pub sha_url: String,
    pub page: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

/// Only tags of the form vX.Y.Z count as releases.
pub fn parse_tag(tag: &str) -> Option<(u64, u64, u64)> {
    let rest = tag.strip_prefix('v')?;
    let mut parts = rest.split('.');
    let n = |p: Option<&str>| p.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))?.parse().ok();
    let v = (n(parts.next())?, n(parts.next())?, n(parts.next())?);
    parts.next().is_none().then_some(v)
}

fn current() -> (u64, u64, u64) {
    parse_tag(&format!("v{CURRENT}")).unwrap_or((0, 0, 0))
}

fn api_url() -> String {
    let repo = env!("CARGO_PKG_REPOSITORY").trim_end_matches('/');
    format!("{}/releases?per_page=30", repo.replace("https://github.com/", "https://api.github.com/repos/"))
}

/// The newest release above this version that has both files, or None when up to date.
pub fn check() -> Result<Option<Release>, String> {
    let script = format!(
        r#"[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
try {{
    $r = Invoke-RestMethod -UseBasicParsing -Headers @{{ 'User-Agent' = 'argus' }} -Uri '{}'
    ConvertTo-Json -Depth 5 -Compress -InputObject @($r)
}} catch {{
    $msg = $_.Exception.Message
    $resp = $_.Exception.Response
    if ($resp -and $resp.Headers['X-RateLimit-Remaining'] -eq '0') {{
        $at = [DateTimeOffset]::FromUnixTimeSeconds([long]$resp.Headers['X-RateLimit-Reset']).LocalDateTime.ToString('HH:mm')
        $msg = "GitHub allows 60 checks an hour from one network and they're used up. Try again after $at."
    }}
    ConvertTo-Json -Compress @{{ error = $msg }}
}}"#,
        api_url()
    );
    match crate::maint::powershell_json(&script, std::time::Duration::from_secs(60))? {
        Answer::Releases(list) => Ok(newest(list, current())),
        Answer::Failed { error } => Err(error),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Releases(Vec<GhRelease>),
    Failed { error: String },
}

fn newest(list: Vec<GhRelease>, now: (u64, u64, u64)) -> Option<Release> {
    list.into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let v = parse_tag(&r.tag_name)?;
            let asset = |name: &str| r.assets.iter().find(|a| a.name == name).map(|a| a.browser_download_url.clone());
            Some((v, Release { version: r.tag_name.trim_start_matches('v').to_string(), exe_url: asset("argus.exe")?, sha_url: asset("argus.exe.sha256")?, page: r.html_url.clone() }))
        })
        .filter(|(v, _)| *v > now)
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r)
}

/// Downloads, checks the hash, swaps the exe and restarts argus. Runs as the user: the exe
/// lives in the user's own folder. Windows lets a running exe be renamed, not overwritten.
pub fn install_script(r: &Release) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let q = |s: &str| s.replace('\'', "''");
    Some(format!(
        r#"[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$exe = '{exe}'
$new = "$exe.new"
$old = [IO.Path]::ChangeExtension($exe, '.old.exe')
Invoke-WebRequest -UseBasicParsing -Headers @{{ 'User-Agent' = 'argus' }} -Uri '{exe_url}' -OutFile $new
Invoke-WebRequest -UseBasicParsing -Headers @{{ 'User-Agent' = 'argus' }} -Uri '{sha_url}' -OutFile "$new.sha256"
$want = ((Get-Content "$new.sha256" -Raw) -split '\s+')[0].Trim().ToLower()
Remove-Item "$new.sha256"
$got = (Get-FileHash $new -Algorithm SHA256).Hash.ToLower()
if ($got -ne $want) {{ Remove-Item $new; throw "download didn't match its checksum, nothing was changed" }}
Remove-Item $old -ErrorAction SilentlyContinue
Rename-Item $exe ([IO.Path]::GetFileName($old))
Rename-Item $new ([IO.Path]::GetFileName($exe))
Start-Process powershell.exe -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', "Start-Sleep 2; Get-Process argus -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1; Start-Process '$exe'; Start-Process '$exe' '--window settings'"
'updated to {version}, restarting'"#,
        exe = q(&exe.display().to_string()),
        exe_url = q(&r.exe_url),
        sha_url = q(&r.sha_url),
        version = r.version,
    ))
}

pub fn clean_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(tag: &str, draft: bool, pre: bool, files: bool) -> GhRelease {
        let assets =
            if files { vec![GhAsset { name: "argus.exe".into(), browser_download_url: "e".into() }, GhAsset { name: "argus.exe.sha256".into(), browser_download_url: "s".into() }] } else { vec![] };
        GhRelease { tag_name: tag.into(), draft, prerelease: pre, html_url: String::new(), assets }
    }

    #[test]
    fn only_vxyz_tags() {
        assert_eq!(parse_tag("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_tag("v10.0.12"), Some((10, 0, 12)));
        for bad in ["0.2.0", "v0.2", "v0.2.0-beta", "v0.2.0.1", "release-1", "v.1.2", "v1..2"] {
            assert_eq!(parse_tag(bad), None, "{bad}");
        }
    }

    #[test]
    fn picks_newest_proper_release() {
        let list = vec![
            rel("v0.3.0", false, true, true),
            rel("v0.2.1", false, false, true),
            rel("v0.2.0", false, false, true),
            rel("v9.0.0", true, false, true),
            rel("v0.4.0", false, false, false),
            rel("latest", false, false, true),
        ];
        assert_eq!(newest(list, (0, 1, 0)).map(|r| r.version), Some("0.2.1".into()));
    }

    #[test]
    fn nothing_when_up_to_date() {
        assert!(newest(vec![rel("v0.1.0", false, false, true)], (0, 1, 0)).is_none());
    }
}
