//! Out of a project: a grid of files. On one side the channels that are chosen,
//! the master and tracks; on the other the markers, or one stretch. Each pair
//! with a sound in it is a file, with the format and the level that are asked for.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::analysis::db_to_amp;
use crate::analysis::stats::compute_stats;
use crate::audio::{Bits, DecodedAudio, Format, Quality, at_rate, decode_file, encode};
use crate::mix::{Heard, Program, Ready, Recipe, audible, group_alone};
use crate::project::{MASTER, Marker, Project};
use crate::take::check_id;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    /// A file for each marker.
    #[default]
    Markers,
    /// From the start to the last sound.
    Project,
    /// From one second to another.
    Span(f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channels {
    /// As they are: one when both would be the same.
    #[default]
    Same,
    Mono,
    Stereo,
}

/// Everything there is to choose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Export {
    /// The channels, each with its own files: `Master` is what is heard when it
    /// plays; a track is alone, muted or not.
    pub tracks: Vec<String>,
    /// The tracks in one file, through the master, and not each in its own.
    pub together: bool,
    pub range: Range,
    /// Only these; left out, all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markers: Option<Vec<String>>,
    /// From the project's folder.
    pub folder: PathBuf,
    /// Of each file, with `{marker}`, `{track}` and `{project}` in it. Empty:
    /// see [`Export::pattern`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Left out: as each marker's name says; WAV without markers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    pub bits: Bits,
    pub quality: Quality,
    /// Left out: the project's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<u32>,
    pub channels: Channels,
    pub effects: bool,
    /// The volume and pan of the tracks.
    pub faders: bool,
    /// Its volume and its effects. The file of a track alone never has them.
    pub master: bool,
    /// What echoes after the end.
    pub tail: bool,
    /// Brings each file to this loudness…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lufs: Option<f32>,
    /// …with no peak over this. Alone: brings the loudest peak here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak: Option<f32>,
}

impl Default for Export {
    fn default() -> Self {
        Self {
            tracks: vec![MASTER.into()],
            together: false,
            range: Range::Markers,
            markers: None,
            folder: crate::project::EXTRACTED.into(),
            name: String::new(),
            format: None,
            bits: Bits::B16,
            quality: Quality::Best,
            rate: None,
            channels: Channels::Same,
            effects: true,
            faders: true,
            master: true,
            tail: true,
            lufs: None,
            peak: None,
        }
    }
}

pub const RATES: [u32; 6] = [16_000, 22_050, 24_000, 44_100, 48_000, 96_000];
/// Over this a true peak may be distorted by whoever plays it.
const CEILING: f32 = -1.0;

pub const WORDS: &str = "\
tracks=Master,A,B        the channels, each with its own files: Master is the full
                         mix, a track is alone; tracks=all: those not muted
together=on|off          the tracks in one file, not each in its own
range=markers            a file for each marker, of each channel
range=project            all of it; range=FROM-TO: only these seconds
markers=A,B              only these; markers=all. TRACK/A when two tracks have an A
folder=PATH              from the project's folder; left out, data/extracted/audio
name=PATTERN             of each file, with {marker}, {track} and {project} in it;
                         left out, {marker}; with Master and tracks {track}/{marker}
format=wav|mp3|flac|ogg  format=name: as each marker's name says
bits=16|24|32f           of WAV and FLAC
quality=best|good|small  of MP3 and OGG
rate=HZ                  rate=project
channels=same|mono|stereo
effects=on|off  faders=on|off  master=on|off  tail=on|off
lufs=-16                 loudness of each file; lufs=off
peak=-1                  the highest true peak; alone, brings it there; peak=off";

