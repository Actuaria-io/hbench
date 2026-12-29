//! Tells an interactive user when a newer hbench release is out. Reads the latest release from a file under
//! ~/.cache/hbench and, at most once a day, refreshes that file with a background curl, so the check never waits on
//! the network. `HBENCH_NO_UPDATE_CHECK=1` or `CI` turns it off. The refresh reads the `/releases/latest` redirect
//! the way install.sh does, not the API: the unauthenticated API is rate-limited per IP. A refresh that fails
//! leaves an empty or unreadable cache, which the reader below treats as stale, so the next run retries instead of
//! suppressing the notice for a day.

use crate::build_info::VERSION;
use std::io::IsTerminal;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

const REPO: &str = "https://github.com/Actuaria-io/hbench";
const RELEASES_PAGE: &str = "https://github.com/Actuaria-io/hbench/releases/latest";
const BETA_FEED: &str = "https://github.com/Actuaria-io/hbench/releases/download/beta-channel/latest.json";
// Fetch the install script to a temp file and run it only when the download completed: with `curl … | sh`, a failed
// fetch leaves `sh` reading empty stdin, which exits 0 — an update that reports success and installs nothing. The
// explicit exit status keeps a failed fetch (or a failed install) from looking like success, and mktemp works under
// any POSIX sh, including dash, which has no `pipefail`.
const INSTALL: &str = r#"f=$(mktemp) && curl -fsSL https://github.com/Actuaria-io/hbench/releases/latest/download/install.sh -o "$f" && sh "$f"; rc=$?; rm -f "$f"; exit $rc"#;
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Prints a notice on stderr when the cached latest release is newer than this build, then refreshes a stale cache.
pub fn notify() {
    if std::env::var_os("HBENCH_NO_UPDATE_CHECK").is_some_and(|v| v != "0")
        || std::env::var_os("CI").is_some()
        || !std::io::stderr().is_terminal()
    {
        return;
    }
    let path = crate::env::cache_root().join("latest-release.json");
    let raw = std::fs::read_to_string(&path).ok();
    let latest = raw.as_deref().and_then(latest_tag);
    if let Some(latest) = latest.as_deref().filter(|l| upgrade(l, VERSION)) {
        eprintln!("hbench {latest} is available (you have {VERSION}); run `hbench update`");
    }
    let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
    // Content this build cannot read — an empty file from a failed fetch, an older cache format — counts as stale
    // too, so the next run retries instead of waiting out the 24 h.
    let stale = age.is_none_or(|a| a > MAX_AGE) || (raw.is_some() && latest.is_none());
    let dev_null = if cfg!(windows) { "nul" } else { "/dev/null" };
    if stale && std::fs::create_dir_all(path.parent().unwrap()).is_ok() {
        // ponytail: curl runs on after hbench exits; a failed fetch leaves an empty file, which the reader above
        // treats as stale, so the next run retries it.
        if let Ok(out) = std::fs::File::create(&path) {
            let _ = Command::new("curl")
                .args(["-fsSI", "-o", dev_null, "-w", "%{redirect_url}", "--max-time", "10", RELEASES_PAGE])
                .stdin(Stdio::null())
                .stdout(out)
                .stderr(Stdio::null())
                .spawn();
        }
    }
}

/// `hbench update`: runs the install script, which replaces this binary with the latest release of the channel
/// (`HBENCH_CHANNEL=beta` selects the beta feed, as it does for install.sh) — unless this build is already at or
/// ahead of that channel's latest, so a beta is never silently downgraded to stable.
pub fn run() -> anyhow::Result<std::process::ExitCode> {
    if cfg!(windows) {
        anyhow::bail!("`hbench update` runs a shell install script, which Windows lacks: download the latest release from {RELEASES_PAGE}");
    }
    let latest = latest_for_channel()?;
    match latest.as_deref() {
        None => anyhow::bail!("could not find the latest hbench release; check {REPO}/releases"),
        Some(latest) if upgrade(latest, VERSION) => {}
        Some(latest) if latest == VERSION => {
            println!("hbench {VERSION} is the latest release; nothing to do");
            return Ok(std::process::ExitCode::SUCCESS);
        }
        Some(latest) => {
            println!("hbench {VERSION} is newer than the latest release of this channel ({latest}); not downgrading.");
            if beta_channel() {
                println!(
                    "to reinstall the beta channel: curl -fsSL {REPO}/releases/latest/download/install.sh -o hbench-install.sh && HBENCH_CHANNEL=beta sh hbench-install.sh"
                );
            }
            return Ok(std::process::ExitCode::SUCCESS);
        }
    }
    let status = Command::new("sh").args(["-c", INSTALL]).status()?;
    Ok(if status.success() { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE })
}

/// Whether moving from `current` to release `latest` is an upgrade: a higher `major.minor.patch`, the same
/// version's stable replacing a prerelease of it, or a later prerelease of the same version (beta.5 over beta.4).
fn upgrade(latest: &str, current: &str) -> bool {
    let (Some((lb, ls)), Some((cb, cs))) = (version_parts(latest), version_parts(current)) else { return false };
    match lb.cmp(&cb) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        // Equal versions: stable beats a prerelease of itself; two prereleases compare by suffix.
        std::cmp::Ordering::Equal => match (ls, cs) {
            (None, None) => false,
            (None, Some(_)) => true,
            (Some(_), None) => false,
            (Some(a), Some(b)) => suffix_newer(a, b),
        },
    }
}

