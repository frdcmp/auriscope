//! Out of a project: the tracks that are chosen, a file for each marker, a
//! file for each track, or one of them all; with the format, the level and the
//! stretch that are asked for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::analysis::db_to_amp;
use crate::analysis::stats::compute_stats;
use crate::audio::{Bits, DecodedAudio, Format, Quality, at_rate, decode_file, encode};
use crate::mix::{Heard, Program, Ready, Recipe};
use crate::project::{Clip, Project, Status, Track};
use crate::take::check_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// A file for each marker, with its name.
    #[default]
    Markers,
    /// A file for each track, all as long as the project.
    Tracks,
    /// All together, through the master.
    Mix,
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
    pub what: What,
    /// The tracks that are heard in it. Empty: all that are not muted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
    /// Only these. Empty: all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    /// Of the script's lines, only the ones that were kept.
    pub kept: bool,
    /// From the project's folder.
    pub folder: PathBuf,
    /// Of the mix's file, and before the name of each track. Empty: the
    /// project's.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Left out: as each marker's name says; WAV for tracks and mix.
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
    /// Its volume and its effects. The file of a single track never has them.
    pub master: bool,
    /// What echoes after the end.
    pub tail: bool,
    /// Of tracks and mix, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<(f64, f64)>,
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
            what: What::Markers,
            tracks: Vec::new(),
            markers: Vec::new(),
            kept: true,
            folder: "export".into(),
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
            range: None,
            lufs: None,
            peak: None,
        }
    }
}

pub const RATES: [u32; 6] = [16_000, 22_050, 24_000, 44_100, 48_000, 96_000];
/// Over this a true peak may be distorted by whoever plays it.
const CEILING: f32 = -1.0;

pub const WORDS: &str = "\
markers | tracks | mix   what to make: a file for each marker, for each
                         track, or one of them all
tracks=A,B               the tracks in it; tracks=all: those not muted
markers=A,B              only these; markers=all
kept=on|off              of the script's lines, only the kept ones
folder=PATH              from the project's folder; left out, export
name=NAME                of the mix, and before each track's name
format=wav|mp3|flac|ogg  format=name: as each marker's name says
bits=16|24|32f           of WAV and FLAC
quality=best|good|small  of MP3 and OGG
rate=HZ                  rate=project
channels=same|mono|stereo
effects=on|off  faders=on|off  master=on|off  tail=on|off
range=FROM-TO            seconds, of tracks and mix; range=all
lufs=-16                 loudness of each file; lufs=off
peak=-1                  the highest true peak; alone, brings it there; peak=off";