impl Export {
    /// These options with some changed, as they are written on a command line.
    pub fn with(mut self, words: &[String], project: &Project) -> Result<Self> {
        for w in words {
            let Some((key, value)) = w.split_once('=') else {
                bail!("{w}: no such option\n\n{WORDS}");
            };
            let on = || match value {
                "on" => Ok(true),
                "off" => Ok(false),
                _ => bail!("{key}: on or off"),
            };
            let number = |none: &str| -> Result<Option<f32>> {
                if value == none {
                    return Ok(None);
                }
                let n = value.parse();
                n.map(Some)
                    .with_context(|| format!("{key}: a number, or {none}"))
            };
            match key {
                "tracks" if value == "all" => {
                    let all = project.tracks.iter().enumerate();
                    let muted = |i: usize| {
                        let mut around = project.folders(i).into_iter().chain([i]);
                        around.any(|i| project.tracks[i].mute)
                    };
                    let on = all.filter(|(i, t)| t.holds() && !muted(*i));
                    self.tracks = on.map(|(_, t)| t.name.clone()).collect();
                }
                "tracks" => {
                    self.tracks = names(value);
                    let known = |n: &&String| same(n, MASTER) || project.track(n).is_some();
                    if let Some(n) = self.tracks.iter().find(|n| !known(n)) {
                        bail!("no track is called “{n}”");
                    }
                }
                "together" => self.together = on()?,
                "markers" => {
                    self.range = Range::Markers;
                    self.markers = (value != "all").then(|| names(value));
                    let mut all = self.markers.iter().flatten();
                    if let Some(n) = all.find(|n| project.marker(n).is_none()) {
                        bail!("no marker is called “{n}”");
                    }
                }
                "folder" => self.folder = value.into(),
                "name" => self.name = value.trim().into(),
                "format" if value == "name" => self.format = None,
                "format" => self.format = Some(chosen(key, value)?),
                "bits" => self.bits = chosen(key, value)?,
                "quality" => self.quality = chosen(key, value)?,
                "channels" => self.channels = chosen(key, value)?,
                "rate" if value == "project" => self.rate = None,
                "rate" => self.rate = Some(value.parse().context("rate: in Hz, like 48000")?),
                "effects" => self.effects = on()?,
                "faders" => self.faders = on()?,
                "master" => self.master = on()?,
                "tail" => self.tail = on()?,
                "range" if value == "markers" => self.range = Range::Markers,
                "range" if value == "project" => self.range = Range::Project,
                "range" => {
                    let ends = value.split_once('-');
                    let ends = ends.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
                    let (a, b) = ends.context("range: markers, project, or like 1.5-12")?;
                    self.range = Range::Span(a, b);
                }
                "lufs" => self.lufs = number("off")?,
                "peak" => self.peak = number("off")?,
                _ => bail!("{key}: no such option\n\n{WORDS}"),
            }
        }
        self.check()?;
        Ok(self)
    }

    fn check(&self) -> Result<()> {
        if !self.name.is_empty() {
            let name = filled(&self.name, "x", "x", "x").replace(' ', "_");
            check_id(&name).context("the name can have {marker}, {track} and {project} in it")?;
        }
        if self.rate.is_some_and(|r| !(8_000..=192_000).contains(&r)) {
            bail!("rate goes from 8000 to 192000");
        }
        if self.lufs.is_some_and(|l| !(-60.0..=0.0).contains(&l)) {
            bail!("lufs goes from -60 to 0");
        }
        if self.peak.is_some_and(|p| !(-40.0..=0.0).contains(&p)) {
            bail!("peak goes from -40 to 0");
        }
        if let Range::Span(a, b) = self.range
            && !(a >= 0.0 && b > a && b.is_finite())
        {
            bail!("the end of the range is before its start");
        }
        Ok(())
    }

    /// If a channel is chosen, by its name.
    pub fn has(&self, name: &str) -> bool {
        self.tracks.iter().any(|n| same(n, name))
    }

    pub fn has_marker(&self, project: &Project, marker: usize) -> bool {
        let m = &project.markers[marker];
        let named = |all: &Vec<String>| all.iter().any(|n| m.is_there(n));
        self.markers.as_ref().is_none_or(named)
    }

