//! Is there a newer release on GitHub? One GET to its releases API, at most
//! once a day, and only in builds with the `update-check` feature:
//! distribution packages leave it out. When the release has this system's
//! archive, it can be put in place of this one: downloaded, its SHA-256
//! checked, and the programs beside this one replaced. Then it starts again.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, bail};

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
    /// Its page.
    pub url: String,
    /// This system's archive and its SHA-256, when the release has them.
    pub archive: Option<(String, String)>,
}

/// The program as it was started: once it is replaced, the system names the
/// running one after a file that is gone.
static STARTED: OnceLock<PathBuf> = OnceLock::new();

/// At the start: where the program is, and the old one of an update away.
pub fn begin() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for name in PROGRAMS {
        std::fs::remove_file(exe.with_file_name(format!("{}.old", program(name)))).ok();
    }
    STARTED.set(exe).ok();
}

const PROGRAMS: [&str; 2] = ["auriscope", "auriscope-cli"];

fn program(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[cfg(feature = "update-check")]
/// How this system's archive ends.
fn ending() -> &'static str {
    match std::env::consts::OS {
        "linux" => "tar.gz",
        _ => "zip",
    }
}

#[cfg(feature = "update-check")]
/// The archive of a release for this system, as `release.sh` calls it.
fn archive_name(tag: &str) -> String {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    format!("auriscope-{tag}-{arch}-{os}.{}", ending())
}

#[cfg(feature = "update-check")]
/// A release build, not one of a checkout: those are not replaced.
fn released() -> bool {
    GIT_DESCRIBE.is_empty() || GIT_DESCRIBE == format!("v{CURRENT}")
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
fn agent(secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(secs)))
        .user_agent(concat!("auriscope/", env!("CARGO_PKG_VERSION")))
        .build();
    ureq::Agent::new_with_config(config)
}

#[cfg(feature = "update-check")]
pub fn newer() -> anyhow::Result<Option<Release>> {
    const API: &str = "https://api.github.com/repos/frdcmp/auriscope/releases/latest";
    let mut answer = agent(10)
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .call()?;
    let body: serde_json::Value = serde_json::from_str(&answer.body_mut().read_to_string()?)?;
    let tag = body["tag_name"].as_str().context("no tag_name in it")?;
    let Some(mut release) = newer_than_this(tag) else {
        return Ok(None);
    };
    let assets = body["assets"].as_array().map_or(&[][..], Vec::as_slice);
    let link = |name: &str| {
        let asset = assets.iter().find(|a| a["name"].as_str() == Some(name))?;
        asset["browser_download_url"].as_str().map(str::to_owned)
    };
    let name = archive_name(tag);
    release.archive = link(&name)
        .zip(link(&format!("{name}.sha256")))
        .filter(|_| released());
    Ok(Some(release))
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
        archive: None,
    })
}

/// Downloads the release, checks it, and puts its programs in place of these.
/// What runs goes on running: the new one is there at the next start.
#[cfg(feature = "update-check")]
pub fn put(release: &Release) -> anyhow::Result<()> {
    use std::io::Read as _;

    let (archive, sum) = release
        .archive
        .as_ref()
        .context("no archive for this system")?;
    let agent = agent(600);
    let mut bytes = Vec::new();
    let answer = agent.get(archive).call()?;
    let mut body = answer.into_body();
    body.as_reader().take(1 << 30).read_to_end(&mut bytes)?;
    let said = agent.get(sum).call()?.body_mut().read_to_string()?;
    let said = said.split_whitespace().next().unwrap_or_default();
    if !said.eq_ignore_ascii_case(&sha256(&bytes)) {
        bail!("the download is not what the release says it is: try again");
    }
    let programs = programs(&bytes, archive.ends_with(".zip"))?;
    let here = STARTED
        .get()
        .context("where this program is is not known")?;
    let dir = here.parent().context("this program is in no folder")?;
    for (name, bytes) in programs {
        swap(dir, &name, &bytes).with_context(|| format!("{}", dir.join(&name).display()))?;
    }
    Ok(())
}

#[cfg(not(feature = "update-check"))]
pub fn put(_: &Release) -> anyhow::Result<()> {
    bail!("this build does not update itself")
}

