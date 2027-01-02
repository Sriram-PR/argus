use std::process::Command;

// The version comes from the newest vX.Y.Z tag, so releasing is only tagging.
// Builds after that tag keep its number for update checks and show which commit they are.
fn main() {
    let git = |args: &[&str]| Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let (version, build) = match git(&["describe", "--tags", "--long", "--match", "v[0-9]*.[0-9]*.[0-9]*", "--exclude", "v*-*"]).as_deref().and_then(parse) {
        Some((v, 0, _)) => (v, String::new()),
        Some((v, _, hash)) => (v, format!(" (dev {hash})")),
        None => (env!("CARGO_PKG_VERSION").to_string(), " (dev)".to_string()),
    };
    println!("cargo:rustc-env=ARGUS_VERSION={version}");
    println!("cargo:rustc-env=ARGUS_BUILD={build}");

    resources(&version);

    if let Some(dir) = git(&["rev-parse", "--git-dir"]) {
        for path in ["HEAD", "packed-refs", "refs/tags", "refs/heads"] {
            println!("cargo:rerun-if-changed={dir}/{path}");
        }
    }
}

/// `v0.1.3-2-gabc1234` → ("0.1.3", 2, "abc1234")
fn parse(describe: &str) -> Option<(String, u32, String)> {
    let mut parts = describe.rsplitn(3, '-');
    let hash = parts.next()?.strip_prefix('g')?.to_string();
    let ahead = parts.next()?.parse().ok()?;
    let version = parts.next()?.strip_prefix('v')?.to_string();
    // Only X.Y.Z counts: a pre-release tag would give a version the update check can't compare.
    let numbers: Vec<&str> = version.split('.').collect();
    if numbers.len() != 3 || !numbers.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    Some((version, ahead, hash))
}

/// "2026" in the year argus was first published, "2026-2027" and so on after, by the build's own year.
fn years() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Days to a civil year, from Howard Hinnant's algorithm; no date library is available to a build script here.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let year = yoe + era * 400 + if mp >= 10 { 1 } else { 0 };
    if year > 2026 {
        format!("2026-{year}")
    } else {
        "2026".into()
    }
}

/// Builds the icon and version details into the exe, so Start, search and Properties show them.
fn resources(version: &str) {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let nums: Vec<String> = version.split('.').map(|n| n.parse::<u16>().unwrap_or(0).to_string()).chain(std::iter::repeat("0".into())).take(3).collect();
    let rc = std::fs::read_to_string(format!("{dir}/assets/argus.rc.in"))
        .expect("assets/argus.rc.in")
        .replace("__ICON__", &format!("{dir}/assets/argus.ico").replace('\\', "/"))
        .replace("__VERSION__", version)
        .replace("__V1__", &nums[0])
        .replace("__V2__", &nums[1])
        .replace("__V3__", &nums[2])
        .replace("__YEARS__", &years());
    let out = format!("{}/argus.rc", std::env::var("OUT_DIR").unwrap_or_default());
    std::fs::write(&out, rc).expect("write argus.rc");
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().expect("compile resources");
    println!("cargo:rerun-if-changed=assets/argus.rc.in");
    println!("cargo:rerun-if-changed=assets/argus.ico");
}