    /// The channels that are chosen: each has a name, and the tracks heard in it.
    pub fn channels(&self, project: &Project) -> Vec<Channel> {
        let mut all = Vec::new();
        if self.has(MASTER) {
            all.push(Channel {
                name: MASTER.into(),
                tracks: audible(project),
                mixed: true,
            });
        }
        let each = project.tracks.iter().enumerate();
        let chosen = each.filter(|(_, t)| !t.folder && self.has(&t.name));
        let chosen: Vec<_> = chosen.collect();
        if self.together && chosen.len() > 1 {
            // As they are heard: with their groups, and what goes to those chosen.
            let of = |i: usize| match project.tracks[i].group {
                true => group_alone(project, i),
                false => vec![i],
            };
            let mut tracks: Vec<_> = chosen.iter().flat_map(|(i, _)| of(*i)).collect();
            tracks.extend(tracks.clone().into_iter().flat_map(|i| project.above(i)));
            tracks.sort_unstable();
            tracks.dedup();
            all.push(Channel {
                name: MIX.into(),
                tracks,
                mixed: true,
            });
        } else {
            all.extend(chosen.into_iter().map(|(i, t)| Channel {
                name: t.name.clone(),
                tracks: match t.group {
                    true => group_alone(project, i),
                    false => vec![i],
                },
                mixed: false,
            }));
        }
        all
    }

    /// The name of the files, as it was asked for or as it is by itself: with
    /// no more in it than what tells one from the other.
    pub fn pattern(&self, project: &Project) -> String {
        let of = self.channels(project);
        let group = |c: &Channel| {
            project
                .track(&c.name)
                .is_some_and(|t| project.tracks[t].group)
        };
        let many = |c: &Channel| c.mixed || group(c);
        match (self.range, &*of) {
            _ if !self.name.is_empty() => self.name.clone(),
            // A marker is of one track: only a mix, or a group, can have it as well.
            (Range::Markers, all) if all.len() < 2 || !all.iter().any(many) => "{marker}".into(),
            (Range::Markers, _) => "{track}/{marker}".into(),
            (_, []) => "{project}".into(),
            (_, [one]) if one.mixed => "{project}".into(),
            _ => "{project} {track}".into(),
        }
    }

    /// The files it would make: every channel with every marker, where there is
    /// something to hear. A marker is of its track: what other tracks have at
    /// that time is not in its file, but for tracks that are put together.
    /// `name` is the project's.
    pub fn files(&self, project: &Project, name: &str) -> Vec<Planned> {
        let there = |i: usize| {
            let c = &project.clips[i];
            let (a, b) = project.span(i).filter(|_| !c.mute)?;
            Some((i, project.track(&c.track)?, a, b))
        };
        let clips: Vec<_> = (0..project.clips.len()).filter_map(there).collect();
        let channels = self.channels(project);
        let stretches: Vec<_> = match self.range {
            Range::Markers => {
                let all = (0..project.markers.len()).filter(|m| self.has_marker(project, *m));
                let at = |m: usize| (Some(m), project.markers[m].start, project.markers[m].end);
                all.map(at).collect()
            }
            Range::Span(a, b) => vec![(None, a, b)],
            // All as long as the longest of them.
            Range::Project => {
                let on = |t: &usize| channels.iter().any(|c| c.tracks.contains(t));
                let ends = clips.iter().filter(|c| on(&c.1)).map(|c| c.3);
                vec![(None, 0.0, ends.fold(0.0, f64::max))]
            }
        };
        let pattern = self.pattern(project);
        let mut files = Vec::new();
        for channel in &channels {
            let together = channel.mixed && channel.name == MIX;
            for (marker, from, to) in &stretches {
                let mut channel = channel.clone();
                if let Some(m) = marker.filter(|_| !together) {
                    let own = project.track(&project.markers[m].track);
                    let through = |t: usize| project.tracks[t].group;
                    channel.tracks.retain(|t| Some(*t) == own || through(*t));
                }
                let on = |c: &&(usize, usize, f64, f64)| channel.tracks.contains(&c.1);
                let on = clips.iter().filter(on);
                let there = |c: &&(usize, usize, f64, f64)| c.2 < to - 1e-6 && c.3 > from + 1e-6;
                let heard: Vec<usize> = on.filter(there).map(|c| c.0).collect();
                if heard.is_empty() {
                    continue;
                }
                let m = marker.map(|m| &project.markers[m]);
                let format = self.format.or(m.map(Marker::format)).unwrap_or_default();
                let id = m.map_or("", |m| m.id());
                let named = filled(&pattern, id, &fit(&channel.name), name);
                files.push(Planned {
                    name: format!("{}.{}", named.trim_matches(['/', ' ']), format.ending()),
                    channel,
                    marker: *marker,
                    span: (*from, *to),
                    clips: heard,
                });
            }
        }
        apart(&mut files, project);
        files
    }
}