#[cfg(feature = "update-check")]
fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Its programs, by name, wherever they are in it.
#[cfg(feature = "update-check")]
fn programs(archive: &[u8], zipped: bool) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read as _;

    let wanted = PROGRAMS.map(program);
    let ours = |path: &std::path::Path| {
        let name = path.file_name()?.to_str()?;
        wanted.iter().find(|w| *w == name).cloned()
    };
    let mut found = Vec::new();
    if zipped {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i)?;
            let Some(name) = file.enclosed_name().as_deref().and_then(ours) else {
                continue;
            };
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            found.push((name, bytes));
        }
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
        for file in tar.entries()? {
            let mut file = file?;
            let Some(name) = ours(&file.path()?).filter(|_| file.header().entry_type().is_file())
            else {
                continue;
            };
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            found.push((name, bytes));
        }
    }
    if !found.iter().any(|(n, _)| *n == wanted[0]) {
        bail!("the archive has no {}", wanted[0]);
    }
    Ok(found)
}

/// The new one is written beside, then takes the old one's name. Windows does
/// not let a running program be replaced, but lets it be renamed.
#[cfg(feature = "update-check")]
fn swap(dir: &std::path::Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let (to, new) = (dir.join(name), dir.join(format!("{name}.new")));
    std::fs::write(&new, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    }
    if cfg!(windows) && to.exists() {
        let old = dir.join(format!("{name}.old"));
        std::fs::remove_file(&old).ok();
        std::fs::rename(&to, &old)?;
    }
    std::fs::rename(&new, &to)?;
    Ok(())
}

/// Set in the program that an update starts: the one before is still going.
pub const AFTER: &str = "AURISCOPE_UPDATED";

/// Starts the program as it is now on disk.
pub fn restart() -> anyhow::Result<()> {
    let here = STARTED
        .get()
        .context("where this program is is not known")?;
    std::process::Command::new(here).env(AFTER, "1").spawn()?;
    Ok(())
}

#[cfg(all(test, feature = "update-check"))]
mod tests {
    use super::*;

    #[test]
    fn the_programs_of_an_archive_take_the_place_of_these() {
        let dir = std::env::temp_dir().join(format!("auriscope-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ui, cli) = (program("auriscope"), program("auriscope-cli"));
        // As release.sh packs it, with other files about.
        let mut tar = tar::Builder::new(Vec::new());
        for (path, body) in [
            (format!("auriscope/{ui}"), &b"new window"[..]),
            (format!("auriscope/{cli}"), b"new cli"),
            ("auriscope/README.md".into(), b"read me"),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, path, body).unwrap();
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &tar.into_inner().unwrap()).unwrap();
        let archive = gz.finish().unwrap();
        let found = programs(&archive, false).unwrap();
        assert_eq!(found.len(), 2, "only the programs");
        std::fs::write(dir.join(&ui), b"old window").unwrap();
        for (name, bytes) in found {
            swap(&dir, &name, &bytes).unwrap();
        }
        assert_eq!(std::fs::read(dir.join(&ui)).unwrap(), b"new window");
        assert_eq!(std::fs::read(dir.join(&cli)).unwrap(), b"new cli");
        assert!(!dir.join(format!("{ui}.new")).exists());

        // A zip, as of Windows and macOS: the same.
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(format!("Auriscope.app/Contents/MacOS/{ui}"), options)
            .unwrap();
        std::io::Write::write_all(&mut zip, b"zipped").unwrap();
        let archive = zip.finish().unwrap().into_inner();
        assert_eq!(programs(&archive, true).unwrap()[0].1, b"zipped");
        // Without the window's program it is not taken.
        assert!(programs(&archive, false).is_err());
        assert_eq!(sha256(b"abc").len(), 64);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_a_newer_one_is_told() {
        assert_eq!(newer_than_this("v999.0.0").unwrap().version, "999.0.0");
        assert_eq!(newer_than_this(&format!("v{CURRENT}")), None);
        assert_eq!(newer_than_this("v0.0.1"), None);
        assert_eq!(newer_than_this("nightly"), None);
    }
}
