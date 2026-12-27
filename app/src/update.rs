//! Is there a newer release on GitHub? One GET to its releases API, at most
//! once a day, and only in builds with the `update-check` feature:
//! distribution packages leave it out. Nothing is downloaded; the notice opens
//! the release's page.

use std::time::{SystemTime, UNIX_EPOCH};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// `git describe` at build time, or empty outside a checkout. See `build.rs`.
const GIT_DESCRIBE: &str = env!("AURISCOPE_GIT_DESCRIBE");
const DAY: u64 = 24 * 60 * 60;

/// What `--version` prints. The first word is always the plain version: the
/// installers read it to decide about upgrades.
pub fn version_line() -> String {
    if GIT_DESCRIBE.is_empty() || GIT_DESCRIBE == format!("v{CURRENT}") {
        CURRENT.to_string()
    } else {
        format!("{CURRENT} (dev {GIT_DESCRIBE})")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A clock set back counts as due: better one request too many than none ever.
pub fn due(last: u64) -> bool {
    cfg!(feature = "update-check") && (last > now() || now() - last >= DAY)
}

#[cfg(feature = "update-check")]
pub fn newer() -> anyhow::Result<Option<Release>> {
    use anyhow::Context as _;

    const API: &str = "https://api.github.com/repos/frdcmp/auriscope/releases/latest";
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .user_agent(concat!("auriscope/", env!("CARGO_PKG_VERSION")))
        .build();
    let mut answer = ureq::Agent::new_with_config(config)
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .call()?;
    let body: serde_json::Value = serde_json::from_str(&answer.body_mut().read_to_string()?)?;
    let tag = body["tag_name"].as_str().context("no tag_name in it")?;
    Ok(newer_than_this(tag))
}

#[cfg(not(feature = "update-check"))]
pub fn newer() -> anyhow::Result<Option<Release>> {
    Ok(None)
}

#[cfg(feature = "update-check")]
fn newer_than_this(tag: &str) -> Option<Release> {
    let latest = semver::Version::parse(tag.trim_start_matches('v')).ok()?;
    let current = semver::Version::parse(CURRENT).ok()?;
    (latest > current).then(|| Release {
        version: latest.to_string(),
        url: format!("https://github.com/frdcmp/auriscope/releases/tag/{tag}"),
    })
}

#[cfg(all(test, feature = "update-check"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_one_is_told() {
        assert_eq!(newer_than_this("v999.0.0").unwrap().version, "999.0.0");
        assert_eq!(newer_than_this(&format!("v{CURRENT}")), None);
        assert_eq!(newer_than_this("v0.0.1"), None);
        assert_eq!(newer_than_this("nightly"), None);
    }
}