/// The name of the tracks that go together in one file.
const MIX: &str = "Mix";

/// One side of the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub tracks: Vec<usize>,
    /// Through the master.
    pub mixed: bool,
}

/// A file that would be made.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// From the folder of the export.
    pub name: String,
    pub channel: Channel,
    pub marker: Option<usize>,
    span: (f64, f64),
    /// What is heard in it, in order.
    clips: Vec<usize>,
}

/// Markers of two tracks can have the same name: their files are then each in the
/// folder of its track.
fn apart(files: &mut [Planned], project: &Project) {
    let mut of: HashMap<String, HashSet<Option<usize>>> = HashMap::new();
    for f in &*files {
        of.entry(f.name.to_lowercase())
            .or_default()
            .insert(f.marker);
    }
    for f in files {
        let Some(m) = f.marker.filter(|_| of[&f.name.to_lowercase()].len() > 1) else {
            continue;
        };
        if project.called(m) == project.markers[m].file {
            continue;
        }
        let at = f.name.rfind('/').map_or(0, |i| i + 1);
        let track = fit(&project.markers[m].track);
        f.name.insert_str(at, &format!("{track}/"));
    }
}

/// The first name that two files would have.
pub fn twice(files: &[Planned]) -> Option<&str> {
    let mut seen = HashSet::new();
    let again = files.iter().find(|f| !seen.insert(f.name.to_lowercase()));
    again.map(|f| &*f.name)
}

fn filled(pattern: &str, marker: &str, track: &str, project: &str) -> String {
    // One pass: what is put in is not looked into.
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let words = [
            ("{marker}", marker),
            ("{track}", track),
            ("{project}", project),
        ];
        let (long, with) = match words.iter().find(|w| rest.starts_with(w.0)) {
            Some((word, with)) => (word.len(), *with),
            None => (1, "{"),
        };
        out.push_str(with);
        rest = &rest[long..];
    }
    out + rest
}

/// The name of a track, as a file can have it.
fn fit(name: &str) -> String {
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    name.trim_matches('.').replace(bad, "_")
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn names(value: &str) -> Vec<String> {
    let each = value.split(',').map(str::trim);
    each.filter(|s| !s.is_empty()).map(Into::into).collect()
}

/// A word of an enum, as it is in a file.
fn chosen<T: serde::de::DeserializeOwned>(key: &str, value: &str) -> Result<T> {
    let word = serde_json::Value::String(value.into());
    serde_json::from_value(word).with_context(|| key.to_owned())
}

/// A file that was made.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Made {
    pub file: PathBuf,
    pub secs: f64,
    /// `None`: too short, or silent.
    pub lufs: Option<f32>,
    pub true_peak_dbtp: f32,
    /// What was not as asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How far an export is, for whoever waits; `stop` ends it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub of: AtomicUsize,
    pub stop: AtomicBool,
}

struct Job<'a> {
    folder: &'a Path,
    project: &'a Project,
    with: &'a Export,
}

/// Makes the files. `folder` is the project's, `name` too.
pub fn run(
    folder: &Path,
    name: &str,
    project: &Project,
    with: &Export,
    progress: &Progress,
) -> Result<Vec<Made>> {
    with.check()?;
    if let Some(why) = project.effect_trouble(folder).filter(|_| with.effects) {
        bail!(why);
    }
    let files = with.files(project, name);
    if files.is_empty() {
        bail!("there is nothing to export: no sound on the channels and markers that are chosen");
    }
    if let Some(name) = twice(&files) {
        bail!("two files would be called “{name}”: put {{marker}} or {{track}} in the name");
    }
    progress.of.store(files.len(), Ordering::Relaxed);
    let job = Job {
        folder,
        project,
        with,
    };
    let mut clips: Vec<usize> = files.iter().flat_map(|f| f.clips.clone()).collect();
    clips.sort_unstable();
    clips.dedup();
    let ready = many(&clips, progress, |i| job.ready(i))?;
    let ready: HashMap<usize, Option<Ready>> = clips.into_iter().zip(ready).collect();
    let every: Vec<usize> = (0..files.len()).collect();
    many(&every, progress, |i| {
        let made = job.file(&files[i], &ready);
        progress.done.fetch_add(1, Ordering::Relaxed);
        made
    })
}