/// A parsed `X.Y.Z[-suffix]` version: the numeric base and the prerelease suffix, if any.
type Parsed<'a> = ((u64, u64, u64), Option<&'a str>);

/// `(major, minor, patch, prerelease)` of a `X.Y.Z[-suffix]` version; None when it is not one.
fn version_parts(v: &str) -> Option<Parsed<'_>> {
    let (base, suffix) = match v.split_once('-') {
        Some((b, s)) => (b, Some(s)),
        None => (v, None),
    };
    let mut it = base.split('.').map(str::parse::<u64>);
    let major = it.next()?.ok()?;
    let minor = it.next()?.ok()?;
    let patch = it.next()?.ok()?;
    Some(((major, minor, patch), suffix))
}

/// Whether prerelease `a` is later than `b`: part by part, numerically where both are numbers (beta.10 over beta.9),
/// names after numbers as semver sorts them, a prefix earlier than what it extends.
fn suffix_newer(a: &str, b: &str) -> bool {
    let mut x = a.split('.');
    let mut y = b.split('.');
    loop {
        match (x.next(), y.next()) {
            (None, None) => return false,
            (Some(_), None) => return true,
            (None, Some(_)) => return false,
            (Some(p), Some(q)) => match (p.parse::<u64>(), q.parse::<u64>()) {
                (Ok(px), Ok(qx)) if px != qx => return px > qx,
                (Ok(_), Ok(_)) => {}
                (Err(_), Ok(_)) => return false,
                (Ok(_), Err(_)) => return true,
                (Err(_), Err(_)) if p != q => return p > q,
                (Err(_), Err(_)) => {}
            },
        }
    }
}

/// The newest release of the channel `hbench update` would install: the beta feed's version when
/// `HBENCH_CHANNEL=beta` (as install.sh reads it), else the stable `/releases/latest` redirect.
fn latest_for_channel() -> anyhow::Result<Option<String>> {
    if beta_channel() {
        let out = Command::new("curl").args(["-fsSL", "--max-time", "30", BETA_FEED]).output()?;
        anyhow::ensure!(out.status.success(), "could not read the beta channel of Actuaria-io/hbench (network error?)");
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
        return Ok(v["version"].as_str().and_then(latest_tag));
    }
    let out =
        Command::new("curl").args(["-fsSI", "--max-time", "30", "-o", "/dev/null", "-w", "%{redirect_url}", RELEASES_PAGE]).output()?;
    anyhow::ensure!(out.status.success(), "could not reach github.com to find the latest release (network error?)");
    Ok(latest_tag(&String::from_utf8_lossy(&out.stdout)))
}

fn beta_channel() -> bool {
    std::env::var("HBENCH_CHANNEL").is_ok_and(|v| v == "beta")
}

/// The version in a cached tag (`v0.5.9`, `0.5.9-beta.1`) or a redirect URL ending in one; None otherwise, which
/// notify() treats as stale and refreshes.
fn latest_tag(s: &str) -> Option<String> {
    let t = s.trim().rsplit('/').next()?.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    let base = t.split('-').next()?;
    let mut it = base.split('.');
    let numeric = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (numeric(it.next()) && numeric(it.next()) && numeric(it.next())).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_cached_tag() {
        assert_eq!(latest_tag("v0.5.9").as_deref(), Some("0.5.9"));
        assert_eq!(latest_tag("0.5.9-beta.1").as_deref(), Some("0.5.9-beta.1"));
        assert_eq!(latest_tag("https://github.com/Actuaria-io/hbench/releases/tag/v0.5.9").as_deref(), Some("0.5.9"));
        assert_eq!(latest_tag(""), None);
        assert_eq!(latest_tag("nightly"), None);
        assert_eq!(latest_tag(r#"{"tag_name":"v0.5.9"}"#), None);
    }

    #[test]
    fn upgrade_ordering() {
        assert!(upgrade("0.10.0", "0.9.9"));
        assert!(upgrade("0.5.9", "0.5.8"));
        assert!(upgrade("0.5.9", "0.5.9-beta.4")); // stable replaces its own prerelease
        assert!(upgrade("0.5.9-beta.5", "0.5.9-beta.4"));
        assert!(upgrade("0.5.9-beta.10", "0.5.9-beta.9"));
        assert!(!upgrade("0.5.9", "0.5.9"));
        assert!(!upgrade("0.5.8", "0.5.9-beta.4"));
        assert!(!upgrade("0.5.9-beta.3", "0.5.9-beta.4"));
        assert!(!upgrade("0.5.9-beta.5", "0.5.9")); // a prerelease is not newer than the stable of the same version
        assert!(!upgrade("garbage", "0.3.0"));
        assert!(!upgrade("0.3.0", "garbage"));
    }
}