impl Export {
    /// These options with some changed, as they are written on a command line.
    pub fn with(mut self, words: &[String]) -> Result<Self> {
        for w in words {
            let Some((key, value)) = w.split_once('=') else {
                self.what = match w.as_str() {
                    "markers" => What::Markers,
                    "tracks" => What::Tracks,
                    "mix" => What::Mix,
                    _ => bail!("{w}: no such option\n\n{WORDS}"),
                };
                continue;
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
                "tracks" => self.tracks = names(value),
                "markers" => self.markers = names(value),
                "kept" => self.kept = on()?,
                "folder" => self.folder = value.into(),
                "name" => self.name = value.into(),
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
                "range" if value == "all" => self.range = None,
                "range" => {
                    let ends = value.split_once('-');
                    let ends = ends.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
                    self.range = Some(ends.context("range: like 1.5-12")?);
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
        let name = self.name.trim().replace(' ', "_");
        if !name.is_empty() {
            check_id(&name)?;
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
        if self.range.is_some_and(|(a, b)| !(a >= 0.0 && b > a)) {
            bail!("the end of the range is before its start");
        }
        Ok(())
    }

    /// The tracks in it.
    pub fn tracks(&self, project: &Project) -> Vec<usize> {
        let named = |t: &Track| self.tracks.iter().any(|n| same(n, &t.name));
        let wanted = |i: &usize| {
            let t = &project.tracks[*i];
            if self.tracks.is_empty() {
                !t.mute
            } else {
                named(t)
            }
        };
        (0..project.tracks.len()).filter(wanted).collect()
    }

    /// The tracks in it with a sound on them.
    fn sounding(&self, project: &Project) -> Vec<usize> {
        let mut all = self.tracks(project);
        let on = |t: usize| {
            let clip = |c: &Clip| project.track(&c.track) == Some(t);
            project.clips.iter().any(|c| clip(c) && heard(c))
        };
        all.retain(|t| on(*t));
        all
    }

    /// The clips of those tracks that are in a marker.
    fn within(&self, project: &Project, marker: usize) -> Vec<usize> {
        let (m, tracks) = (&project.markers[marker], self.tracks(project));
        let on = |i: &usize| {
            let c = &project.clips[*i];
            let there = project.span(*i);
            heard(c)
                && there.is_some_and(|(a, b)| a < m.end - 1e-6 && b > m.start + 1e-6)
                && project.track(&c.track).is_some_and(|t| tracks.contains(&t))
        };
        (0..project.clips.len()).filter(on).collect()
    }

    /// The markers that would become files.
    pub fn markers(&self, project: &Project) -> Vec<usize> {
        let wanted = |i: &usize| {
            let m = &project.markers[*i];
            (!self.kept || !m.is_line() || m.status == Status::Kept)
                && (self.markers.is_empty() || self.markers.iter().any(|n| m.is(n)))
                && !self.within(project, *i).is_empty()
        };
        (0..project.markers.len()).filter(wanted).collect()
    }

    /// How many files it makes.
    pub fn count(&self, project: &Project) -> usize {
        match self.what {
            What::Markers => self.markers(project).len(),
            What::Tracks => self.sounding(project).len(),
            What::Mix => usize::from(!self.sounding(project).is_empty()),
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn heard(c: &Clip) -> bool {
    !c.mute && c.chosen().is_some()
}

/// `all` is no name in particular.
fn names(value: &str) -> Vec<String> {
    match value {
        "all" => Vec::new(),
        some => some.split(',').map(|s| s.trim().to_owned()).collect(),
    }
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
    name: String,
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
    if let Some(n) = with.tracks.iter().find(|n| project.track(n).is_none()) {
        bail!("no track is called “{n}”");
    }
    if let Some(n) = with.markers.iter().find(|n| project.marker(n).is_none()) {
        bail!("no marker is called “{n}”");
    }
    let of = with.count(project);
    if of == 0 {
        bail!(
            "there is nothing to export: no marker has a kept recording on the tracks that are chosen"
        );
    }
    progress.of.store(of, Ordering::Relaxed);
    let job = Job {
        folder,
        project,
        name: match with.name.trim() {
            "" => name.to_owned(),
            own => own.to_owned(),
        },
        with,
    };
    let one = |made: Result<Made>| {
        progress.done.fetch_add(1, Ordering::Relaxed);
        made
    };
    if with.what == What::Markers {
        return many(&with.markers(project), progress, |m| one(job.marker(m)));
    }
    let every: Vec<usize> = (0..project.clips.len()).collect();
    let ready = many(&every, progress, |i| job.ready(i))?;
    let tracks = with.sounding(project);
    let whole = |tracks: Vec<usize>, name: Option<&str>| {
        let how = job.heard(tracks, name.is_none());
        one(job.whole(&Program::new(project, |i| ready[i].clone(), &how), name))
    };
    match with.what {
        What::Tracks => many(&tracks, progress, |t| {
            whole(vec![t], Some(&project.tracks[t].name))
        }),
        _ => Ok(vec![whole(tracks, None)?]),
    }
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
        let made = Recipe::of(self.project, clip, !self.with.effects).map(|r| {
            let sound = r.make(&*self.sound(&r.file)?);
            sound.with_context(|| self.project.clips[clip].name.clone())
        });
        Ok(made.transpose()?.map(Arc::new))
    }

    fn heard(&self, tracks: Vec<usize>, master: bool) -> Heard {
        Heard {
            tracks: Some(tracks),
            dry: !self.with.effects,
            faders: self.with.faders,
            master: master && self.with.master,
        }
    }

    fn marker(&self, marker: usize) -> Result<Made> {
        let (project, with) = (self.project, self.with);
        let m = &project.markers[marker];
        // Nothing else is there: what comes after is not heard in the echo.
        let mut ready = HashMap::new();
        for i in with.within(project, marker) {
            ready.insert(i, self.ready(i)?);
        }
        let how = self.heard(with.tracks(project), true);
        let program = Program::new(project, |i| ready.get(&i).cloned().flatten(), &how);
        let to = match with.tail && program.end_secs() <= m.end + 1e-3 {
            true => program.rung_secs().max(m.end),
            false => m.end,
        };
        let ending = with.format.unwrap_or(m.format()).ending();
        self.write(&format!("{}.{ending}", m.id()), program.render(m.start, to))
    }

    fn whole(&self, program: &Program, track: Option<&str>) -> Result<Made> {
        let end = match self.with.tail {
            true => program.rung_secs(),
            false => program.end_secs(),
        };
        let (from, to) = self.with.range.unwrap_or((0.0, end));
        if from >= end {
            bail!("the range begins after the end, {end:.1} s");
        }
        let sound = program.render(from, to.min(program.rung_secs()));
        let ending = self.with.format.unwrap_or_default().ending();
        let name = match track {
            Some(t) => format!("{} {t}.{ending}", self.name),
            None => format!("{}.{ending}", self.name),
        };
        self.write(&name, sound)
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
        let file = create(&dir, "P", Start::Audio(&wav)).unwrap();
        let mut s = Session::open(&file).unwrap();
        s.project.add_track("Two").unwrap();
        s.import(&wav, "Two", 1.0).unwrap();
        s.project.add_marker("b", "Two", (1.0, 3.0)).unwrap();
        let export = |words: &str| {
            let words: Vec<String> = words.split_whitespace().map(Into::into).collect();
            let with = Export::default().with(&words)?;
            run(s.folder(), "P", &s.project, &with, &Progress::default())
        };

        let clips = export("markers lufs=-16 format=flac rate=44100").unwrap();
        assert_eq!(clips.len(), 2);
        let back = decode_file(&clips[0].file, &|_| {}).unwrap();
        assert_eq!((back.sample_rate(), back.channels.len()), (44_100, 1));
        assert!((back.info.duration_secs() - 2.0).abs() < 0.001);
        let ch: Vec<&[f32]> = back.channels.iter().map(Vec::as_slice).collect();
        let lufs = compute_stats(&ch, 44_100).unwrap().integrated_lufs;
        assert!((lufs + 16.0).abs() < 0.1, "{lufs}");
        assert!((clips[0].lufs.unwrap() + 16.0).abs() < 0.1);

        // As loud as its peaks allow, and it says so.
        let held = export("markers=a tracks=two lufs=-3 peak=-6").unwrap();
        assert_eq!(held.len(), 1);
        assert!((held[0].true_peak_dbtp + 6.0).abs() < 0.1 && held[0].note.is_some());

        assert!(held[0].file.ends_with("export/a.wav") && (held[0].secs - 2.0).abs() < 0.001);

        let mix = export("mix bits=24 name=All").unwrap();
        assert!(mix[0].file.ends_with("export/All.wav") && (mix[0].secs - 3.0).abs() < 0.001);
        let part = export("mix range=1-2.5").unwrap();
        assert!((part[0].secs - 1.5).abs() < 0.001);
        let tracks = export("tracks tracks=Two channels=mono").unwrap();
        assert!(tracks[0].file.ends_with("export/P Two.wav"));

        for bad in [
            "markers=nope",
            "tracks=nope",
            "bits=12",
            "range=3-1",
            "loud=1",
            "lufs=9",
        ] {
            assert!(export(bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