/// The same for each, on all the processor's cores, in order.
fn many<T: Send>(
    all: &[usize],
    progress: &Progress,
    work: impl Fn(usize) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let made: Mutex<HashMap<usize, Result<T>>> = Mutex::default();
    let hands = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..hands.min(all.len()) {
            s.spawn(|| {
                while let Some(i) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if progress.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let one = work(*i);
                    if one.is_err() {
                        progress.stop.store(true, Ordering::Relaxed);
                    }
                    made.lock().unwrap().insert(*i, one);
                }
            });
        }
    });
    let mut made = made.into_inner().unwrap();
    // What went wrong counts more than what was not done because of it.
    if let Some(i) = all.iter().find(|i| made.get(i).is_some_and(Result::is_err)) {
        return made
            .remove(i)
            .map_or_else(|| bail!("stopped"), |e| e.map(|_| Vec::new()));
    }
    let each = all
        .iter()
        .map(|i| made.remove(i).unwrap_or_else(|| bail!("stopped")));
    each.collect()
}

impl Job<'_> {
    fn sound(&self, file: &Path) -> Result<Arc<DecodedAudio>> {
        decode_file(&self.folder.join(file), &|_| {}).with_context(|| file.display().to_string())
    }

    fn ready(&self, clip: usize) -> Result<Option<Ready>> {
        let made = Recipe::of(self.project, self.folder, clip, !self.with.effects).map(|r| {
            let sound = match &r.voice {
                Some(voice) => r.make(&voice.play(self.folder)?, self.project.sample_rate),
                None => {
                    let sound = self.sound(&r.file)?;
                    r.make(&sound.channels, sound.sample_rate())
                }
            };
            sound.with_context(|| self.project.clips[clip].name.clone())
        });
        Ok(made.transpose()?.map(Arc::new))
    }

    fn file(&self, file: &Planned, ready: &HashMap<usize, Option<Ready>>) -> Result<Made> {
        let with = self.with;
        let how = Heard {
            tracks: Some(file.channel.tracks.clone()),
            dry: !with.effects,
            faders: with.faders,
            master: file.channel.mixed && with.master,
        };
        // Nothing else is there: what comes after is not heard in the echo.
        let sound = |i: usize| match file.clips.binary_search(&i) {
            Ok(_) => ready.get(&i).cloned().flatten(),
            Err(_) => None,
        };
        let program = Program::new(self.project, self.folder, sound, &how);
        let (from, end) = file.span;
        let to = match with.tail && program.end_secs() <= end + 1e-3 {
            true => program.rung_secs().max(end),
            false => end,
        };
        self.write(&file.name, program.render(from, to))
    }

    fn write(&self, name: &str, mut sound: Vec<Vec<f32>>) -> Result<Made> {
        let with = self.with;
        let from = self.project.sample_rate;
        let rate = with.rate.unwrap_or(from);
        sound = at_rate(&sound, from, rate)?;
        match (with.channels, sound.len()) {
            (Channels::Mono, 2) => {
                let right = sound.pop().unwrap_or_default();
                let both = sound[0].iter_mut().zip(right);
                both.for_each(|(l, r)| *l = (*l + r) * 0.5);
            }
            (Channels::Stereo, 1) => sound.push(sound[0].clone()),
            (Channels::Same, 2) => {
                let mut both = sound[0].iter().zip(&sound[1]);
                if both.all(|(l, r)| (l - r).abs() < 1e-5) {
                    sound.pop();
                }
            }
            _ => {}
        }
        let measure = |s: &[Vec<f32>]| -> Result<(Option<f32>, f32)> {
            let ch: Vec<&[f32]> = s.iter().map(Vec::as_slice).collect();
            let s = compute_stats(&ch, rate)?;
            let peaks = s.channels.iter().map(|c| c.true_peak_dbtp);
            let lufs = Some(s.integrated_lufs).filter(|l| l.is_finite() && *l > -70.0);
            Ok((lufs, peaks.fold(f32::NEG_INFINITY, f32::max)))
        };
        let (mut lufs, mut peak) = measure(&sound)?;
        let mut note = None;
        let mut by = 0.0;
        if let Some(want) = with.lufs {
            let top = with.peak.unwrap_or(CEILING);
            match lufs {
                None => {
                    note = Some("too short or too quiet to have a loudness: left as it is".into())
                }
                Some(is) => {
                    by = (want - is).min(top - peak);
                    let short = want - is - by;
                    if short > 0.1 {
                        note = Some(format!(
                            "{short:.1} LU under what was asked: louder, its peaks would pass {top} dBTP"
                        ));
                    }
                }
            }
        } else if let Some(want) = with.peak.filter(|_| peak.is_finite()) {
            by = want - peak;
        }
        if by != 0.0 {
            let k = db_to_amp(by);
            sound.iter_mut().flatten().for_each(|s| *s *= k);
            lufs = lufs.map(|l| l + by);
            peak += by;
        }
        if peak > 0.0 && note.is_none() && with.bits != Bits::F32 {
            note = Some(format!(
                "its peaks reach {peak:+.1} dBTP: it may be distorted"
            ));
        }
        let file = self.folder.join(&with.folder).join(name);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        encode::write(&file, rate, &sound, with.bits, with.quality)
            .with_context(|| format!("write {}", file.display()))?;
        Ok(Made {
            file,
            secs: sound[0].len() as f64 / f64::from(rate),
            lufs,
            true_peak_dbtp: peak,
            note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::write_wav_i16;
    use crate::project::{Session, Start, create};

    #[test]
    fn markers_tracks_and_mix_come_out_as_asked() {
        let dir = std::env::temp_dir().join(format!("auriscope-export-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let wave = |i| (i as f32 * 0.13).sin() * 0.05;
        let wav = dir.join("a.wav");
        write_wav_i16(&wav, 48_000, &[(0..96_000).map(wave).collect()]).unwrap();
        let file = create(&dir, "P", Start::Audio(&wav), None).unwrap();
        let mut s = Session::open(&file).unwrap();
        s.project.rename_track(0, "One").unwrap();
        s.project.add_track("Two").unwrap();
        s.import(&wav, "Two", 1.0).unwrap();
        s.project.add_marker("b", "Two", (1.0, 3.0)).unwrap();
        let export = |words: &str| {
            let words: Vec<String> = words.split_whitespace().map(Into::into).collect();
            let with = Export::default().with(&words, &s.project)?;
            run(s.folder(), "P", &s.project, &with, &Progress::default())
        };

        let clips = export("lufs=-16 format=flac rate=44100").unwrap();
        assert_eq!(clips.len(), 2);
        let back = decode_file(&clips[0].file, &|_| {}).unwrap();
        assert_eq!((back.sample_rate(), back.channels.len()), (44_100, 1));
        assert!((back.info.duration_secs() - 2.0).abs() < 0.001);
        let ch: Vec<&[f32]> = back.channels.iter().map(Vec::as_slice).collect();
        let lufs = compute_stats(&ch, 44_100).unwrap().integrated_lufs;
        assert!((lufs + 16.0).abs() < 0.1, "{lufs}");
        assert!((clips[0].lufs.unwrap() + 16.0).abs() < 0.1);

        // As loud as its peaks allow, and it says so.
        let held = export("markers=a tracks=one lufs=-3 peak=-6").unwrap();
        assert_eq!(held.len(), 1);
        assert!((held[0].true_peak_dbtp + 6.0).abs() < 0.1 && held[0].note.is_some());

        assert!(
            held[0].file.ends_with("data/extracted/audio/a.wav")
                && (held[0].secs - 2.0).abs() < 0.001
        );

        let mix = export("range=project bits=24 name=All").unwrap();
        assert!(
            mix[0].file.ends_with("data/extracted/audio/All.wav")
                && (mix[0].secs - 3.0).abs() < 0.001
        );
        let part = export("range=1-2.5").unwrap();
        assert!(
            (part[0].secs - 1.5).abs() < 0.001
                && part[0].file.ends_with("data/extracted/audio/P.wav")
        );
        let tracks = export("range=project tracks=Two channels=mono").unwrap();
        assert!(tracks[0].file.ends_with("data/extracted/audio/P Two.wav"));

        // At another rate it is as long, and so is what was made at the first.
        let mut other = s.project.clone();
        other.set_rate(44_100).unwrap();
        let with = Export::default()
            .with(&["range=project".into()], &other)
            .unwrap();
        let made = run(s.folder(), "Q", &other, &with, &Progress::default()).unwrap();
        let back = decode_file(&made[0].file, &|_| {}).unwrap();
        assert_eq!(back.sample_rate(), 44_100);
        assert!((back.info.duration_secs() - 3.0).abs() < 0.001);
        assert!(other.set_rate(4_000).is_err());

        // A group has what goes to it, through its own fader.
        let mut p = s.project.clone();
        p.add_group("Both").unwrap();
        p.tracks[2].volume_db = -6.0;
        p.route(0, "Both").unwrap();
        let peak = |words: &str| {
            let words: Vec<String> = words.split_whitespace().map(Into::into).collect();
            let with = Export::default().with(&words, &p).unwrap();
            let made = run(s.folder(), "G", &p, &with, &Progress::default()).unwrap();
            assert_eq!(made.len(), 1, "{words:?}");
            made[0].true_peak_dbtp
        };
        let (alone, group) = (peak("tracks=One markers=a"), peak("tracks=Both markers=a"));
        assert!((alone - 6.0 - group).abs() < 0.1, "{alone} {group}");
        assert!((peak("markers=a") - group).abs() < 0.1);
        let with = Export::default().with(&["tracks=all".into()], &p).unwrap();
        assert_eq!(with.tracks, ["One", "Two"]);
        let both = Export::default()
            .with(&["tracks=One,Both".into()], &p)
            .unwrap();
        assert_eq!(both.pattern(&p), "{track}/{marker}");

        // The grid: `b` is on Two from 1 to 3, `a` on One from 0 to 2.
        let names = |words: &str| {
            let words: Vec<String> = words.split_whitespace().map(Into::into).collect();
            let with = Export::default().with(&words, &s.project).unwrap();
            // As it is kept in a project.
            let with: Export = toml::from_str(&toml::to_string(&with).unwrap()).unwrap();
            let files = with.files(&s.project, "P");
            let two = twice(&files).is_some();
            (files.into_iter().map(|f| f.name).collect::<Vec<_>>(), two)
        };
        assert_eq!(
            names("tracks=master,One,Two markers=b").0,
            ["Master/b.wav", "Two/b.wav"]
        );
        assert_eq!(names("tracks=all together=on").0, ["a.wav", "b.wav"]);
        assert_eq!(names("tracks=all range=0-0.5").0, ["P One.wav"]);
        assert_eq!(
            names("tracks=all"),
            (vec!["a.wav".into(), "b.wav".into()], false)
        );
        assert!(names("tracks=master,One name={marker}").1);
        // At the same time, on two tracks: each is alone in its file.
        let alone = Export::default().files(&s.project, "P");
        assert_eq!(alone.iter().map(|f| f.clips.len()).max(), Some(1));
        assert_eq!(names("name={project}_{marker}").0, ["P_a.wav", "P_b.wav"]);
        // The same name on two tracks: each in the folder of its own.
        let mut two = s.project.clone();
        two.rename_marker(1, "a").unwrap();
        let of = |words: &[&str]| -> Vec<_> {
            let words: Vec<_> = words.iter().map(|w| (*w).to_owned()).collect();
            let files = Export::default().with(&words, &two).unwrap();
            files.files(&two, "P").into_iter().map(|f| f.name).collect()
        };
        assert_eq!(of(&[]), ["One/a.wav", "Two/a.wav"]);
        assert_eq!(of(&["tracks=all"]), ["One/a.wav", "Two/a.wav"]);
        assert_eq!(of(&["markers=two/a"]), ["a.wav"]);
        let all = [
            "Master/One/a.wav",
            "Master/Two/a.wav",
            "One/a.wav",
            "Two/a.wav",
        ];
        assert_eq!(of(&["tracks=master,One,Two"]), all);
        assert!(names("tracks=").0.is_empty() && names("markers=").0.is_empty());

        for bad in [
            "markers=nope",
            "tracks=nope",
            "bits=12",
            "range=3-1",
            "name={what}",
            "name=../a",
            "tracks=all name=x",
            "loud=1",
            "lufs=9",
        ] {
            assert!(export(bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
