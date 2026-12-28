use std::process::Command;

// The version comes from the newest vX.Y.Z tag, so releasing is only tagging.
// Builds after that tag keep its number for update checks and show which commit they are.
fn main() {
    let git = |args: &[&str]| {
        Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let (version, build) = match git(&["describe", "--tags", "--long", "--match", "v[0-9]*.[0-9]*.[0-9]*"]).as_deref().and_then(parse) {
        Some((v, 0, _)) => (v, String::new()),
        Some((v, _, hash)) => (v, format!(" (dev {hash})")),
        None => (env!("CARGO_PKG_VERSION").to_string(), " (dev)".to_string()),
    };
    println!("cargo:rustc-env=ARGUS_VERSION={version}");
    println!("cargo:rustc-env=ARGUS_BUILD={build}");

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
    Some((version, ahead, hash))
}
