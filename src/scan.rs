//! What plugins there are, and what each says of itself.
//!
//! Each is asked in a process of its own: one that breaks is one that can't be used,
//! and no more. What it said is kept until its file is another one.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use vst3_host::discovery::{self, ClassInfo};

use crate::instrument::{self, WHY};

const ASKED: &str = "--scan-plugin";
/// Only its names are asked for: longer than this it has stopped.
const PATIENCE: Duration = Duration::from_secs(20);
/// What plays, of all there can be in a plugin.
const SOUND: &str = "Audio Module Class";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub plugin: PathBuf,
    pub name: String,
    pub maker: String,
    pub version: String,
    /// What it is, as it says: `Synth`, `Sampler`, `Drum`.
    pub kinds: Vec<String>,
    /// It plays notes; the others are effects.
    pub plays: bool,
    /// Why it can't be used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Of its file, when it was asked; none: it was not yet.
    changed: Option<u64>,
}

impl Found {
    fn new(plugin: PathBuf) -> Self {
        Self {
            name: instrument::stem(&plugin),
            plugin,
            ..Self::default()
        }
    }

    pub fn scanned(&self) -> bool {
        self.changed.is_some()
    }

    fn says(&mut self, maker: &str, class: ClassInfo) {
        let or = |new: String, old: &str| match new.trim() {
            "" => old.to_owned(),
            new => new.to_owned(),
        };
        let is = |k: &String| k == "Instrument";
        self.name = or(class.name, &self.name);
        self.maker = or(class.vendor, maker);
        self.version = class.version;
        // One that says nothing may be anything.
        self.plays = class.sub_categories.is_empty() || class.sub_categories.iter().any(is);
        self.kinds = class.sub_categories;
        self.kinds.retain(|k| !is(k));
    }
}

/// When the file of a plugin was written.
fn changed(plugin: &Path) -> Option<u64> {
    let file = discovery::get_vst3_binary_path(plugin).unwrap_or_else(|_| plugin.into());
    let when = std::fs::metadata(file).and_then(|m| m.modified()).ok()?;
    Some(when.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn known(kept: &Path) -> Vec<Found> {
    let text = std::fs::read_to_string(kept).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// Those there are in a folder and where the system has them. The new ones are asked,
/// or all of them `again`; `tell` has them as they are known until then.
pub fn scan(folder: &Path, kept: &Path, again: bool, tell: impl FnMut(&[Found])) -> Vec<Found> {
    scan_with(instrument::files(folder), kept, again, tell, ask)
}

fn scan_with(
    files: Vec<PathBuf>,
    kept: &Path,
    again: bool,
    mut tell: impl FnMut(&[Found]),
    ask: impl Fn(&Path) -> Result<Found>,
) -> Vec<Found> {
    let was = known(kept);
    let old = |file: &PathBuf| {
        let old = was.iter().find(|f| f.plugin == *file && !again)?;
        (old.changed == changed(file)).then(|| old.clone())
    };
    let mut all: Vec<_> = files
        .into_iter()
        .map(|f| old(&f).unwrap_or_else(|| Found::new(f)))
        .collect();
    tell(&all);
    for i in 0..all.len() {
        if all[i].scanned() {
            continue;
        }
        let plugin = all[i].plugin.clone();
        let said = ask(&plugin);
        all[i] = said.unwrap_or_else(|e| Found {
            problem: Some(format!("{e:#}")),
            ..Found::new(plugin.clone())
        });
        all[i].changed = changed(&plugin).or(Some(0));
        tell(&all);
    }
    if all != was {
        let text = serde_json::to_string_pretty(&all).unwrap_or_default();
        let folder = kept.parent().unwrap_or(Path::new(""));
        let done = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(kept, text));
        // It is asked again the next time.
        done.ok();
    }
    all
}

fn ask(plugin: &Path) -> Result<Found> {
    let to = instrument::aside("scan");
    let mut command = Command::new(instrument::own_program()?);
    let done = instrument::run(command.arg(ASKED).arg(plugin).arg(&to), PATIENCE);
    let said = std::fs::read(&to);
    std::fs::remove_file(&to).ok();
    done?;
    Ok(serde_json::from_slice(&said?)?)
}

/// The other side, as `instrument::serve`.
pub fn serve() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != ASKED) {
        return;
    }
    let (plugin, to) = (args.next(), args.next());
    let done = plugin
        .zip(to)
        .context("which plugin")
        .and_then(|(plugin, to)| {
            let found = look(Path::new(&plugin))?;
            Ok(std::fs::write(to, serde_json::to_vec(&found)?)?)
        });
    if let Err(e) = &done {
        eprintln!("\n{WHY} {}", format!("{e:#}").replace('\n', " "));
    }
    std::process::exit(i32::from(done.is_err()));
}

fn look(plugin: &Path) -> Result<Found> {
    let all = discovery::list_plugin_classes(plugin)?;
    let class = all.classes.into_iter().find(|c| c.category == SOUND);
    let mut found = Found::new(plugin.into());
    found.says(&all.factory.vendor, class.context("it has no sound")?);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_is_asked_once_until_it_is_another() {
        let dir = std::env::temp_dir().join(format!("auriscope-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = ["Good.vst3", "Bad.vst3"].map(|f| dir.join(f));
        files.iter().for_each(|f| std::fs::write(f, "").unwrap());
        let kept = dir.join("own/plugins.json");
        let asked = std::cell::Cell::new(0);
        let go = |again| {
            asked.set(0);
            let mut told = Vec::new();
            let tell = |all: &[Found]| told.push(all.iter().filter(|f| f.scanned()).count());
            let all = scan_with(files.to_vec(), &kept, again, tell, |f| {
                asked.set(asked.get() + 1);
                anyhow::ensure!(f.ends_with("Good.vst3"), "it broke");
                let mut found = Found::new(f.into());
                let class = ClassInfo {
                    name: "Good One".into(),
                    sub_categories: vec!["Instrument".into(), "Synth".into()],
                    ..ClassInfo::default()
                };
                found.says("Maker", class);
                Ok(found)
            });
            (all, asked.get(), told)
        };
        let (all, asked, told) = go(false);
        assert_eq!((asked, told), (2, vec![0, 1, 2]));
        assert_eq!((&*all[0].name, &*all[0].maker), ("Good One", "Maker"));
        assert!(all[0].plays && all[0].kinds == ["Synth"] && all[0].problem.is_none());
        assert_eq!(all[1].problem.as_deref(), Some("it broke"));
        assert_eq!(all[1].name, "Bad");
        // Then it is known, also that one broke.
        assert_eq!(go(false), (all.clone(), 0, vec![2]));
        assert_eq!(go(true).1, 2);
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&files[1]);
        file.unwrap().set_modified(later).unwrap();
        assert_eq!(go(false).1, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_effect_is_no_instrument() {
        let mut found = Found::new("/p/Echo.vst3".into());
        let class = |of: &[&str]| ClassInfo {
            sub_categories: of.iter().map(ToString::to_string).collect(),
            ..ClassInfo::default()
        };
        found.says("", class(&["Fx", "Delay"]));
        assert!(!found.plays && found.name == "Echo");
        found.says("", class(&[]));
        assert!(found.plays);
    }
}
