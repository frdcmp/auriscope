//! Projects: tracks with their effects, the clips on them, and the folder
//! everything of a project is in.
//!
//! ```text
//! Orc voices/
//!   Orc voices.auri       tracks, effects, clips and how they are cut, markers
//!   Orc voices v01.auri   as it was once, kept by a person
//!   backups/              as it was, kept by itself, and thinned out with time
//!   data/
//!     raw/                the recordings, the notes, and the sounds that were brought in
//!       references/       what the lines are to sound like
//!     imported/scripts/   the spreadsheets, as they came
//!     imported/effects/   what the effects work with: models of amps, cabinets
//!     imported/instruments/  how the instruments are set
//!     extracted/audio/    what was exported, unless another folder was asked for
//!     extracted/scripts/  the lines as spreadsheets
//! ```
//!
//! What the project needs is copied into its folder, and it names nothing out of
//! it: the folder can be moved, and still opens. What is in `raw` never changes.
//!
//! The `.auri` file is TOML. A person may read it, and a program may write it:
//! an open window follows what is written.
//!
//! A marker is a stretch of the timeline with the name of a file: it is what an
//! export makes of the tracks that are chosen. The lines of a spreadsheet become
//! markers, still to be recorded, on the track of who says them, and from then on
//! are the project's: the spreadsheet can be read again, and can be written.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::audio::decoder::write_wav_i24;
use crate::audio::{Format, decode_file};
use crate::edit::{Edit, Piece};
use crate::effects::{self, Effect};
use crate::export::Export;
use crate::instrument::Instrument;
use crate::midi::{Score, is_midi};
use crate::sheet::{self, Line};
use crate::take::check_id;
use crate::tempo::Tempo;

pub const EXTENSION: &str = "auri";
const BACKUPS: &str = "backups";
const RAW: &str = "data/raw";
const REFERENCES: &str = "data/raw/references";
const SCRIPTS: &str = "data/imported/scripts";
const EFFECT_FILES: &str = "data/imported/effects";
const INSTRUMENT_FILES: &str = "data/imported/instruments";
pub const EXTRACTED: &str = "data/extracted/audio";
const EXTRACTED_SCRIPTS: &str = "data/extracted/scripts";
/// Of the file. A project with another number is not opened.
const FORMAT: u32 = 5;
/// Between one clip and the next, when they are put one after the other.
pub const GAP: f64 = 0.4;
pub const FIRST_TRACK: &str = "Track 1";
pub const MASTER: &str = "Master";
/// What the lines of a script are to sound like is called this, and the line.
pub const REFERENCE: &str = "Reference";

pub const VOLUME: (f32, f32) = (-60.0, 12.0);
/// Of a track on the screen.
pub const HEIGHT: (f32, f32) = (34.0, 1000.0);

/// How loud a track is whose first sound was brought in, in dB.
pub const IMPORTED: f32 = -8.0;

const COLOURS: [&str; 8] = [
    "#62d08c", "#c792ea", "#6eaafa", "#f5be5a", "#7fd1d8", "#f08a8a", "#a8c46a", "#e79ac7",
];

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Of a new project, unless another is asked for.
pub fn usual_rate() -> u32 {
    48_000
}

fn check_rate(hz: u32) -> Result<()> {
    if !(8_000..=192_000).contains(&hz) {
        bail!("sample_rate goes from 8000 to 192000");
    }
    Ok(())
}

fn usual<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub format: u32,
    /// Everything is mixed at this rate. The recordings stay at their own: they
    /// are brought to this one as they are made ready, so it can be changed at
    /// any time and nothing is lost.
    #[serde(default = "usual_rate")]
    pub sample_rate: u32,
    /// The spreadsheets its lines came from, the last one last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<PathBuf>,

    /// Only of a copy: when it was kept, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,

    /// A clip that gets longer moves the ones after it.
    #[serde(default)]
    pub ripple: bool,
    #[serde(default, skip_serializing_if = "usual")]
    pub tempo: Tempo,
    /// The part that is played again and again.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub around: Option<Loop>,
    /// What it was exported with last.
    #[serde(default, skip_serializing_if = "usual")]
    pub export: Export,
    /// How many tracks are over the master in the list; none: all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_at: Option<usize>,
    #[serde(default = "master")]
    pub master: Track,

    #[serde(default, rename = "track")]
    pub tracks: Vec<Track>,
    #[serde(default, rename = "clip")]
    pub clips: Vec<Clip>,
    #[serde(default, rename = "marker", skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// The parts of a song, the first one first.
    #[serde(default, rename = "section", skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
}

/// From where to where, in seconds. Off, it is only kept.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loop {
    pub from: f64,
    pub to: f64,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// In the time of the place: `2026-12-28 14:05:09`.
    pub at: String,
    #[serde(default)]
    pub note: String,
}

/// The project as it was once. What is in `raw` never changes, so the file alone
/// is all of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// Of its file, without the ending.
    pub name: String,
    pub at: String,
    pub note: String,
    /// Kept by a person, for good; else by itself.
    pub version: bool,
    #[serde(skip)]
    pub file: PathBuf,
}

/// Of the copies kept by themselves: the last ones, and of the days before the
/// last of each.
const LAST: usize = 20;
const DAYS: usize = 30;

fn master() -> Track {
    Track {
        stereo: true,
        ..Track::new(MASTER, "")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    #[serde(default)]
    pub name: String,
    /// `#62d08c`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub colour: String,
    /// Other tracks go through it, and nothing is on it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub group: bool,
    /// Other tracks are in it, to be seen and hidden, muted and heard alone together.
    /// No sound goes through it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub folder: bool,
    /// What is in it is not seen.
    #[serde(default, skip_serializing_if = "is_false")]
    pub closed: bool,
    /// The folder it is in; empty: in none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inside: String,
    /// The group it goes to; empty: the master.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// Two channels: it records both, and its clips keep theirs. Otherwise it
    /// records one, and what it plays is one. Of a group and of the master: what
    /// comes out.
    #[serde(default)]
    pub stereo: bool,
    /// What it records from, counted from 1: that input of the microphone, or with
    /// two channels the pair it is in. Left out: the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<usize>,
    /// What plays the notes that are on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Instrument>,
    #[serde(default)]
    pub volume_db: f32,
    /// From -1, left, to 1.
    #[serde(default)]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    /// What is recorded goes on it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub armed: bool,
    /// Off: none of its effects does anything.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub effects_on: bool,
    /// How tall it is on the screen, in pixels, when somebody has said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// What its lines are to sound like is not seen under its clips.
    #[serde(default, skip_serializing_if = "is_false")]
    pub references_folded: bool,
    #[serde(
        default,
        rename = "effect",
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "effects::read_chain"
    )]
    pub effects: Vec<Effect>,
}

/// The two inputs one of them is among, from 1: 1 and 2, 3 and 4.
pub fn pair(input: usize) -> Vec<usize> {
    let first = input.saturating_sub(1) / 2 * 2 + 1;
    vec![first, first + 1]
}

impl Track {
    /// The inputs it records from, when they were chosen.
    pub fn inputs(&self) -> Option<Vec<usize>> {
        let input = self.input?;
        Some(if self.stereo {
            pair(input)
        } else {
            vec![input]
        })
    }

    /// Clips and markers can be on it.
    pub fn holds(&self) -> bool {
        !self.group && !self.folder
    }

    fn new(name: &str, colour: &str) -> Self {
        Self {
            name: name.into(),
            colour: colour.into(),
            group: false,
            folder: false,
            closed: false,
            inside: String::new(),
            output: String::new(),
            stereo: false,
            input: None,
            instrument: None,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            effects_on: true,
            height: None,
            references_folded: false,
            effects: Vec::new(),
        }
    }

    /// Its effects, when they are heard.
    pub fn chain(&self) -> &[Effect] {
        if self.effects_on { &self.effects } else { &[] }
    }

    fn check(&self) -> Result<()> {
        let (low, high) = VOLUME;
        if !(low..=high).contains(&self.volume_db) {
            bail!("volume_db goes from {low} to {high}");
        }
        if !(-1.0..=1.0).contains(&self.pan) {
            bail!("pan goes from -1 to 1");
        }
        let (low, high) = HEIGHT;
        if self.height.is_some_and(|h| !(low..=high).contains(&h)) {
            bail!("height goes from {low} to {high}");
        }
        Ok(())
    }
}

/// A sound on a track.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub name: String,
    pub track: String,
    /// Where it begins, in seconds from the start of the project.
    #[serde(default)]
    pub start: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    /// Which of its recordings is on the track, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<usize>,
    /// Effects of its own, before the track's.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub effects_on: bool,
    #[serde(
        default,
        rename = "effect",
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "effects::read_chain"
    )]
    pub effects: Vec<Effect>,
    #[serde(default, rename = "recording", skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Take>,
}

/// A part of a song, of all tracks: a verse, a chorus. It goes on until the next one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub name: String,
    pub start: f64,
}

/// A stretch of the timeline that becomes a file.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// The file: `ORC/Halt.wav`. The ending is its format.
    pub file: String,
    pub start: f64,
    pub end: f64,
    /// Where it is recorded.
    pub track: String,
    /// What the script it came with called it; empty: it came with none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub direction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_secs: Option<f64>,
    /// What it is to sound like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<Reference>,
}

/// A sound to imitate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// From the project's folder.
    pub file: PathBuf,
    pub secs: f64,
}

/// One recording of a clip, and how it is cut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    /// From the project's folder.
    pub file: PathBuf,
    /// How long it is; measured when it is left out.
    #[serde(default)]
    pub secs: f64,
    /// What is heard of it, and where; left out, all of it.
    #[serde(default, rename = "piece", skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
}

impl Take {
    pub fn edit(&self) -> Edit {
        match self.pieces.is_empty() {
            true => Edit::span(0.0, self.secs, 0.0),
            false => Edit::checked(self.pieces.clone(), self.secs),
        }
    }
}

impl Clip {
    fn new(name: String, track: &str, start: f64) -> Self {
        Self {
            name,
            track: track.to_owned(),
            start,
            effects_on: true,
            ..Self::default()
        }
    }

    /// The recording that is on the track.
    pub fn chosen(&self) -> Option<&Take> {
        self.takes.get(self.take?.checked_sub(1)?)
    }

    /// What it is called where it is seen: as its recording, or as somebody has
    /// named it.
    pub fn shown(&self) -> String {
        let stem = |t: &Take| Some(t.file.file_stem()?.to_string_lossy().into_owned());
        let own = self.takes.iter().filter_map(stem).any(|n| n == self.name);
        let now = self.chosen().filter(|_| own).and_then(stem);
        now.unwrap_or_else(|| self.name.clone())
    }

    /// It has notes, and its track's instrument plays them.
    pub fn is_midi(&self) -> bool {
        self.chosen().is_some_and(|t| is_midi(&t.file))
    }

    pub fn chosen_mut(&mut self) -> Option<&mut Take> {
        self.takes.get_mut(self.take?.checked_sub(1)?)
    }

    pub fn chain(&self) -> &[Effect] {
        if self.effects_on { &self.effects } else { &[] }
    }
}

/// The name of a file without its ending.
fn id(file: &str) -> &str {
    Format::split(file).map_or(file, |s| s.0)
}

impl Marker {
    /// Its name without the ending: two of a track never have the same.
    pub fn id(&self) -> &str {
        id(&self.file)
    }

    pub fn format(&self) -> Format {
        let of = Format::split(&self.file).ok().and_then(|s| s.1);
        of.unwrap_or_default()
    }

    pub fn is(&self, name: &str) -> bool {
        same(&self.file, name) || same(self.id(), name)
    }

    /// By its name, or that after its track's.
    pub fn is_there(&self, name: &str) -> bool {
        let own = name
            .get(..self.track.len())
            .filter(|t| same(t, &self.track));
        let own = own.and_then(|t| name[t.len()..].strip_prefix('/'));
        self.is(name) || own.is_some_and(|n| self.is(n))
    }

    pub fn is_line(&self) -> bool {
        !self.line.is_empty()
    }

    /// How long it is, before there is anything of it.
    fn expected(&self) -> f64 {
        self.max_secs
            .or_else(|| self.min_secs.map(|m| m * 1.5))
            .or_else(|| sheet::guess_secs(&self.text))
            .unwrap_or(2.0)
    }
}

/// The name of a marker without the folder, when that is called as its track.
pub fn bare<'a>(track: &str, name: &'a str) -> &'a str {
    let own = name.split_once('/').filter(|(f, _)| same(f, track));
    own.map_or(name, |(_, name)| name)
}

/// How much two stretches have in common.
fn shared(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.1.min(b.1) - a.0.max(b.0)
}

/// Whose effects.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rack {
    #[default]
    Track,
    Clip,
    Master,
}

/// A list of effects as it is changed, and whether it is heard.
pub struct Chain<'a> {
    pub on: &'a mut bool,
    pub effects: &'a mut Vec<Effect>,
}

macro_rules! chain_of {
    ($of:expr) => {{
        let of = $of;
        Chain {
            on: &mut of.effects_on,
            effects: &mut of.effects,
        }
    }};
}

fn same(a: &str, b: &str) -> bool {
    // Nearly every name is ASCII, and this is asked for every clip of every marker.
    a.eq_ignore_ascii_case(b)
        || !(a.is_ascii() && b.is_ascii()) && a.to_lowercase() == b.to_lowercase()
}

impl Project {
    pub fn new() -> Self {
        Self {
            format: FORMAT,
            sample_rate: usual_rate(),
            scripts: Vec::new(),
            kept: None,
            ripple: false,
            tempo: Tempo::default(),
            around: None,
            export: Export::default(),
            master_at: None,
            master: master(),
            tracks: Vec::new(),
            clips: Vec::new(),
            markers: Vec::new(),
            sections: Vec::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Which {
            format: Option<u32>,
        }
        let which: Which = toml::from_str(text)?;
        if which.format != Some(FORMAT) {
            bail!("this project was not made with this version of Auriscope (format = {FORMAT})");
        }
        let project: Self = toml::from_str(text)?;
        project.check()?;
        Ok(project)
    }

    /// What would not work, said by name.
    pub fn check(&self) -> Result<()> {
        check_rate(self.sample_rate)?;
        self.tempo.check()?;
        let right = |l: &Loop| l.from >= 0.0 && l.to > l.from && l.to.is_finite();
        if !self.around.as_ref().is_none_or(right) {
            bail!("a loop goes from a time to a later one");
        }
        let right = |s: &Section| s.start >= 0.0 && s.start.is_finite() && !s.name.is_empty();
        if !self.sections.iter().all(right) || !self.sections.is_sorted_by(|a, b| a.start < b.start)
        {
            bail!("a section has a name and a start, and comes after the one before it");
        }
        let takes = self.clips.iter().flat_map(|c| &c.takes).map(|t| &t.file);
        let refers = self.markers.iter().filter_map(|m| m.reference.as_ref());
        let files = takes.chain(refers.map(|r| &r.file)).chain(&self.scripts);
        for f in files {
            if !f.components().all(|c| matches!(c, Component::Normal(_))) {
                bail!("{} is not in the project's folder", f.display());
            }
        }
        self.master.check().context(MASTER)?;
        for (i, t) in self.tracks.iter().enumerate() {
            t.check().with_context(|| format!("track “{}”", t.name))?;
            if t.name.trim().is_empty() || same(&t.name, MASTER) {
                bail!("a track can't be called “{}”", t.name);
            }
            if self.tracks[..i].iter().any(|o| same(&o.name, &t.name)) {
                bail!("two tracks are called “{}”", t.name);
            }
        }
        self.check_groups()?;
        for (i, c) in self.clips.iter().enumerate() {
            let check = || -> Result<()> {
                check_id(&c.name)?;
                if self.track(&c.track).is_none() {
                    bail!("there is no track “{}”", c.track);
                }
                if !c.start.is_finite() || c.start < 0.0 {
                    bail!("start is a number of seconds from 0");
                }
                if c.take.is_some() && c.chosen().is_none() {
                    bail!("take goes from 1 to its recordings, {}", c.takes.len());
                }
                Ok(())
            };
            check().with_context(|| format!("clip “{}”", c.name))?;
            if self.clips[..i].iter().any(|o| same(&o.name, &c.name)) {
                bail!("two clips are called “{}”", c.name);
            }
        }
        for (i, m) in self.markers.iter().enumerate() {
            let check = || -> Result<()> {
                check_id(Format::split(&m.file)?.0)?;
                if self.track(&m.track).is_none() {
                    bail!("there is no track “{}”", m.track);
                }
                if !(m.start >= 0.0 && m.end > m.start && m.end.is_finite()) {
                    bail!("start and end are seconds from 0, one after the other");
                }
                Ok(())
            };
            check().with_context(|| format!("marker “{}”", m.file))?;
            let mut others = self.markers[..i].iter();
            if others.any(|o| same(&o.track, &m.track) && same(o.id(), m.id())) {
                bail!("two markers of “{}” are called “{}”", m.track, m.id());
            }
        }
        Ok(())
    }

    // ---- groups ------------------------------------------------------------

    /// What can't be of a group, and where the tracks go.
    pub fn check_groups(&self) -> Result<()> {
        let groups = self.tracks.iter().filter(|t| t.group);
        for t in groups.chain([&self.master]) {
            if let Some(e) = t.effects.iter().find(|e| e.whole()) {
                bail!("{}", not_on_group(e.kind.label));
            }
        }
        for t in self.tracks.iter().filter(|t| !t.holds()) {
            let clip = self.clips.iter().any(|c| same(&c.track, &t.name));
            let sounds = t.volume_db != 0.0 || t.pan != 0.0 || t.instrument.is_some();
            let sounds = t.folder && (sounds || !t.effects.is_empty() || t.group);
            if clip || sounds || self.markers.iter().any(|m| same(&m.track, &t.name)) {
                bail!("{}", nothing_on(t));
            }
        }
        for (i, t) in self.tracks.iter().enumerate() {
            if !t.inside.is_empty() && self.folder_of(i).is_none() {
                bail!("“{}” is in “{}”, that is not a folder", t.name, t.inside);
            }
            if self.folders(i).len() >= self.tracks.len() {
                bail!("“{}” would be in itself", t.name);
            }
        }
        for (i, t) in self.tracks.iter().enumerate() {
            let to = self.output(i);
            if !t.output.is_empty() && !to.is_some_and(|g| self.tracks[g].group) {
                bail!("“{}” goes to “{}”, that is not a group", t.name, t.output);
            }
            // As many steps as there are tracks: it goes round.
            if self.above(i).len() >= self.tracks.len() {
                bail!("“{}” would go into itself", t.name);
            }
        }
        Ok(())
    }

    /// The group a track goes to; none: the master.
    pub fn output(&self, track: usize) -> Option<usize> {
        let to = &self.tracks.get(track)?.output;
        self.track(to).filter(|_| !to.is_empty())
    }

    /// The groups it goes through, one after the other.
    pub fn above(&self, track: usize) -> Vec<usize> {
        let next = std::iter::successors(self.output(track), |g| self.output(*g));
        next.take(self.tracks.len()).collect()
    }

    /// All that goes through a group, other groups too.
    pub fn below(&self, group: usize) -> Vec<usize> {
        let through = |i: &usize| self.above(*i).contains(&group);
        (0..self.tracks.len()).filter(through).collect()
    }

    /// Adds a group; its number.
    pub fn add_group(&mut self, name: &str) -> Result<usize> {
        let new = self.add_track(name)?;
        let t = &mut self.tracks[new];
        (t.group, t.stereo) = (true, true);
        Ok(new)
    }

    /// Where a track goes: a group, or the master.
    pub fn route(&mut self, track: usize, to: &str) -> Result<()> {
        let to = match same(to, MASTER) {
            true => String::new(),
            false => {
                let g = self.track(to).filter(|g| self.tracks[*g].group);
                let g = g.with_context(|| format!("no group is called “{to}”"))?;
                if g == track || self.below(track).contains(&g) {
                    bail!("“{}” would go into itself", self.tracks[track].name);
                }
                self.tracks[g].name.clone()
            }
        };
        self.tracks[track].output = to;
        self.check_groups()
    }

    // ---- tracks ------------------------------------------------------------

    pub fn track(&self, name: &str) -> Option<usize> {
        self.tracks.iter().position(|t| same(&t.name, name))
    }

    pub fn track_of(&self, clip: usize) -> Option<&Track> {
        self.track(&self.clips.get(clip)?.track)
            .map(|t| &self.tracks[t])
    }

    /// Adds a track; its number.
    pub fn add_track(&mut self, name: &str) -> Result<usize> {
        let name = name.trim();
        if name.is_empty() || same(name, MASTER) || self.track(name).is_some() {
            bail!("a track can't be called “{name}”, or there is one already");
        }
        let free = |c: &&&str| self.tracks.iter().all(|t| t.colour != **c);
        let next = COLOURS[self.tracks.len() % COLOURS.len()];
        let colour = COLOURS.iter().find(free).copied().unwrap_or(next);
        self.tracks.push(Track::new(name, colour));
        Ok(self.tracks.len() - 1)
    }

    /// The tracks as they are listed, with the master among them: it is the
    /// number after the last.
    pub fn listed(&self) -> Vec<usize> {
        let master = self.tracks.len();
        let mut all: Vec<_> = (0..master).collect();
        all.insert(self.master_at.map_or(master, |at| at.min(master)), master);
        all
    }

    /// To another place of the list, from 0; its number then. A folder goes with all
    /// that is in it, and what is put among the tracks of a folder is in it.
    pub fn move_track(&mut self, track: usize, to: usize) -> Result<usize> {
        let many = self.tracks.len() + 1;
        if to >= many {
            bail!("there are {many} tracks, with the master");
        }
        if track >= many {
            bail!("there is no such track");
        }
        let (others, at) = self.without(track, to);
        let inside = self.goes_into(track, &others, at);
        self.put_at(track, others, at, inside)
    }

    /// The folder a track would be in, at that place of the list.
    pub fn inside_there(&self, track: usize, to: usize) -> Option<usize> {
        let (others, at) = self.without(track, to);
        self.goes_into(track, &others, at)
    }

    /// The list without a track and what is in it, and where a place is then.
    fn without(&self, track: usize, to: usize) -> (Vec<usize>, usize) {
        let own = self.within(track);
        let mut rest = self.listed();
        rest.retain(|i| *i != track);
        let stays = |i: &usize| !own.contains(i);
        let at = rest.iter().take(to).filter(|i| stays(i)).count();
        rest.retain(stays);
        (rest, at)
    }

    fn goes_into(&self, track: usize, others: &[usize], at: usize) -> Option<usize> {
        let before = *others.get(at.checked_sub(1)?)?;
        // The master is in none.
        let (t, _) = (self.tracks.get(before)?, self.tracks.get(track)?);
        if t.folder && !t.closed {
            return Some(before);
        }
        let own = self.folders(track);
        let after = others.get(at).map_or(Vec::new(), |i| self.folders(*i));
        // At the end of a folder, what was in it still is; another is after it.
        let mut around = self.folders(before).into_iter();
        around.find(|f| after.contains(f) || own.contains(f))
    }

    fn put_at(
        &mut self,
        track: usize,
        mut others: Vec<usize>,
        at: usize,
        inside: Option<usize>,
    ) -> Result<usize> {
        let mut own = vec![track];
        own.extend(self.within(track));
        others.splice(at..at, own);
        let inside = inside.map_or(String::new(), |f| self.tracks[f].name.clone());
        if let Some(t) = self.tracks.get_mut(track) {
            t.inside = inside;
        }
        let mut all = Vec::new();
        self.gather(&others, None, &mut all);
        let master = self.tracks.len();
        let at = all.iter().position(|i| *i == master);
        // The last stays the last when others are added.
        self.master_at = at.filter(|at| *at < master);
        all.retain(|i| *i != master);
        self.tracks = all.iter().map(|i| self.tracks[*i].clone()).collect();
        Ok(all.iter().position(|i| *i == track).unwrap_or(master))
    }

    /// Each folder, and right under it what is in it.
    fn gather(&self, listed: &[usize], inside: Option<usize>, all: &mut Vec<usize>) {
        for &i in listed.iter().filter(|i| self.folder_of(**i) == inside) {
            all.push(i);
            if self.tracks.get(i).is_some_and(|t| t.folder) {
                self.gather(listed, Some(i), all);
            }
        }
    }

    // ---- folders -----------------------------------------------------------

    /// The folder a track is in.
    pub fn folder_of(&self, track: usize) -> Option<usize> {
        let of = &self.tracks.get(track)?.inside;
        let of = self.track(of).filter(|_| !of.is_empty());
        of.filter(|f| self.tracks[*f].folder)
    }

    /// The folders it is in, the nearest first.
    pub fn folders(&self, track: usize) -> Vec<usize> {
        let next = std::iter::successors(self.folder_of(track), |f| self.folder_of(*f));
        next.take(self.tracks.len()).collect()
    }

    /// All that is in a folder, and in those in it.
    pub fn within(&self, folder: usize) -> Vec<usize> {
        let inside = |i: &usize| self.folders(*i).contains(&folder);
        (0..self.tracks.len()).filter(inside).collect()
    }

    /// It is in a folder that is closed.
    pub fn hidden(&self, track: usize) -> bool {
        self.folders(track).iter().any(|f| self.tracks[*f].closed)
    }

    pub fn add_folder(&mut self, name: &str) -> Result<usize> {
        let new = self.add_track(name)?;
        self.tracks[new].folder = true;
        Ok(new)
    }

    /// Into a folder, after what is there, or out of all of them. Its number then.
    pub fn put_in(&mut self, track: usize, folder: Option<usize>) -> Result<usize> {
        if let Some(f) = folder {
            if !self.tracks[f].folder {
                bail!("“{}” is not a folder", self.tracks[f].name);
            }
            if f == track || self.within(track).contains(&f) {
                bail!("“{}” would be in itself", self.tracks[track].name);
            }
        }
        // Out: under the outermost one.
        let Some(near) = folder.or_else(|| self.folders(track).pop()) else {
            return Ok(track);
        };
        let (others, _) = self.without(track, 0);
        let there = |i: &usize| *i == near || self.folders(*i).contains(&near);
        let last = others.iter().rposition(there);
        self.put_at(track, others.clone(), last.map_or(0, |l| l + 1), folder)
    }

    /// An effect that is heard and can't work: whose it is, and why. `home`: the
    /// folder of the project.
    pub fn effect_trouble(&self, home: &Path) -> Option<String> {
        let tracks = self.tracks.iter().chain([&self.master]);
        let tracks = tracks.map(|t| (&t.name, t.chain()));
        let clips = self.clips.iter().map(|c| (&c.name, c.chain()));
        let mut all = tracks.chain(clips);
        all.find_map(|(name, chain)| {
            let on = chain.iter().filter(|e| e.on);
            let why = on.map(|e| e.at_home(home).trouble()).find_map(|w| w)?;
            Some(format!("{name}: {why}"))
        })
    }

    /// `like`: `Track`, `Group`.
    pub fn free_track_name(&self, like: &str) -> String {
        let named = (1..).map(|n| format!("{like} {n}"));
        let mut free = named.filter(|n| self.track(n).is_none());
        free.next().unwrap_or_default()
    }

    /// The track with this name, made if there is none.
    fn track_called(&mut self, name: &str) -> String {
        match self.track(name) {
            Some(t) => self.tracks[t].name.clone(),
            None => {
                self.add_track(name).ok();
                name.to_owned()
            }
        }
    }

    pub fn rename_track(&mut self, track: usize, to: &str) -> Result<()> {
        let to = to.trim();
        let other = self.track(to).is_some_and(|t| t != track);
        if to.is_empty() || same(to, MASTER) || other {
            bail!("a track can't be called “{to}”, or there is one already");
        }
        let from = std::mem::replace(&mut self.tracks[track].name, to.to_owned());
        self.keep_chosen(|p| {
            let clips = p.clips.iter_mut().map(|c| &mut c.track);
            let markers = p.markers.iter_mut().map(|m| &mut m.track);
            for t in clips.chain(markers).filter(|t| same(t, &from)) {
                *t = to.to_owned();
            }
        });
        let into = self.tracks.iter_mut();
        let into = into.flat_map(|t| [&mut t.output, &mut t.inside]);
        for o in into.filter(|o| same(o, &from)) {
            *o = to.to_owned();
        }
        let chosen = self.export.tracks.iter_mut();
        for t in chosen.filter(|t| same(t, &from)) {
            *t = to.to_owned();
        }
        Ok(())
    }

    pub fn set_rate(&mut self, hz: u32) -> Result<()> {
        check_rate(hz)?;
        self.sample_rate = hz;
        Ok(())
    }

    /// Takes a track out, with its clips and markers. What went to a group goes
    /// where the group did, and what was in a folder stays where that was.
    pub fn remove_track(&mut self, track: usize) -> Result<()> {
        if self.only_track(track) {
            bail!("it is the only track");
        }
        let gone = self.tracks.remove(track);
        let at = self.master_at.map(|at| at - usize::from(track < at));
        // Last again when the one under it goes.
        self.master_at = at.filter(|at| *at < self.tracks.len());
        for t in &mut self.tracks {
            if same(&t.output, &gone.name) {
                t.output = gone.output.clone();
            }
            if same(&t.inside, &gone.name) {
                t.inside = gone.inside.clone();
            }
        }
        let gone = gone.name;
        self.clips.retain(|c| !same(&c.track, &gone));
        self.markers.retain(|m| !same(&m.track, &gone));
        Ok(())
    }

    /// There is no other for clips.
    pub fn only_track(&self, track: usize) -> bool {
        let mut others = self.tracks.iter().enumerate();
        self.tracks[track].holds() && !others.any(|(i, t)| i != track && t.holds())
    }

    /// The effects of a track, of a clip, by its place, or of the master.
    pub fn chain(&mut self, rack: &Rack, i: usize) -> Option<Chain<'_>> {
        Some(match rack {
            Rack::Track => chain_of!(self.tracks.get_mut(i)?),
            Rack::Clip => chain_of!(self.clips.get_mut(i)?),

            Rack::Master => chain_of!(&mut self.master),
        })
    }

    // ---- clips -------------------------------------------------------------

    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| same(&c.name, name))
    }

    /// How long a clip is on the track: its cut, and what its effects make of
    /// it. Without what rings after.
    pub fn long(&self, clip: usize) -> f64 {
        let c = &self.clips[clip];
        let Some(take) = c.chosen() else { return 0.0 };
        let edit = take.edit();
        let track = self.track_of(clip).map_or(&[][..], Track::chain);
        (edit.end() - edit.start()) * effects::times(c.chain()) * effects::times(track)
    }

    /// Where a clip is; `None` when nothing is recorded.
    pub fn span(&self, clip: usize) -> Option<(f64, f64)> {
        let c = self.clips.get(clip)?;
        c.chosen()?;
        Some((c.start, c.start + self.long(clip)))
    }

    /// Notes go by the beats, and with another tempo they are elsewhere. Sounds stay
    /// where they are.
    pub fn set_bpm(&mut self, bpm: f64) -> Result<()> {
        let new = Tempo { bpm, ..self.tempo };
        new.check()?;
        let by = self.tempo.bpm / bpm;
        self.tempo = new;
        // It goes around the same bars.
        if let Some(l) = &mut self.around {
            (l.from, l.to) = (l.from * by, l.to * by);
        }
        for s in &mut self.sections {
            s.start *= by;
        }
        for c in self.clips.iter_mut().filter(|c| c.is_midi()) {
            c.start *= by;
            for t in c.takes.iter_mut().filter(|t| is_midi(&t.file)) {
                t.secs *= by;
                for p in &mut t.pieces {
                    for v in [
                        &mut p.from,
                        &mut p.to,
                        &mut p.at,
                        &mut p.fade_in,
                        &mut p.fade_out,
                    ] {
                        *v *= by;
                    }
                }
            }
        }
        Ok(())
    }

    /// Where the last sound ends.
    pub fn end(&self) -> f64 {
        let ends = (0..self.clips.len()).filter_map(|i| self.span(i));
        ends.map(|s| s.1).fold(0.0, f64::max)
    }

    /// Where something new goes on a track, after everything there is on it.
    /// Each track goes by itself, from the start.
    fn next_place(&self, track: &str) -> f64 {
        let markers = self.markers.iter().filter(|m| same(&m.track, track));
        let clips = (0..self.clips.len()).filter(|i| same(&self.clips[*i].track, track));
        let ends = clips.filter_map(|i| self.span(i)).map(|s| s.1);
        match markers.map(|m| m.end).chain(ends).fold(0.0, f64::max) {
            0.0 => 0.0,
            end => end + GAP,
        }
    }

    /// `line_1`, `line_2`…: a name nothing has.
    pub fn free_name(&self, base: &str) -> String {
        let base = base.trim_end_matches(|c: char| c.is_ascii_digit());
        let base = base.trim_end_matches('_');
        let named = (1..).map(|n| format!("{base}_{n}"));
        let mut free = named.filter(|n| self.clip(n).is_none() && self.marker(n).is_none());
        free.next().unwrap_or_default()
    }

    /// The name itself, when no clip has it.
    fn clip_name(&self, name: &str) -> String {
        match self.clip(name) {
            None => name.to_owned(),
            Some(_) => self.free_name(name),
        }
    }

    // ---- sections ----------------------------------------------------------

    /// Where one is. The last one goes on to the end, in whole bars.
    pub fn section(&self, i: usize) -> Option<(f64, f64)> {
        let from = self.sections.get(i)?.start;
        let to = self.sections.get(i + 1).map_or_else(
            || {
                let end = self.tempo.whole_bars(self.end());
                let some = from + self.tempo.bar() * 4.0;
                if end > from + 1e-3 { end } else { some }
            },
            |next| next.start,
        );
        Some((from, to))
    }

    pub fn section_called(&self, name: &str) -> Option<usize> {
        self.sections.iter().position(|s| same(&s.name, name))
    }

    /// Verse 1 and Verse 2 have the same one.
    pub fn section_colour(&self, i: usize) -> &'static str {
        let kind = |s: &Section| {
            let own = s
                .name
                .trim_end_matches(|c: char| c.is_numeric() || c.is_whitespace());
            own.to_lowercase()
        };
        let mut kinds: Vec<String> = Vec::new();
        for s in self.sections.iter().take(i + 1) {
            let k = kind(s);
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        let own = self.sections.get(i).map(kind);
        let at = kinds.iter().position(|k| Some(k) == own.as_ref());
        COLOURS[(at.unwrap_or(0) + 2) % COLOURS.len()]
    }

    /// From there on; what was there before goes on until it.
    pub fn add_section(&mut self, name: Option<&str>, start: f64) -> Result<usize> {
        let start = start.max(0.0);
        if self.sections.iter().any(|s| (s.start - start).abs() < 1e-3) {
            bail!("a section starts there already");
        }
        let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => name.to_owned(),
            None => (1..)
                .map(|n| format!("Section {n}"))
                .find(|n| self.section_called(n).is_none())
                .unwrap_or_default(),
        };
        let at = self.sections.partition_point(|s| s.start < start);
        self.sections.insert(at, Section { name, start });
        Ok(at)
    }

    pub fn rename_section(&mut self, i: usize, to: &str) -> Result<()> {
        let to = to.trim();
        if to.is_empty() {
            bail!("a section needs a name");
        }
        self.sections[i].name = to.to_owned();
        Ok(())
    }

    /// Its start, between those of the ones beside it.
    pub fn move_section(&mut self, i: usize, to: f64) {
        let before = i.checked_sub(1).map(|b| self.sections[b].start);
        let after = self.sections.get(i + 1).map(|a| a.start);
        let free = before.is_none_or(|b| to > b + 1e-3) && after.is_none_or(|a| to < a - 1e-3);
        if free && to >= 0.0 {
            self.sections[i].start = to;
        }
    }

    // ---- markers -----------------------------------------------------------

    /// By its file, or `TRACK/FILE` when other tracks have one with that name.
    pub fn marker(&self, name: &str) -> Option<usize> {
        let own = self.markers.iter().position(|m| m.is(name));
        own.or_else(|| self.markers.iter().position(|m| m.is_there(name)))
    }

    pub fn marker_on(&self, track: &str, name: &str) -> Option<usize> {
        let is = |m: &Marker| same(&m.track, track) && m.is(name);
        self.markers.iter().position(is)
    }

    /// What finds this one and no other: its file, with the track before it when
    /// others have the same.
    pub fn called(&self, marker: usize) -> String {
        let m = &self.markers[marker];
        let others = self.markers.iter().filter(|o| same(o.id(), m.id()));
        match others.count() {
            0 | 1 => m.file.clone(),
            _ => format!("{}/{}", m.track, m.file),
        }
    }

    /// Whether another marker of a track has this name already. `ORC/Halt` on
    /// the track ORC is its `Halt`.
    fn taken(&self, track: &str, name: &str, but: Option<usize>) -> bool {
        let mut others = self.markers.iter().enumerate();
        others.any(|(i, m)| {
            Some(i) != but && same(&m.track, track) && same(bare(track, m.id()), bare(track, name))
        })
    }

    /// The name itself, or with a number when the track has it.
    fn free_on(&self, track: &str, name: &str, but: Option<usize>) -> String {
        if !self.taken(track, name, but) {
            return name.to_owned();
        }
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let base = base.trim_end_matches('_');
        let mut all = (1..).map(|n| format!("{base}_{n}"));
        all.find(|n| !self.taken(track, n, but)).unwrap_or_default()
    }

    /// A marker goes to another track, with another name if that one has it.
    fn move_to(&mut self, marker: usize, track: &str) {
        let m = &self.markers[marker];
        if same(&m.track, track) {
            return;
        }
        let name = self.free_on(track, m.id(), Some(marker));
        let file = format!("{name}.{}", m.format().ending());
        self.keep_chosen(|p| {
            let m = &mut p.markers[marker];
            (m.file, m.track) = (file, track.to_owned());
        });
    }

    /// The markers chosen for the export still are when their names change.
    fn keep_chosen(&mut self, how: impl FnOnce(&mut Self)) {
        let all = 0..self.markers.len();
        let chosen: Vec<_> = all.filter(|m| self.export.has_marker(self, *m)).collect();
        how(self);
        if self.export.markers.is_some() {
            let names = chosen.into_iter().map(|m| self.called(m));
            self.export.markers = Some(names.collect());
        }
    }

    /// The marker of an earlier project that this one was.
    fn was(&self, marker: usize, before: &Self) -> Option<usize> {
        let m = &self.markers[marker];
        before.marker_on(&m.track, m.id()).or_else(|| {
            // It was on another track; not one that is still there.
            let gone = |b: &Marker| self.marker_on(&b.track, b.id()).is_none();
            let mut all = before.markers.iter();
            all.position(|b| same(b.id(), m.id()) && gone(b))
        })
    }

    /// The clips that belong to a marker: those of its track with most of them
    /// in it.
    pub fn under(&self, marker: usize) -> Vec<usize> {
        let m = &self.markers[marker];
        let of = |i: &usize| {
            let there = self.span(*i);
            let there = there.filter(|_| same(&self.clips[*i].track, &m.track));
            let Some((a, b)) = there else {
                return false;
            };
            shared((a, b), (m.start, m.end)) > (b - a) * 0.5
        };
        (0..self.clips.len()).filter(of).collect()
    }

    /// The recording of a marker: what is on its track, where it is.
    pub fn clip_of(&self, marker: usize) -> Option<usize> {
        let m = self.markers.get(marker)?;
        let here = |i: usize| {
            let c = &self.clips[i];
            // How long it is takes more to know: only of those that can be.
            if c.start >= m.end || !same(&c.track, &m.track) {
                return None;
            }
            let much = shared(self.span(i)?, (m.start, m.end));
            (much > 1e-6).then_some((i, much))
        };
        let all = (0..self.clips.len()).filter_map(here);
        all.max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
    }

    /// The marker a clip belongs to: of those of its track, the one it fits
    /// best.
    pub fn marker_of(&self, clip: usize) -> Option<usize> {
        let there = self.span(clip)?;
        let track = &self.clips[clip].track;
        let all = self.markers.iter().enumerate();
        // Of all that the two take up, how much they share.
        let fits = |m: &Marker| {
            let both = shared(there, (m.start, m.end));
            both / (there.1.max(m.end) - there.0.min(m.start)).max(1e-9)
        };
        let all = all.filter(|(_, m)| same(&m.track, track));
        let all = all.map(|(i, m)| (i, fits(m)));
        let most = all
            .filter(|m| m.1 > 1e-6)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        most.map(|m| m.0)
    }

    /// The marker at a time, of those that are `wanted`; of two, the one that
    /// begins later.
    pub fn marker_at(&self, t: f64, wanted: impl Fn(&Marker) -> bool) -> Option<usize> {
        let on = |i: &usize| {
            let m = &self.markers[*i];
            (m.start..=m.end).contains(&t) && wanted(m)
        };
        let there = (0..self.markers.len()).filter(on);
        there.max_by(|a, b| self.markers[*a].start.total_cmp(&self.markers[*b].start))
    }

    /// A new marker, for a file with this name or one like it. Its number.
    pub fn add_marker(&mut self, name: &str, track: &str, (a, b): (f64, f64)) -> Result<usize> {
        let (id, format) = Format::split(name)?;
        check_id(id)?;
        let id = self.free_on(track, id, None);
        self.markers.push(Marker {
            file: format!("{id}.{}", format.unwrap_or_default().ending()),
            start: a,
            end: b,
            track: track.to_owned(),
            ..Marker::default()
        });
        Ok(self.markers.len() - 1)
    }

    /// Another name for the file. A line stays the line it is.
    pub fn rename_marker(&mut self, marker: usize, to: &str) -> Result<()> {
        let (id, format) = Format::split(to)?;
        check_id(id)?;
        let track = &self.markers[marker].track;
        if self.taken(track, id, Some(marker)) {
            bail!("another one of “{track}” is called “{id}”");
        }
        let ending = format.unwrap_or(self.markers[marker].format()).ending();
        let file = format!("{id}.{ending}");
        self.keep_chosen(|p| p.markers[marker].file = file);
        Ok(())
    }

    /// Somewhere else, or longer or shorter; to this `track`, if any. `carry`:
    /// with what is under it.
    pub fn place_marker(
        &mut self,
        marker: usize,
        (a, b): (f64, f64),
        carry: bool,
        track: Option<&str>,
    ) {
        let by = a - self.markers[marker].start;
        if carry {
            for i in self.under(marker) {
                self.clips[i].start = (self.clips[i].start + by).max(0.0);
                if let Some(track) = track {
                    track.clone_into(&mut self.clips[i].track);
                }
            }
        }
        if let Some(track) = track {
            self.move_to(marker, track);
        }
        (self.markers[marker].start, self.markers[marker].end) = (a, b);
    }

    /// As long as the recording under it.
    pub fn fit_marker(&mut self, marker: usize, clip: usize) {
        if let Some((a, b)) = self.span(clip) {
            (self.markers[marker].start, self.markers[marker].end) = (a, b);
        }
    }

    // ---- what follows from a change ------------------------------------------

    /// Everything on a track from `before` on moves, when what ended there ends
    /// later.
    fn make_room(&mut self, track: &str, before: f64, end: f64) {
        let there = |t: f64| t >= before - 1e-6;
        let clips = self.clips.iter().filter(|c| c.chosen().is_some());
        let clips = clips.filter(|c| same(&c.track, track));
        let markers = self.markers.iter().filter(|m| same(&m.track, track));
        let starts = clips.map(|c| c.start).chain(markers.map(|m| m.start));
        let next = starts.filter(|t| there(*t)).fold(f64::INFINITY, f64::min);
        let by = end + (next - before).min(GAP) - next;
        if by <= 1e-9 || !by.is_finite() {
            return;
        }
        let clips = self.clips.iter_mut().filter(|c| same(&c.track, track));
        for c in clips.filter(|c| there(c.start)) {
            c.start += by;
        }
        let markers = self.markers.iter_mut().filter(|m| same(&m.track, track));
        for m in markers.filter(|m| there(m.start)) {
            m.start += by;
            m.end += by;
        }
    }

    /// After a change: a marker that was as long as what is under it still is,
    /// and what got longer moves what comes after, if it is to.
    pub fn follow_change(&mut self, before: &Self) {
        for i in 0..self.markers.len() {
            let Some(b) = self.was(i, before) else {
                continue;
            };
            let m = (self.markers[i].start, self.markers[i].end);
            if m == (before.markers[b].start, before.markers[b].end) {
                self.follow_edges(i, before, b);
            }
        }
        if !self.ripple {
            return;
        }
        // Each by its name: what it was as long as, and where it is.
        let mut grown = Vec::new();
        for (i, m) in self.markers.iter().enumerate() {
            if let Some(b) = self.was(i, before).map(|b| &before.markers[b]) {
                grown.push((m.start, true, i, b.end - b.start));
            }
        }
        for (i, c) in self.clips.iter().enumerate() {
            let was = before.clip(&c.name).map_or(0.0, |b| before.long(b));
            if was > 0.0 && self.marker_of(i).is_none() {
                grown.push((c.start, false, i, was));
            }
        }
        grown.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, marker, i, had) in grown {
            let (start, end) = match marker {
                true => (self.markers[i].start, self.markers[i].end),
                false => self.span(i).unwrap_or_default(),
            };
            if end - start > had + 1e-9 {
                let track = match marker {
                    true => self.markers[i].track.clone(),
                    false => self.clips[i].track.clone(),
                };
                self.make_room(&track, start + had, end);
            }
        }
    }

    /// The edges of a marker that were those of its sounds are again.
    fn follow_edges(&mut self, marker: usize, before: &Self, was: usize) {
        let old: Vec<usize> = before.under(was);
        let own = &before.markers[was].track;
        let theirs = |i: &usize| {
            let c = &self.clips[*i];
            match before.clip(&c.name) {
                Some(b) => old.contains(&b),
                None => same(&c.track, own) && self.marker_of(*i) == Some(marker),
            }
        };
        let now: Vec<usize> = (0..self.clips.len()).filter(theirs).collect();
        // Gone to another track together: that is where it is recorded, if they are
        // still under it.
        let track = now.first().map(|i| self.clips[*i].track.clone());
        let track = track.filter(|t| now.iter().all(|i| same(&self.clips[*i].track, t)));
        let ends = |p: &Self, of: &[usize]| {
            let spans: Vec<_> = of.iter().filter_map(|i| p.span(*i)).collect();
            let start = spans.iter().map(|s| s.0).reduce(f64::min)?;
            Some((start, spans.iter().map(|s| s.1).fold(start, f64::max)))
        };
        let (Some(old), Some(new)) = (ends(before, &old), ends(self, &now)) else {
            return;
        };
        let m = &self.markers[marker];
        let (start, end) = (m.start, m.end);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let (from, to) = (
            if near(start, old.0) { new.0 } else { start },
            if near(end, old.1) { new.1 } else { end },
        );
        if to > from {
            (self.markers[marker].start, self.markers[marker].end) = (from, to);
        }
        let m = &self.markers[marker];
        let held = shared(new, (m.start, m.end)) > (new.1 - new.0) * 0.5;
        if let Some(track) = track.filter(|_| held) {
            self.move_to(marker, &track);
        }
    }

    /// On each track, from the start: its markers with what is under them, one
    /// after the other in the order of the list; then its clips under none.
    pub fn arrange(&mut self) {
        let under: Vec<_> = (0..self.markers.len()).map(|m| self.under(m)).collect();
        let mut done = vec![false; self.clips.len()];
        let mut ends = vec![0.0; self.tracks.len()];
        for (m, clips) in under.into_iter().enumerate() {
            let track = self.track(&self.markers[m].track).unwrap_or(0);
            let by = ends[track] - self.markers[m].start;
            self.markers[m].start += by;
            self.markers[m].end += by;
            let mut end = self.markers[m].end;
            for i in clips {
                if !std::mem::replace(&mut done[i], true) {
                    self.clips[i].start = (self.clips[i].start + by).max(0.0);
                    end = end.max(self.span(i).map_or(0.0, |s| s.1));
                }
            }
            ends[track] = end + GAP;
        }
        for i in 0..self.clips.len() {
            if !done[i] && self.span(i).is_some() {
                let track = self.track(&self.clips[i].track).unwrap_or(0);
                self.clips[i].start = ends[track];
                ends[track] += self.long(i) + GAP;
            }
        }
    }

    // ---- clips, one by one -----------------------------------------------------

    pub fn rename_clip(&mut self, clip: usize, to: &str) -> Result<()> {
        check_id(to)?;
        if self.clip(to).is_some_and(|c| c != clip) {
            bail!("another one is called “{to}”");
        }
        self.clips[clip].name = to.to_owned();
        Ok(())
    }

    /// Takes a clip out; the files stay on disk. The marker with its
    /// name, that it got when it was recorded where there was none, goes with it.
    pub fn remove_clip(&mut self, clip: usize) {
        let marker = self.marker_of(clip);
        let name = self.clips.remove(clip).name;
        let own = |m: &Marker| !m.is_line() && same(m.id(), &name);
        let own = marker.filter(|m| own(&self.markers[*m]) && self.clip_of(*m).is_none());
        if let Some(m) = own {
            self.markers.remove(m);
        }
    }

    /// Another one like it, so many seconds after it. Its number.
    pub fn duplicate(&mut self, clip: usize, after: f64) -> usize {
        let mut new = self.clips[clip].clone();
        new.name = self.free_name(&new.name);
        new.start += after;
        self.clips.insert(clip + 1, new);
        clip + 1
    }

    /// A clip to put elsewhere: all of it, or what is between two times of its
    /// edit.
    pub fn copy(&self, clip: usize, range: Option<(f64, f64)>) -> Result<Clip> {
        let mut new = self.clips[clip].clone();
        if let Some((a, b)) = range {
            let take = new.chosen().context("nothing is recorded in it")?;
            let mut edit = take.edit();
            edit.keep(a, b);
            if edit.pieces.is_empty() {
                bail!("the selection is not on the chosen clip");
            }
            let pieces = edit.pieces;
            new.takes = vec![Take {
                pieces,
                ..take.clone()
            }];
            new.take = Some(1);
        }
        Ok(new)
    }

    /// Puts it on a track. Its number.
    pub fn paste(&mut self, mut clip: Clip, track: &str, at: f64) -> usize {
        clip.name = self.clip_name(&clip.name);
        clip.track = track.to_owned();
        clip.start = at;
        self.clips.push(clip);
        self.clips.len() - 1
    }

    /// Makes two clips of one, at a time of its edit. The second's number.
    pub fn split(&mut self, clip: usize, at: f64) -> Result<usize> {
        let c = &self.clips[clip];
        let take = c.chosen().context("nothing is recorded in it")?;
        let edit = take.edit();
        let (mut left, mut right) = (edit.clone(), edit.clone());
        left.keep(edit.start(), at);
        right.keep(at, edit.end());
        if left.pieces.is_empty() || right.pieces.is_empty() {
            bail!("there is no sound on both sides of that point");
        }
        let long = (edit.end() - edit.start()).max(1e-9);
        let times = self.long(clip) / long;
        let new = Clip {
            name: self.free_name(&c.name),
            start: c.start + (right.start() - edit.start()) * times,
            take: Some(1),
            takes: vec![Take {
                pieces: right.pieces,
                ..take.clone()
            }],
            ..c.clone()
        };
        if let Some(t) = self.clips[clip].chosen_mut() {
            t.pieces = left.pieces;
        }
        self.clips.insert(clip + 1, new);
        Ok(clip + 1)
    }

    fn report_clips(&self) -> Vec<ClipReport> {
        let one = |(i, c): (usize, &Clip)| ClipReport {
            name: c.name.clone(),
            track: c.track.clone(),
            takes: c.takes.len(),
            take: c.take,
            file: c.chosen().map(|t| t.file.clone()),
            midi: c.is_midi(),
            span: self.span(i),
        };
        self.clips.iter().enumerate().map(one).collect()
    }

    fn report_markers(&self) -> Vec<MarkerReport> {
        let one = |(i, m): (usize, &Marker)| MarkerReport {
            file: m.file.clone(),
            track: m.track.clone(),
            line: m.line.clone(),
            text: m.text.clone(),
            direction: m.direction.clone(),
            min_secs: m.min_secs,
            max_secs: m.max_secs,
            span: (m.start, m.end),
            clip: self.clip_of(i).map(|c| self.clips[c].name.clone()),
            reference: self.reference(i),
        };
        self.markers.iter().enumerate().map(one).collect()
    }

    pub fn report(&self) -> (Vec<MarkerReport>, Vec<ClipReport>) {
        (self.report_markers(), self.report_clips())
    }

    // ---- the script ----------------------------------------------------------

    /// The lines of a spreadsheet. One that is there already is known by its file,
    /// also by the one it came with, and keeps its recordings and its place; a new
    /// one goes after all there is on its track. None is taken out.
    fn take_lines(&mut self, lines: &[Wanted]) -> Outcome {
        let mut out = Outcome::default();
        let mut seen = vec![false; self.markers.len()];
        for w in lines {
            let (line, name) = (&w.line, id(&w.line.file));
            let folder = line.file.split_once('/').map_or(FIRST_TRACK, |f| f.0);
            let home = match line.track.as_str() {
                "" => folder,
                track => track,
            };
            let find = |is: &dyn Fn(&Marker) -> bool| {
                let mut all = self.markers.iter().zip(&seen);
                all.position(|(m, seen)| !seen && is(m))
            };
            let known =
                find(&|m| same(&m.track, home) && same(bare(home, m.id()), bare(home, name)))
                    .or_else(|| find(&|m| same(m.id(), name)))
                    .or_else(|| find(&|m| m.is_line() && same(id(&m.line), name)));
            let i = match known {
                Some(i) => i,
                None => {
                    let track = self.track_called(home);
                    let start = self.next_place(&track);
                    let ending = Format::of_file(Path::new(&line.file)).unwrap_or_default();
                    self.markers.push(Marker {
                        file: format!("{}.{}", self.free_on(&track, name, None), ending.ending()),
                        start,
                        track,
                        ..Marker::default()
                    });
                    seen.push(false);
                    self.markers.len() - 1
                }
            };
            seen[i] = true;
            let was = self.markers[i].clone();
            if known.is_some() && !line.track.is_empty() {
                let track = self.track_called(home);
                let at = (self.markers[i].start, self.markers[i].end);
                self.place_marker(i, at, true, Some(&track));
            }
            let m = &mut self.markers[i];
            if same(bare(&m.track, m.id()), bare(&m.track, name)) {
                let ending = Format::of_file(Path::new(&line.file)).unwrap_or(m.format());
                m.file = format!("{}.{}", m.id(), ending.ending());
            }
            m.text.clone_from(&line.text);
            m.direction.clone_from(&line.direction);
            (m.min_secs, m.max_secs) = (line.min_secs, line.max_secs);
            match &w.reference {
                Refers::No => m.reference = None,
                Refers::To(r) => m.reference = Some(r.clone()),
                Refers::Lost(name) => {
                    let had = m.reference.take();
                    m.reference = had.filter(|r| copy_of(&r.file, name));
                    if m.reference.is_none() {
                        out.lost.push(name.to_string_lossy().into_owned());
                    }
                }
            }
            if known.is_none() {
                let long = m.reference.as_ref().map(|r| r.secs);
                m.end = m.start + long.unwrap_or_else(|| m.expected());
            }
            let same_as_it_was = *m == was;
            m.line.clone_from(&line.file);
            match known {
                None => out.new.push(self.called(i)),
                Some(_) if same_as_it_was => out.same += 1,
                Some(_) => out.changed.push(self.called(i)),
            }
        }
        // Of another script nothing was to be expected.
        if !out.changed.is_empty() || out.same > 0 {
            let gone = (0..self.markers.len()).filter(|i| !seen[*i] && self.markers[*i].is_line());
            out.gone = gone.map(|i| self.called(i)).collect();
        }
        out
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

pub fn not_on_group(effect: &str) -> String {
    format!(
        "{effect} needs a whole sound: put it on an audio track or a clip, not on a group or the master"
    )
}

/// Of a group or a folder.
pub fn nothing_on(t: &Track) -> String {
    let name = &t.name;
    match t.folder {
        true => format!("“{name}” is a folder: it only keeps tracks together"),
        false => format!("“{name}” is a group: clips and markers go on audio tracks"),
    }
}

impl Project {
    /// What the lines are to sound like, as clips to be listened to: each with
    /// its marker, and where that is. They are on no track of the project's.
    pub fn references_as_clips(&self) -> Vec<(usize, Clip)> {
        let one = |(i, m): (usize, &Marker)| {
            let r = m.reference.as_ref()?;
            let take = Take {
                file: r.file.clone(),
                secs: r.secs,
                pieces: Vec::new(),
            };
            let clip = Clip {
                takes: vec![take],
                take: Some(1),
                ..Clip::new(self.reference(i)?, "", m.start)
            };
            Some((i, clip))
        };
        self.markers.iter().enumerate().filter_map(one).collect()
    }

    /// The project with the references as clips after its own, on a track with
    /// no name, and mute: one is heard only by itself.
    pub fn with_references(&self) -> Self {
        let mut all = self.clone();
        all.tracks.push(Track {
            stereo: true,
            solo: self.master.solo || self.tracks.iter().any(|t| t.solo),
            ..Track::new("", "")
        });
        let clips = self
            .references_as_clips()
            .into_iter()
            .map(|(_, c)| Clip { mute: true, ..c });
        all.clips.extend(clips);
        all
    }

    /// What there is to load, from the project's folder.
    pub fn files(&self) -> Vec<&PathBuf> {
        let takes = self.clips.iter().filter_map(Clip::chosen).map(|t| &t.file);
        let refers = self.markers.iter().filter_map(|m| m.reference.as_ref());
        takes.chain(refers.map(|r| &r.file)).collect()
    }

    /// What the reference of a line is called, when there is one.
    pub fn reference(&self, marker: usize) -> Option<String> {
        let m = self.markers.get(marker)?;
        let name = || format!("{REFERENCE}/{}", id(&self.called(marker)));
        m.reference.as_ref().map(|_| name())
    }
}

/// What is known of a project without listening to it.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub project: PathBuf,
    pub scripts: Vec<PathBuf>,
    pub markers: Vec<MarkerReport>,
    pub clips: Vec<ClipReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MarkerReport {
    pub file: String,
    pub track: String,
    /// What the script it came with called it; empty: it came with none.
    pub line: String,
    pub text: String,
    pub direction: String,
    pub min_secs: Option<f64>,
    pub max_secs: Option<f64>,
    pub span: (f64, f64),
    /// The clip with its recording; none: it is still to be recorded.
    pub clip: Option<String>,
    /// What it is to sound like: `play_clip` plays it.
    pub reference: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipReport {
    pub name: String,
    pub track: String,
    pub takes: usize,
    /// The one on the track, from 1.
    pub take: Option<usize>,
    /// Its sound, from the project's folder.
    pub file: Option<PathBuf>,
    /// Where it is, in seconds.
    pub span: Option<(f64, f64)>,
    /// It has notes.
    pub midi: bool,
}

/// Somebody else wrote the project's file since it was read.
#[derive(Debug)]
pub struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("another program changed the project")
    }
}

impl std::error::Error for Changed {}

/// A project and its file.
pub struct Session {
    pub file: PathBuf,
    pub project: Project,
    /// Of the file, as it was read or written last.
    seen: u64,
}

fn mark(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// What is taken from a spreadsheet, and what it does to the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcome {
    /// By the file of each.
    pub new: Vec<String>,
    pub changed: Vec<String>,
    /// As they were.
    pub same: usize,
    /// Of an earlier script, and not in this one. They stay.
    pub gone: Vec<String>,
    /// References that are not where it says.
    pub lost: Vec<String>,
}

/// A spreadsheet that was read, and is still to be taken.
#[derive(Debug, Clone)]
pub struct Incoming {
    pub sheet: PathBuf,
    pub outcome: Outcome,
    lines: Vec<Wanted>,
    /// Its own copy, from the project's folder.
    own: PathBuf,
    copies: Copies,
}

#[derive(Debug, Clone)]
struct Wanted {
    line: Line,
    reference: Refers,
}

#[derive(Debug, Clone)]
enum Refers {
    No,
    To(Reference),
    Lost(PathBuf),
}

/// What is to be copied into a project: from where, and to where from its folder.
#[derive(Debug, Clone, Default)]
struct Copies(Vec<(PathBuf, PathBuf)>);

impl Copies {
    /// Where a file goes in one of the project's folders: once if the same is
    /// there, and with a number if another has its name.
    fn place(&mut self, home: &Path, folder: &str, from: &Path) -> Result<PathBuf> {
        let stem = from.file_stem().unwrap_or_default().to_string_lossy();
        self.place_as(home, folder, from, &stem)
    }

    /// The same, with another name.
    fn place_as(&mut self, home: &Path, folder: &str, from: &Path, stem: &str) -> Result<PathBuf> {
        let bytes = std::fs::read(from).with_context(|| format!("read {}", from.display()))?;
        let ending = from.extension().unwrap_or_default().to_string_lossy();
        let names = std::iter::once(stem.to_owned()).chain((2..).map(|n| format!("{stem}_{n}")));
        for to in names.map(|n| PathBuf::from(format!("{folder}/{n}.{ending}"))) {
            let there = match self.0.iter().find(|c| c.1 == to) {
                Some(c) => c.0.clone(),
                None => home.join(&to),
            };
            if !there.exists() {
                self.0.push((from.to_path_buf(), to.clone()));
                return Ok(to);
            }
            let long = std::fs::metadata(&there).map(|m| m.len()).ok();
            if long == Some(bytes.len() as u64) && std::fs::read(&there).is_ok_and(|t| t == bytes) {
                return Ok(to);
            }
        }
        bail!("no free name for {}", from.display())
    }

    fn make(&self, home: &Path) -> Result<()> {
        for (from, to) in &self.0 {
            let to = home.join(to);
            let copy = || {
                std::fs::create_dir_all(to.parent().unwrap_or(home))?;
                std::fs::copy(from, &to)
            };
            copy().with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
        }
        Ok(())
    }
}

fn secs_of(file: &Path) -> Option<f64> {
    Some(decode_file(file, &|_| {}).ok()?.info.duration_secs())
}

/// Whether a file of the project's was copied from there, by its name.
fn copy_of(file: &Path, from: &Path) -> bool {
    let stem = |p: &Path| {
        p.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let (own, first) = (stem(file), stem(from));
    let more = own
        .strip_prefix(&first)
        .map(|n| n.strip_prefix('_').unwrap_or(n));
    file.starts_with(REFERENCES) && more.is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
}

impl Session {
    /// A project, or a spreadsheet: its project is the folder beside it with
    /// the same name, made the first time.
    pub fn open(path: &Path) -> Result<Self> {
        let file = match sheet::is_sheet(path) {
            true => of_sheet(path, usual_rate())?,
            false => path.to_path_buf(),
        };
        let text =
            std::fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
        let project = Project::parse(&text).with_context(|| format!("in {}", file.display()))?;
        if project.kept.is_some() {
            bail!("{} is a copy of how a project was", file.display());
        }
        let mut new = Self {
            file: std::path::absolute(&file)?,
            project,
            seen: mark(&text),
        };
        if new.project.tracks.is_empty() {
            // The one there is records.
            let first = new.project.add_track(FIRST_TRACK)?;
            new.project.tracks[first].armed = true;
        }
        let folder = new.folder().to_path_buf();
        let tempo = new.project.tempo;
        let takes = new.project.clips.iter_mut().flat_map(|c| &mut c.takes);
        for take in takes.filter(|t| t.secs <= 0.0) {
            let file = folder.join(&take.file);
            take.secs = match is_midi(&file) {
                true => tempo.secs(Score::open(&file)?.long),
                false => decode_file(&file, &|_| {})?.info.duration_secs(),
            };
        }
        Ok(new)
    }

    pub fn folder(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new(""))
    }

    pub fn name(&self) -> String {
        let stem = self.file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    pub fn report(&self) -> Report {
        let (markers, clips) = self.project.report();
        Report {
            project: self.file.clone(),
            scripts: self.sheets(),
            markers,
            clips,
        }
    }

    /// A file an effect works with, named from elsewhere, is copied into the
    /// project, and is its own from then on. One that can't be used is not taken.
    pub fn own_effect_files(&mut self) -> Result<()> {
        let home = self.folder().to_path_buf();
        let mut copies = Copies::default();
        let p = &mut self.project;
        let tracks = p.tracks.iter_mut().map(|t| &mut t.effects);
        let clips = p.clips.iter_mut().map(|c| &mut c.effects);
        for e in tracks.chain([&mut p.master.effects]).chain(clips).flatten() {
            for i in 0..e.files.len() {
                let from = PathBuf::from(&e.files[i]);
                if !from.is_absolute() {
                    continue;
                }
                let mut alone = Effect::new(e.kind);
                alone.files[i] = e.files[i].clone();
                if let Some(why) = alone.trouble() {
                    bail!(why);
                }
                let own = match from.strip_prefix(&home) {
                    Ok(inside) => inside.to_path_buf(),
                    Err(_) => copies.place(&home, EFFECT_FILES, &from)?,
                };
                e.files[i] = own.to_string_lossy().replace('\\', "/");
            }
        }
        copies.make(&home)
    }

    /// The spreadsheets, where they are.
    pub fn sheets(&self) -> Vec<PathBuf> {
        let all = self.project.scripts.iter();
        all.map(|s| self.folder().join(s)).collect()
    }

    /// Reads a spreadsheet, and says what it would do. Nothing is changed yet.
    pub fn read_script(&self, sheet: &Path) -> Result<Incoming> {
        let sheet = std::path::absolute(sheet)?;
        let read = sheet::read(&sheet)?;
        read.sound()?;
        let (home, beside) = (self.folder(), sheet.parent().unwrap_or(Path::new("")));
        let mut copies = Copies::default();
        let own = copies.place(home, SCRIPTS, &sheet)?;
        let mut known: HashMap<PathBuf, Refers> = HashMap::new();
        let mut lines = Vec::new();
        for line in read.lines {
            let Some(name) = line.reference.clone() else {
                let reference = Refers::No;
                lines.push(Wanted { line, reference });
                continue;
            };
            if !known.contains_key(&name) {
                let from = beside.join(&name);
                // Only a name: also one that the project has, as it writes them.
                let ours = Path::new(REFERENCES).join(&name);
                let named = name.components().count() == 1;
                let found = match secs_of(&from) {
                    Some(secs) => Some((copies.place(home, REFERENCES, &from)?, secs)),
                    None => secs_of(&home.join(&ours))
                        .filter(|_| named)
                        .map(|s| (ours, s)),
                };
                let found = found.map(|(file, secs)| Refers::To(Reference { file, secs }));
                known.insert(name.clone(), found.unwrap_or(Refers::Lost(name.clone())));
            }
            let reference = known[&name].clone();
            lines.push(Wanted { line, reference });
        }
        for w in &lines {
            let folder = w.line.file.split_once('/').map_or(FIRST_TRACK, |f| f.0);
            let home = Some(w.line.track.as_str()).filter(|t| !t.is_empty());
            let on = self.project.track(home.unwrap_or(folder));
            if let Some(t) = on.map(|t| &self.project.tracks[t]).filter(|t| !t.holds()) {
                bail!("{}", nothing_on(t));
            }
        }
        Ok(Incoming {
            outcome: self.project.clone().take_lines(&lines),
            sheet,
            lines,
            own,
            copies,
        })
    }

    /// Takes the lines, and copies the spreadsheet and its references.
    pub fn take_script(&mut self, of: &Incoming) -> Result<Outcome> {
        of.copies.make(self.folder())?;
        let p = &mut self.project;
        p.scripts.retain(|s| *s != of.own);
        p.scripts.push(of.own.clone());
        Ok(p.take_lines(&of.lines))
    }

    /// Writes the lines as they are now, as a spreadsheet that can be read again:
    /// into the project, with the time in its name, or to `to`. Where it is.
    pub fn write_script(&self, to: Option<&Path>) -> Result<PathBuf> {
        let to = match to {
            Some(to) => std::path::absolute(to)?,
            None => {
                let now = jiff::Zoned::now().strftime("%Y-%m-%d %H.%M.%S");
                let folder = self.folder().join(EXTRACTED_SCRIPTS);
                std::fs::create_dir_all(&folder)?;
                folder.join(format!("{} {now}.xlsx", self.name()))
            }
        };
        let p = &self.project;
        let secs =
            |s: Option<f64>| s.map_or(String::new(), |s| format!("{}", (s * 1e3).round() / 1e3));
        let row = |(i, m): (usize, &Marker)| {
            let clip = p.clip_of(i);
            let refers = m.reference.as_ref().and_then(|r| r.file.file_name());
            sheet::Row {
                file: p.called(i),
                text: m.text.clone(),
                direction: m.direction.clone(),
                reference: refers.map_or(String::new(), |r| r.to_string_lossy().into_owned()),
                min_secs: secs(m.min_secs),
                max_secs: secs(m.max_secs),
                track: m.track.clone(),
                start: secs(Some(m.start)),
                secs: secs(clip.and_then(|c| p.span(c)).map(|(a, b)| b - a)),
                recorded: if clip.is_some() { "yes" } else { "no" },
            }
        };
        let rows: Vec<_> = p.markers.iter().enumerate().map(row).collect();
        if rows.is_empty() {
            bail!("there are no lines, and no markers, to write");
        }
        sheet::write(&to, &rows)?;
        Ok(to)
    }

    /// Whether the file is still as it was read or written last.
    pub fn is_ours(&self) -> bool {
        std::fs::read_to_string(&self.file).is_ok_and(|t| mark(&t) == self.seen)
    }

    pub fn save(&mut self) -> Result<()> {
        if !self.is_ours() {
            return Err(Changed.into());
        }
        let text = toml::to_string(&self.project)?;
        write(&self.file, &text)?;
        self.seen = mark(&text);
        Ok(())
    }

    // ---- how it was ----------------------------------------------------------

    /// Keeps the project as it is now: a version, or a backup when it is not as
    /// the last copy.
    pub fn keep(&self, version: bool, note: &str) -> Result<()> {
        let all = self.kept();
        let mut copy = self.project.clone();
        let last = all.first().and_then(|s| Self::read_kept(&s.file).ok());
        if !version && last.is_some_and(|l| l == copy) {
            return Ok(());
        }
        let now = jiff::Zoned::now();
        copy.kept = Some(Kept {
            at: now.strftime("%Y-%m-%d %H:%M:%S").to_string(),
            note: note.trim().into(),
        });
        let name = self.name();
        let home = self.folder();
        let file = if version {
            let mut names = (1..).map(|n| home.join(format!("{name} v{n:02}.{EXTENSION}")));
            names.find(|f| !f.exists())
        } else {
            let folder = home.join(BACKUPS);
            std::fs::create_dir_all(&folder)?;
            let name = format!("{name} {}", now.strftime("%Y-%m-%d %H.%M.%S"));
            let more = (2..).map(|n| format!("{name} {n}"));
            let mut names = std::iter::once(name.clone()).chain(more);
            names
                .find(|n| !folder.join(format!("{n}.{EXTENSION}")).exists())
                .map(|n| folder.join(format!("{n}.{EXTENSION}")))
        };
        let file = file.context("no free name for the copy")?;
        write(&file, &toml::to_string(&copy)?)?;
        if !version {
            self.thin();
        }
        Ok(())
    }

    /// The copies there are, the last one first.
    pub fn kept(&self) -> Vec<Snapshot> {
        #[derive(Deserialize)]
        struct Only {
            kept: Option<Kept>,
        }
        let home = self.folder();
        let mut all = Vec::new();
        for (folder, version) in [(home.to_path_buf(), true), (home.join(BACKUPS), false)] {
            for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let file = f.path();
                if file.extension().is_none_or(|e| e != EXTENSION) {
                    continue;
                }
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let only = toml::from_str::<Only>(&text).ok();
                if let Some(Kept { at, note }) = only.and_then(|o| o.kept) {
                    let name = file.file_stem().unwrap_or_default().to_string_lossy();
                    all.push(Snapshot {
                        name: name.into_owned(),
                        at,
                        note,
                        version,
                        file,
                    });
                }
            }
        }
        all.sort_by(|a, b| (&b.at, &b.name).cmp(&(&a.at, &a.name)));
        all
    }

    /// Whether a file is a copy of how a project was.
    pub fn is_kept(file: &Path) -> bool {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        Project::parse(&text).is_ok_and(|p| p.kept.is_some())
    }

    pub fn read_kept(file: &Path) -> Result<Project> {
        let text =
            std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?;
        let mut project =
            Project::parse(&text).with_context(|| format!("in {}", file.display()))?;
        project.kept = None;
        Ok(project)
    }

    fn thin(&self) {
        let mut days: Vec<String> = Vec::new();
        let backups = self.kept().into_iter().filter(|s| !s.version);
        for old in backups.skip(LAST) {
            let day = old.at.get(..10).unwrap_or_default().to_owned();
            if days.contains(&day) || days.len() >= DAYS {
                std::fs::remove_file(&old.file).ok();
            } else {
                days.push(day);
            }
        }
    }

    /// Somebody opens a copy: its project is as it was then, and how it is now is
    /// kept. The project's file. A copy without its project becomes one.
    pub fn back_to(copy: &Path) -> Result<PathBuf> {
        let copy = std::path::absolute(copy)?;
        let project = Self::read_kept(&copy)?;
        let mut home = copy.parent().unwrap_or(Path::new(""));
        if home.file_name().is_some_and(|n| n == BACKUPS) {
            home = home.parent().unwrap_or(home);
        }
        let there = std::fs::read_dir(home)?.flatten().map(|f| f.path());
        let mut there = there.filter(|f| f.extension().is_some_and(|e| e == EXTENSION));
        if let Some(mut s) = there.find_map(|f| Self::open(&f).ok()) {
            s.keep(false, "Before going back")?;
            s.project = project;
            s.save()?;
            return Ok(s.file);
        }
        let name = home.file_name().unwrap_or_default().to_string_lossy();
        let file = home.join(format!("{name}.{EXTENSION}"));
        write(&file, &toml::to_string(&project)?)?;
        Ok(file)
    }

    /// Writes a recording to disk, with its channels: it is the one on the
    /// track, all of it.
    pub fn add_take(&mut self, clip: usize, sound: &[Vec<f32>], rate: u32) -> Result<()> {
        let long = sound.first().map_or(0, Vec::len);
        if long == 0 {
            bail!("nothing was heard");
        }
        let c = &self.project.clips[clip];
        let name = match c.takes.is_empty() {
            true => c.name.clone(),
            false => self.recording_name(&c.track),
        };
        let file = PathBuf::from(format!("{RAW}/{name}.wav"));
        let to = self.folder().join(&file);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        write_wav_i24(&to, rate, sound).with_context(|| format!("write {}", to.display()))?;
        let c = &mut self.project.clips[clip];
        c.takes.push(Take {
            file,
            secs: long as f64 / f64::from(rate.max(1)),
            pieces: Vec::new(),
        });
        c.take = Some(c.takes.len());
        Ok(())
    }

    /// `Guard_0032`: the name of the track, and a number never used, whatever the
    /// project remembers.
    pub fn recording_name(&self, track: &str) -> String {
        let (p, base) = (&self.project, plain(track));
        let free = |n: &String| {
            let there = |e: &str| self.folder().join(format!("{RAW}/{n}.{e}")).exists();
            p.clip(n).is_none() && p.marker(n).is_none() && !there("wav") && !there("mid")
        };
        let mut all = (1..).map(|n| format!("{base}_{n:04}"));
        all.find(free).unwrap_or(base)
    }

    /// An empty clip to record into. Its number.
    pub fn record(&mut self, track: &str, start: f64) -> usize {
        let name = self.recording_name(track);
        self.project.clips.push(Clip::new(name, track, start));
        self.project.clips.len() - 1
    }

    /// How the instrument of a track is set, out of a preset. The file is called as the
    /// track, and is a new one each time: Undo needs the one before.
    pub fn set_instrument(
        &mut self,
        track: usize,
        preset: &Path,
        name: Option<&str>,
    ) -> Result<()> {
        let mut copies = Copies::default();
        let home = self.folder().to_path_buf();
        let t = self.project.tracks.get_mut(track);
        let t = t.context("there is no track")?;
        let Some(of) = &mut t.instrument else {
            bail!("{} has no instrument", t.name);
        };
        let own = copies.place_as(&home, INSTRUMENT_FILES, preset, &plain(&t.name))?;
        copies.make(&home)?;
        (of.state, of.preset) = (Some(own), name.map(Into::into));
        Ok(())
    }

    /// Notes to put in a clip, or in a new one there. The clip's number.
    pub fn write_notes(
        &mut self,
        clip: Option<usize>,
        track: &str,
        start: f64,
        score: &Score,
    ) -> Result<usize> {
        self.no_group(track)?;
        let named = self.recording_name(track);
        // What is on disk stays: Undo needs it.
        let file = PathBuf::from(format!("{RAW}/{named}.mid"));
        score.write(&self.folder().join(&file))?;
        let take = Take {
            file,
            secs: self.project.tempo.secs(score.long),
            pieces: Vec::new(),
        };
        let clips = &mut self.project.clips;
        let i = clip.unwrap_or(clips.len());
        if i == clips.len() {
            clips.push(Clip::new(named, track, start));
        }
        (clips[i].takes, clips[i].take) = (vec![take], Some(1));
        Ok(i)
    }

    /// The notes of a clip.
    pub fn notes(&self, clip: usize) -> Option<Score> {
        let c = self.project.clips.get(clip).filter(|c| c.is_midi())?;
        Score::open(&self.folder().join(&c.chosen()?.file)).ok()
    }

    /// A `.mid` file: its first part on the track, and each of the others on a new
    /// one with its name.
    fn import_notes(&mut self, path: &Path, track: &str, start: f64) -> Result<usize> {
        let parts = Score::read(path, self.project.tempo.bar_quarters())?;
        let stem = plain(&path.file_stem().unwrap_or_default().to_string_lossy());
        let mut first = None;
        for (i, (name, score)) in parts.iter().enumerate() {
            let on = match i {
                0 => track.to_owned(),
                _ => {
                    let name = if name.is_empty() { &stem } else { name };
                    match self.project.track(name) {
                        None if self.project.add_track(name).is_ok() => name.clone(),
                        _ => {
                            let free = self.project.free_track_name(&plain(name));
                            self.project.add_track(&free)?;
                            free
                        }
                    }
                }
            };
            self.quieter(&on);
            let new = self.write_notes(None, &on, start, score)?;
            if i == 0 {
                self.project.clips[new].name = self.project.clip_name(&stem);
            }
            first.get_or_insert(new);
        }
        first.context("there are no notes in it")
    }

    fn no_group(&self, track: &str) -> Result<()> {
        let of = self.project.track(track).map(|t| &self.project.tracks[t]);
        match of.filter(|t| !t.holds()) {
            Some(t) => bail!("{}", nothing_on(t)),
            None => Ok(()),
        }
    }

    /// What is brought in leaves room for the rest: the first thing on a track sets
    /// its volume, unless somebody has.
    fn quieter(&mut self, track: &str) {
        let p = &mut self.project;
        let bare = !p.clips.iter().any(|c| same(&c.track, track));
        if let Some(t) = p.track(track).filter(|_| bare) {
            let volume = &mut p.tracks[t].volume_db;
            if *volume == 0.0 {
                *volume = IMPORTED;
            }
        }
    }

    /// The track for a file that is brought to a folder: a new one in it.
    fn track_in(&mut self, folder: usize, path: &Path) -> Result<String> {
        let stem = plain(&path.file_stem().unwrap_or_default().to_string_lossy());
        let p = &mut self.project;
        let name = match p.track(&stem) {
            Some(_) => p.free_track_name(&stem),
            None => stem,
        };
        let new = p.add_track(&name)?;
        p.put_in(new, Some(folder))?;
        Ok(name)
    }

    /// Puts a sound file on a track, or a file of notes; in a folder it has its own.
    /// The clip's number.
    pub fn import(&mut self, path: &Path, track: &str, start: f64) -> Result<usize> {
        let folder = self.project.track(track);
        let folder = folder.filter(|t| self.project.tracks[*t].folder);
        let own = folder.map(|f| self.track_in(f, path)).transpose()?;
        let track = own.as_deref().unwrap_or(track);
        self.no_group(track)?;
        if is_midi(path) {
            return self.import_notes(path, track, start);
        }
        let audio = decode_file(path, &|_| {})?;
        let stem = plain(&path.file_stem().unwrap_or_default().to_string_lossy());
        let mut copies = Copies::default();
        let file = copies.place(self.folder(), RAW, path)?;
        copies.make(self.folder())?;
        let name = self.project.clip_name(&stem);
        // A track with nothing on it is as what comes first.
        let p = &mut self.project;
        let bare = !p.clips.iter().any(|c| same(&c.track, track))
            && !p.markers.iter().any(|m| same(&m.track, track));
        if let Some(t) = p.track(track).filter(|_| bare) {
            p.tracks[t].stereo = audio.channels.len() > 1;
        }
        self.quieter(track);
        self.project.clips.push(Clip {
            take: Some(1),
            takes: vec![Take {
                file,
                secs: audio.info.duration_secs(),
                pieces: Vec::new(),
            }],
            ..Clip::new(name, track, start)
        });
        Ok(self.project.clips.len() - 1)
    }
}

/// Only what can be in the name of a file anywhere.
fn plain(name: &str) -> String {
    let fine = |c: char| match c {
        c if c.is_alphanumeric() || c == '-' => c,
        _ => '_',
    };
    match name.chars().map(fine).collect::<String>() {
        s if s.is_empty() => "sound".into(),
        s => s,
    }
}

/// Written aside first: whoever is reading never finds half of it.
fn write(file: &Path, text: &str) -> Result<()> {
    let new = file.with_extension("auri.new");
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, file))
        .with_context(|| format!("write {}", file.display()))
}

/// The project of a spreadsheet, beside it: made at this rate if there is none.
pub fn of_sheet(sheet: &Path, rate: u32) -> Result<PathBuf> {
    let sheet = std::path::absolute(sheet)?;
    let name = sheet.file_stem().unwrap_or_default().to_string_lossy();
    let folder = sheet.parent().unwrap_or(Path::new(""));
    let file = folder.join(&*name).join(format!("{name}.{EXTENSION}"));
    match file.is_file() {
        true => Ok(file),
        false => create(folder, &name, Start::Script(&sheet), Some(rate)),
    }
}

/// What a new project starts with.
pub enum Start<'a> {
    Empty,
    /// The lines of a spreadsheet.
    Script(&'a Path),
    /// A sound to edit.
    Audio(&'a Path),
}

/// Makes `folder/NAME/NAME.auri` with its folders, and returns the file.
/// Without a `rate` it is the sound's own, or the usual one.
pub fn create(folder: &Path, name: &str, start: Start<'_>, rate: Option<u32>) -> Result<PathBuf> {
    rate.map_or(Ok(()), check_rate)?;
    let name = name.trim();
    let bad = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.is_empty() || name.contains(bad) || name.starts_with('.') || name.ends_with('.') {
        bail!("“{name}” can't be the name of a folder");
    }
    let home = std::path::absolute(folder)?.join(name);
    if home.exists() {
        bail!("there is already a “{name}” in {}", folder.display());
    }
    let mut project = Project::new();
    project.sample_rate = rate.unwrap_or(usual_rate());
    if let Start::Script(path) = start {
        sheet::read(path)?.sound()?;
        project.ripple = true;
    }
    if let (Start::Audio(path), None) = (&start, rate) {
        project.sample_rate = decode_file(path, &|_| {})?.sample_rate();
    }
    for folder in [
        REFERENCES,
        SCRIPTS,
        EFFECT_FILES,
        EXTRACTED,
        EXTRACTED_SCRIPTS,
    ] {
        std::fs::create_dir_all(home.join(folder))
            .with_context(|| format!("create {}", home.display()))?;
    }
    let file = home.join(format!("{name}.{EXTENSION}"));
    write(&file, &toml::to_string(&project)?)?;
    let mut session = Session::open(&file)?;
    if let Start::Script(path) = start {
        let script = session.read_script(path)?;
        // Only the tracks of its lines.
        session.project.tracks.clear();
        session.take_script(&script)?;
    }
    if let Start::Audio(path) = start {
        let clip = session.import(path, FIRST_TRACK, 0.0)?;
        let ending = Format::of_file(path).unwrap_or_default().ending();
        let p = &mut session.project;
        let file = format!("{}.{ending}", p.clips[clip].name);
        p.add_marker(&file, FIRST_TRACK, p.span(clip).unwrap_or((0.0, 1.0)))?;
    }
    session.save()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::write_wav_i16;

    const RATE: u32 = 48_000;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("auriscope-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Silence, a second of voice, silence.
    fn voice() -> Vec<f32> {
        let on = |i: usize| (RATE as usize / 2..RATE as usize * 3 / 2).contains(&i);
        let wave = |i: usize| (i as f32 * 0.03).sin() * 0.5;
        (0..RATE as usize * 2)
            .map(|i| if on(i) { wave(i) } else { 0.0 })
            .collect()
    }

    #[test]
    fn the_master_goes_anywhere_among_the_tracks() {
        let mut p = Project::new();
        for name in ["a", "b", "c"] {
            p.add_track(name).unwrap();
        }
        let names = |p: &Project| -> String {
            let name = |i: usize| p.tracks.get(i).map_or("M", |t| &t.name).to_owned();
            p.listed().into_iter().map(name).collect()
        };
        assert_eq!(names(&p), "abcM");
        assert_eq!(p.move_track(3, 0).unwrap(), 3);
        assert_eq!(names(&p), "Mabc");
        assert_eq!(p.move_track(2, 0).unwrap(), 0);
        assert_eq!(names(&p), "cMab");
        let text = toml::to_string(&p).unwrap();
        assert_eq!(names(&Project::parse(&text).unwrap()), "cMab");
        p.remove_track(0).unwrap();
        assert_eq!(names(&p), "Mab");
        assert!(p.move_track(0, 3).is_err());
        // Last again, and what is added goes over it.
        p.move_track(2, 2).unwrap();
        p.add_track("d").unwrap();
        assert_eq!((names(&p), p.master_at), ("abdM".into(), None));
        // So it is when the one under it is removed.
        p.move_track(3, 2).unwrap();
        p.remove_track(2).unwrap();
        p.add_track("e").unwrap();
        assert_eq!((names(&p), p.master_at), ("abeM".into(), None));
    }

    #[test]
    fn tracks_go_to_groups_and_nothing_is_on_one() {
        let mut p = Project::new();
        for t in ["A", "B"] {
            p.add_track(t).unwrap();
        }
        let (voices, all) = (p.add_group("Voices").unwrap(), p.add_group("All").unwrap());
        p.route(0, "voices").unwrap();
        p.route(voices, "All").unwrap();
        assert_eq!(
            (p.above(0), p.below(all)),
            (vec![voices, all], vec![0, voices])
        );
        let back = Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);

        // Not round, not to a track, and nothing on it.
        assert!(p.clone().route(all, "Voices").is_err());
        assert!(p.clone().route(all, "All").is_err());
        assert!(p.clone().route(0, "B").is_err());
        let mut on = p.clone();
        on.add_marker("x", "Voices", (0.0, 1.0)).unwrap();
        assert!(on.check().is_err());
        let mut whole = p.clone();
        let kind = crate::effects::TABLE
            .iter()
            .find(|k| k.key == "pitch")
            .unwrap();
        whole.tracks[voices].effects.push(Effect::new(kind));
        assert!(whole.check().is_err());

        p.rename_track(voices, "People").unwrap();
        assert_eq!(p.tracks[0].output, "People");
        p.remove_track(voices).unwrap();
        assert_eq!(p.tracks[0].output, "All");
        p.route(0, "master").unwrap();
        assert_eq!(p.output(0), None);
        // A group is no other track for clips.
        p.remove_track(1).unwrap();
        assert!(p.remove_track(0).is_err());
        p.check().unwrap();
    }

    #[test]
    fn what_is_brought_in_is_not_loud() {
        let dir = dir("quieter");
        let file = create(&dir, "Q", Start::Empty, None).unwrap();
        let mut s = Session::open(&file).unwrap();
        let score = Score::default();
        let c = s.write_notes(None, FIRST_TRACK, 0.0, &score).unwrap();
        let mid = s.folder().join(&s.project.clips[c].takes[0].file);
        // Something is there already, and its volume is as it was.
        s.quieter(FIRST_TRACK);
        assert_eq!(s.project.tracks[0].volume_db, 0.0);
        s.project.add_track("New").unwrap();
        s.project.add_track("Set").unwrap();
        s.project.tracks[2].volume_db = -3.0;
        for t in ["New", "Set"] {
            s.quieter(t);
        }
        assert_eq!(s.project.tracks[1].volume_db, IMPORTED);
        assert_eq!(s.project.tracks[2].volume_db, -3.0);
        assert!(mid.is_file());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_folder_keeps_its_tracks_together() {
        let mut p = Project::new();
        for name in ["a", "b", "c"] {
            p.add_track(name).unwrap();
        }
        let f = p.add_folder("f").unwrap();
        let seen = |p: &Project| -> String {
            let one = |t: &Track| match &*t.inside {
                "" => t.name.clone(),
                of => format!("{of}/{}", t.name),
            };
            p.tracks.iter().map(one).collect::<Vec<_>>().join(" ")
        };
        let at = |p: &Project, name: &str| p.track(name).unwrap();
        p.put_in(0, Some(f)).unwrap();
        assert_eq!(seen(&p), "b c f f/a");
        // After what is in it.
        let (b, f) = (at(&p, "b"), at(&p, "f"));
        p.put_in(b, Some(f)).unwrap();
        assert_eq!(seen(&p), "c f f/a f/b");
        // Between two of them it is in it; after the last it is not.
        p.move_track(0, 2).unwrap();
        assert_eq!(seen(&p), "f f/a f/c f/b");
        let c = at(&p, "c");
        p.move_track(c, 0).unwrap();
        assert_eq!(seen(&p), "c f f/a f/b");
        assert_eq!(p.inside_there(0, 3), None);
        // What is in it can be its last, and right under its name is its first.
        let a = at(&p, "a");
        p.move_track(a, 3).unwrap();
        assert_eq!(seen(&p), "c f f/b f/a");
        assert_eq!(p.inside_there(0, 1), Some(1));
        // It goes with all that is in it.
        p.move_track(1, 0).unwrap();
        assert_eq!(seen(&p), "f f/b f/a c");
        // One in the other, but not in itself.
        let g = p.add_folder("g").unwrap();
        p.put_in(at(&p, "f"), Some(g)).unwrap();
        assert_eq!(seen(&p), "c g g/f f/b f/a");
        assert!(p.put_in(at(&p, "g"), p.track("f")).is_err());
        p.check().unwrap();
        let g = at(&p, "g");
        p.tracks[g].closed = true;
        assert!(p.hidden(at(&p, "a")) && !p.hidden(g));
        // Nothing sounds on it.
        p.tracks[g].volume_db = -3.0;
        assert!(p.check_groups().is_err());
        p.tracks[g].volume_db = 0.0;
        p.rename_track(at(&p, "f"), "h").unwrap();
        assert_eq!(seen(&p), "c g g/h h/b h/a");
        // Without it, they are where it was.
        p.remove_track(at(&p, "h")).unwrap();
        assert_eq!(seen(&p), "c g g/b g/a");
        p.put_in(at(&p, "b"), None).unwrap();
        assert_eq!(seen(&p), "c g g/a b");
        let read = Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        assert_eq!(read, p);
    }

    #[test]
    fn sections_go_on_until_the_next_one() {
        let mut p = Project::new();
        p.tempo.bpm = 120.0;
        p.add_section(Some("Verse 1"), 0.0).unwrap();
        p.add_section(Some("Verse 2"), 16.0).unwrap();
        // Between two, it goes between them.
        assert_eq!(p.add_section(Some("Chorus"), 8.0).unwrap(), 1);
        assert!(p.add_section(None, 8.0).is_err());
        assert_eq!(p.section(0), Some((0.0, 8.0)));
        assert_eq!(p.section(1), Some((8.0, 16.0)));
        // Nothing is there: four bars.
        assert_eq!(p.section(2), Some((16.0, 24.0)));
        assert_eq!(p.section_colour(0), p.section_colour(2));
        assert_ne!(p.section_colour(0), p.section_colour(1));
        // Not over the ones beside it.
        p.move_section(1, 20.0);
        assert_eq!(p.section(1), Some((8.0, 16.0)));
        p.move_section(1, 10.0);
        assert_eq!(p.section(0), Some((0.0, 10.0)));
        // The same bars in another tempo.
        p.set_bpm(60.0).unwrap();
        assert_eq!(p.section(1), Some((20.0, 32.0)));
        let read = Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        assert_eq!(read, p);
    }

    #[test]
    fn a_clip_belongs_to_a_marker_of_its_own_track() {
        let mut p = Project::new();
        p.add_track("ORC").unwrap();
        p.add_track("Guard").unwrap();
        p.add_marker("laugh", "ORC", (1.0, 4.0)).unwrap();
        p.add_marker("halt", "Guard", (4.0, 8.0)).unwrap();
        for (name, track) in [("a", "orc"), ("b", "GUARD"), ("c", "else")] {
            p.clips.push(Clip {
                name: name.into(),
                track: track.into(),
                start: 3.5,
                take: Some(1),
                takes: vec![Take {
                    file: "a.wav".into(),
                    secs: 2.0,
                    pieces: Vec::new(),
                }],
                ..Clip::default()
            });
        }
        let of: Vec<_> = (0..3).map(|c| p.marker_of(c)).collect();
        assert_eq!(of, [Some(0), Some(1), None]);
        // A longer one over the same seconds does not take it.
        p.add_marker("scene", "Guard", (0.0, 60.0)).unwrap();
        assert_eq!(p.marker_of(1), Some(1));
        assert_eq!((p.clip_of(0), p.clip_of(1)), (Some(0), Some(1)));
    }

    #[test]
    fn what_an_agent_writes_is_read_and_a_mistake_is_named() {
        let text = "format = 5
[[track]]
name = 'Orc'
[[track.effect]]
type = 'pitch'
semitones = -5
[[clip]]
name = 'Halt'
track = 'orc'
[[marker]]
file = 'ORC/Halt.wav'
start = 0
end = 2.5
track = 'Orc'
";
        let p = Project::parse(text).unwrap();
        assert_eq!(p.tracks[0].effects[0].get("semitones"), -5.0);
        assert!(p.tracks[0].effects_on && p.clips[0].effects_on);
        let again = Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        assert_eq!(again, p);
        let says = |from: &str, to: &str| {
            let e = Project::parse(&text.replace(from, to)).unwrap_err();
            format!("{e:#}")
        };
        assert!(says("format = 5", "").contains("not made with this version"));
        assert!(says("track = 'orc'", "track = 'elf'").contains("no track “elf”"));
        assert!(says("track = 'orc'", "trak = 'orc'").contains("trak"));
        assert!(says("ORC/Halt.wav", "../Halt.wav").contains("marker"));
        assert!(says("end = 2.5", "end = -1").contains("one after the other"));
        let master = format!("{text}[[master.effect]]\ntype = 'normalize'\n");
        assert!(format!("{:#}", Project::parse(&master).unwrap_err()).contains("master"));
    }

    /// Records a marker, as the window does.
    fn say(s: &mut Session, marker: usize, voice: &[f32]) {
        let before = s.project.clone();
        let (at, track) = (before.markers[marker].start, &before.markers[marker].track);
        let clip = match before.clip_of(marker) {
            Some(c) => c,
            None => s.record(track, at),
        };
        s.add_take(clip, &[voice.to_vec()], RATE).unwrap();
        s.project.fit_marker(marker, clip);
        s.project.follow_change(&before);
    }

    #[test]
    fn what_an_effect_works_with_is_copied_into_the_project() {
        let dir = dir("effect-files");
        let csv = dir.join("lines.csv");
        std::fs::write(&csv, "File,Text\nORC/a,One\n").unwrap();
        let mut click = vec![0.0; 480];
        click[0] = 0.5;
        let (cabinet, other) = (dir.join("cab.wav"), dir.join("more/cab.wav"));
        std::fs::create_dir_all(dir.join("more")).unwrap();
        write_wav_i16(&cabinet, RATE, &[click.clone()]).unwrap();
        write_wav_i16(&other, RATE, &[click[..240].to_vec()]).unwrap();
        let mut s = Session::open(&csv).unwrap();
        let amp = |cabinet: &Path| {
            let kind = effects::TABLE.iter().find(|k| k.key == "cabinet").unwrap();
            let mut amp = Effect::new(kind);
            amp.files[0] = cabinet.to_string_lossy().into_owned();
            amp
        };
        s.project.tracks[0].effects.push(amp(&cabinet));
        s.own_effect_files().unwrap();
        let own = "data/imported/effects/cab.wav";
        assert_eq!(s.project.tracks[0].effects[0].file("cabinet"), Some(own));
        assert!(s.folder().join(own).exists());
        assert_eq!(s.project.effect_trouble(s.folder()), None);
        // The same once more is the same file; another of its name has a number.
        s.project.master.effects = vec![amp(&cabinet), amp(&other)];
        s.own_effect_files().unwrap();
        let files: Vec<_> = s
            .project
            .master
            .effects
            .iter()
            .map(|e| e.files[0].clone())
            .collect();
        assert_eq!(files, [own, "data/imported/effects/cab_2.wav"]);
        // It is read again as it was written, and what is gone is said.
        s.save().unwrap();
        let mut s = Session::open(&s.file).unwrap();
        assert_eq!(
            s.project.master.effects[1].file("cabinet"),
            Some(&*files[1])
        );
        std::fs::remove_file(s.folder().join(own)).unwrap();
        let why = s.project.effect_trouble(s.folder());
        assert_eq!(why.as_deref(), Some("ORC: cab.wav is missing"));
        s.project.tracks[0].effects_on = false;
        s.project.master.effects.remove(0);
        assert_eq!(s.project.effect_trouble(s.folder()), None);
        // One that is no cabinet is not taken.
        s.project.master.effects.push(amp(&csv));
        assert!(s.own_effect_files().is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_script_becomes_markers_and_goes_on_where_it_was() {
        let dir = dir("project");
        let csv = dir.join("lines.csv");
        write_wav_i16(&dir.join("like.wav"), RATE, &[voice()]).unwrap();
        let sheet = |text: &str| std::fs::write(&csv, text).unwrap();
        sheet("File,Text,Reference\nORC/a,One,like.wav\nELF/b.mp3,Two,\nc,Three,\nORC/z,Last,\n");
        let mut s = Session::open(&csv).unwrap();
        let tracks: Vec<_> = s.project.tracks.iter().map(|t| t.name.clone()).collect();
        assert_eq!(tracks, ["ORC", "ELF", FIRST_TRACK]);
        // The reference is the line's, and in no track.
        assert_eq!(s.project.reference(0).as_deref(), Some("Reference/ORC/a"));
        assert_eq!(s.project.reference(1), None);
        let heard = s.project.with_references();
        assert_eq!((heard.clips.len(), heard.tracks.len()), (1, 4));
        assert!((heard.end() - 2.0).abs() < 0.01 && s.project.end() == 0.0);
        assert!(heard.clips[0].mute);
        assert_eq!(s.project.markers[1].file, "ELF/b.mp3");
        // As long as the reference, that is where the line will be.
        let a = &s.project.markers[0];
        assert!((a.end - a.start - 2.0).abs() < 0.01);
        assert!(s.project.clip_of(0).is_none());
        // Each track goes by itself.
        assert!((s.project.markers[3].start - a.end - GAP).abs() < 1e-9);
        assert_eq!([1, 2].map(|i| s.project.markers[i].start), [0.0; 2]);
        say(&mut s, 0, &voice());
        assert!((s.project.markers[0].end - 2.0).abs() < 0.01);
        // Said much longer, the next ones make room.
        let long: Vec<f32> = voice().repeat(4);
        say(&mut s, 0, &long);
        // Each is a file of its own, with the name of the track.
        let c = &s.project.clips[0];
        let files: Vec<_> = c.takes.iter().map(|t| t.file.clone()).collect();
        assert_eq!(
            files,
            ["ORC_0001", "ORC_0002"].map(|n| PathBuf::from(format!("{RAW}/{n}.wav")))
        );
        assert_eq!((&*c.name, &*c.shown()), ("ORC_0001", "ORC_0002"));
        let m = &s.project.markers;
        assert!((m[3].start - m[0].end - GAP).abs() < 1e-6);
        assert_eq!(m[1].start, 0.0, "nothing moves on the others");
        let mut p = s.project.clone();
        p.markers[1].start += 9.0;
        p.markers[1].end += 9.0;
        p.arrange();
        assert!((p.markers[1].start, p.markers[2].start) == (0.0, 0.0));
        assert!((p.markers[3].start - s.project.markers[3].start).abs() < 1e-9);
        let had = s.project.markers.clone();
        // What was recorded where there was no marker goes with its own.
        let clip = s.record("ELF", 20.0);
        assert_eq!(s.project.clips[clip].name, "ELF_0001");
        s.add_take(clip, &[voice()], RATE).unwrap();
        s.project
            .add_marker("ELF_0001", "ELF", (20.0, 22.0))
            .unwrap();
        s.project.remove_clip(clip);
        assert_eq!(s.project.markers, had);
        say(&mut s, 1, &voice());
        assert!(s.project.clip_of(2).is_none());

        // Its own name for a file is one the script leaves alone.
        s.project.rename_marker(0, "Better.ogg").unwrap();
        s.save().unwrap();

        // Read again: another text, a line that is gone, a new one.
        sheet("File,Text\nORC/a,One!\nELF/b.mp3,Two\nd,Four\n");
        assert_eq!(
            Session::open(&csv).unwrap().project,
            s.project,
            "not by itself"
        );
        let script = s.read_script(&csv).unwrap();
        let had = s.project.clone();
        let out = s.take_script(&script).unwrap();
        assert_eq!(out, script.outcome);
        assert_eq!(
            (out.new, out.changed),
            (vec!["d.wav".into()], vec!["Better.ogg".into()])
        );
        assert_eq!(
            (out.same, out.gone),
            (1, vec!["c.wav".into(), "ORC/z.wav".into()])
        );
        let of = |s: &Session, n: &str| s.project.markers[s.project.marker(n).unwrap()].clone();
        assert_eq!(of(&s, "Better").text, "One!");
        assert!(of(&s, "Better").reference.is_none() && of(&s, "c").is_line());
        assert_eq!(s.project.clips, had.clips);
        s.save().unwrap();

        // Who else writes the file is not written over.
        let text = std::fs::read_to_string(&s.file).unwrap();
        std::fs::write(&s.file, text + "\n# mine\n").unwrap();
        assert!(s.save().unwrap_err().is::<Changed>());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn each_track_has_its_own_names() {
        let mut p = Project::new();
        for t in ["DE", "FR"] {
            p.add_track(t).unwrap();
            p.add_marker("Halt", t, (0.0, 1.0)).unwrap();
        }
        let files = |p: &Project| -> Vec<_> { p.markers.iter().map(|m| m.file.clone()).collect() };
        assert_eq!(files(&p), ["Halt.wav", "Halt.wav"]);
        assert_eq!(
            (p.called(0), p.called(1)),
            ("DE/Halt.wav".into(), "FR/Halt.wav".into())
        );
        assert_eq!(
            [p.marker("fr/halt"), p.marker("Halt.wav")],
            [Some(1), Some(0)]
        );
        assert_eq!(p.marker_on("FR", "Halt"), Some(1));
        Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        // On one track it is another's, also with the track before it.
        for name in ["Halt", "de/Halt"] {
            let m = p.add_marker(name, "DE", (2.0, 3.0)).unwrap();
            assert!(p.markers.remove(m).id().ends_with("Halt_1"));
        }
        // What was chosen for the export is, by whatever name.
        p.export.markers = Some(vec!["FR/Halt.wav".into()]);
        p.rename_track(1, "ES").unwrap();
        assert!(p.export.has_marker(&p, 1) && !p.export.has_marker(&p, 0));
        let before = p.clone();
        p.place_marker(1, (5.0, 6.0), true, Some("DE"));
        p.follow_change(&before);
        assert_eq!(files(&p), ["Halt.wav", "Halt_1.wav"]);
        assert!(p.export.has_marker(&p, 1) && !p.export.has_marker(&p, 0));
        assert!(p.rename_marker(1, "Halt").is_err());
    }

    #[test]
    fn all_a_project_needs_is_in_its_folder() {
        let dir = dir("references");
        let wav = |name: &str, many: usize| {
            let to = dir.join("lent").join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            write_wav_i16(&to, RATE, &[voice().repeat(many)]).unwrap();
            to
        };
        let (one, _) = (wav("en/halt.wav", 1), wav("it/halt.wav", 2));
        let csv = dir.join("lent/lines.csv");
        let text = format!(
            "File,Text,Reference\nIT/a,Uno,en/halt.wav\nFR/a,Un,{}\nDE/a,Eins,it/halt.wav\nES/a,Dos,no.wav\n",
            one.display()
        );
        std::fs::write(&csv, text).unwrap();
        let file = create(&dir, "P", Start::Script(&csv), None).unwrap();
        // Lent, and gone; and the project is somewhere else.
        std::fs::rename(dir.join("lent"), dir.join("back")).unwrap();
        std::fs::rename(file.parent().unwrap(), dir.join("moved")).unwrap();
        let mut s = Session::open(&dir.join("moved/P.auri")).unwrap();
        let refers = |s: &Session| -> Vec<_> {
            let all = s.project.markers.iter().map(|m| m.reference.clone());
            all.map(|r| r.map(|r| r.file.to_string_lossy().into_owned()))
                .collect()
        };
        let own = |n: &str| Some(format!("{REFERENCES}/{n}"));
        let had = [own("halt.wav"), own("halt.wav"), own("halt_2.wav"), None];
        assert_eq!(refers(&s), had, "once each, wherever the path starts from");
        let mut files = s.project.files();
        assert!(files.iter().all(|f| s.folder().join(f).is_file()));
        files.dedup();
        assert_eq!(files.len(), 2);
        assert_eq!(
            s.project.scripts,
            [PathBuf::from(format!("{SCRIPTS}/lines.csv"))]
        );
        assert!(s.sheets()[0].is_file());

        // The same script without its references: the project has them.
        let again = s.read_script(&dir.join("back/lines.csv")).unwrap().outcome;
        assert_eq!((again.same, again.lost), (4, vec!["no.wav".into()]));
        std::fs::remove_dir_all(dir.join("back/en")).unwrap();
        std::fs::remove_dir_all(dir.join("back/it")).unwrap();
        let script = s.read_script(&dir.join("back/lines.csv")).unwrap();
        assert_eq!(s.take_script(&script).unwrap().same, 4);
        assert_eq!((refers(&s), s.project.scripts.len()), (had.to_vec(), 1));

        // Written, and read again: nothing is another, whatever was renamed.
        s.project.rename_marker(0, "Better.ogg").unwrap();
        s.project.add_marker("a", "FR", (9.0, 10.0)).unwrap();
        s.project.markers[2].min_secs = Some(0.75);
        s.project.markers[2].text = "=1984".into();
        for name in ["out.xlsx", "out.csv"] {
            let to = s.write_script(Some(&dir.join(name))).unwrap();
            let out = s.read_script(&to).unwrap().outcome;
            let none: Vec<String> = Vec::new();
            assert_eq!(
                (out.same, &out.changed, &out.new),
                (5, &none, &none),
                "{name}"
            );
        }
        let to = s.write_script(None).unwrap();
        assert!(to.starts_with(s.folder().join(EXTRACTED_SCRIPTS)));
        // Changed out there, and on another track.
        let to = dir.join("out.csv");
        let text = std::fs::read_to_string(&to).unwrap();
        std::fs::write(&to, text.replace("Eins", "Zwei").replace(",IT,", ",PT,")).unwrap();
        let script = s.read_script(&to).unwrap();
        assert_eq!(script.outcome.changed, ["Better.ogg"]);
        s.take_script(&script).unwrap();
        assert_eq!(s.project.markers[0].track, "PT");

        // Nothing out of the folder is taken from a file.
        let text = std::fs::read_to_string(&s.file).unwrap();
        for bad in ["../halt.wav", "/tmp/halt.wav"] {
            let bad = text.replace("data/raw/references/halt.wav", bad);
            assert!(Project::parse(&bad).is_err());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn it_can_go_back_to_how_it_was() {
        let dir = dir("kept");
        let file = create(&dir, "P", Start::Empty, None).unwrap();
        let mut s = Session::open(&file).unwrap();
        s.keep(false, "One").unwrap();
        s.keep(false, "The same").unwrap();
        assert_eq!(s.kept().len(), 1, "nothing changed in between");
        s.project.add_track("Two").unwrap();
        s.keep(true, "Before the client").unwrap();
        let v = s.kept().into_iter().find(|k| k.version).unwrap();
        assert_eq!((&*v.name, &*v.note), ("P v01", "Before the client"));
        assert!(Session::open(&v.file).is_err(), "it is not worked on");
        s.project.add_track("Three").unwrap();
        s.save().unwrap();
        assert_eq!(Session::back_to(&v.file).unwrap(), file);
        let s = Session::open(&file).unwrap();
        assert_eq!(s.project.tracks.len(), 2);
        let before = s.kept().into_iter().find(|k| k.note == "Before going back");
        let before = Session::read_kept(&before.unwrap().file).unwrap();
        assert_eq!(before.tracks.len(), 3);

        // The project is gone: a copy is one.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Session::back_to(&v.file).unwrap(), file);
        assert!(Session::open(&file).is_ok());

        // Of many, the last, and one of each day before.
        let old = |day: usize, hour: usize| {
            let at = format!("20{:02}-01-01 {hour:02}:00:00", 10 + day);
            let mut p = s.project.clone();
            p.kept = Some(Kept {
                at,
                note: String::new(),
            });
            let name = format!("backups/old {day} {hour}.auri");
            write(&dir.join("P").join(name), &toml::to_string(&p).unwrap()).unwrap();
        };
        (0..3).for_each(|day| (0..15).for_each(|hour| old(day, hour)));
        let mut s = s;
        s.project.add_track("Four").unwrap();
        s.keep(false, "").unwrap();
        let days: Vec<_> = s
            .kept()
            .iter()
            .filter(|k| !k.version)
            .map(|k| k.at.clone())
            .collect();
        assert_eq!(days.len(), LAST + 2);
        assert_eq!(days[LAST..], ["2011-01-01 12:00:00", "2010-01-01 14:00:00"]);
        assert!(s.kept().iter().any(|k| k.version));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_project_can_have_more_than_one_script() {
        let dir = dir("scripts");
        let sheet = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text).unwrap();
            dir.join(name)
        };
        let one = sheet("one.csv", "File,Text\nORC/a,One\nELF/b,Two\n");
        let two = sheet("two.csv", "File,Text\nORC/c,Again\nCAT/c,Meow\n");
        let mut s = Session::open(&one).unwrap();
        let script = s.read_script(&two).unwrap();
        let out = s.take_script(&script).unwrap();
        assert_eq!((out.new.len(), out.gone.len()), (2, 0));
        assert_eq!(s.project.tracks.len(), 3, "who is in both has one track");
        let m = &s.project.markers;
        assert!(m[2].start > m[0].end && m[1].start == 0.0 && m[3].start == 0.0);
        assert_eq!(s.project.scripts.len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn notes_go_with_the_tempo() {
        let dir = std::env::temp_dir().join(format!("auriscope-notes-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let file = create(&dir, "N", Start::Empty, None).unwrap();
        let mut s = Session::open(&file).unwrap();
        s.project.set_bpm(100.0).unwrap();
        let score = Score::parse("E1@0 E1@4", None, 4.0).unwrap();
        let c = s.write_notes(None, FIRST_TRACK, 2.4, &score).unwrap();
        assert!((s.project.long(c) - 4.8).abs() < 1e-9 && s.project.clips[c].is_midi());
        assert_eq!(s.notes(c).unwrap(), score);
        s.project.set_bpm(120.0).unwrap();
        let span = s.project.span(c).unwrap();
        assert!((span.0 - 2.0).abs() < 1e-9 && (span.1 - 6.0).abs() < 1e-9);
        assert!(s.project.set_bpm(0.0).is_err());
        assert_eq!(s.project.span(c), Some(span));
        // Other notes: another file, and the first is still there.
        let was = s.project.clips[c].takes[0].file.clone();
        let more = Score::parse("E1@0", None, 4.0).unwrap();
        s.write_notes(Some(c), FIRST_TRACK, 0.0, &more).unwrap();
        assert_ne!(s.project.clips[c].takes[0].file, was);
        assert!(s.folder().join(&was).is_file());
        // Brought in, on a new clip.
        let from = s.folder().join(&was);
        let new = s.import(&from, FIRST_TRACK, 8.0).unwrap();
        assert_eq!(s.notes(new).unwrap(), score);
        s.save().unwrap();
        assert_eq!(Session::open(&file).unwrap().project, s.project);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_instrument_is_set_by_files_of_the_project() {
        let dir = dir("instrument");
        let file = create(&dir, "I", Start::Empty, None).unwrap();
        let mut s = Session::open(&file).unwrap();
        let from = dir.join("x-1.vstpreset");
        std::fs::write(&from, "a").unwrap();
        assert!(s.set_instrument(0, &from, None).is_err());
        s.project.rename_track(0, "My bass").unwrap();
        s.project.tracks[0].instrument = Some(Instrument {
            plugin: "/p/Synth.vst3".into(),
            on: true,
            state: None,
            preset: None,
        });
        let mut set = |what: &str, name| {
            std::fs::write(&from, what).unwrap();
            s.set_instrument(0, &from, name).unwrap();
            let i = s.project.tracks[0].instrument.clone().unwrap();
            let state = i.state.unwrap();
            assert_eq!(
                std::fs::read_to_string(dir.join("I").join(&state)).unwrap(),
                what
            );
            (
                state.file_name().unwrap().to_string_lossy().into_owned(),
                i.preset,
            )
        };
        let warm = Some("Bass/Warm".to_owned());
        assert_eq!(
            set("a", Some("Bass/Warm")),
            ("My_bass.vstpreset".into(), warm)
        );
        assert_eq!(set("b", None), ("My_bass_2.vstpreset".into(), None));
        // As it was before: the same file.
        assert_eq!(set("a", None).0, "My_bass.vstpreset");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn clips_are_split_moved_and_make_room() {
        let dir = dir("clips");
        let wav = dir.join("My sound.wav");
        write_wav_i16(&wav, RATE, &[voice()]).unwrap();
        let file = create(&dir, "P", Start::Audio(&wav), None).unwrap();
        let mut s = Session::open(&file).unwrap();
        let p = &mut s.project;
        assert_eq!(p.markers[0].file, "My_sound.wav");
        let marker = |p: &Project| (p.markers[0].start, p.markers[0].end);
        // Moved, the marker goes with it; split, it still holds both.
        let before = p.clone();
        p.clips[0].start = 1.0;
        p.follow_change(&before);
        assert_eq!(marker(p), (1.0, 3.0));
        let before = p.clone();
        assert_eq!(p.split(0, 0.5).unwrap(), 1);
        p.follow_change(&before);
        assert_eq!(marker(p), (1.0, 3.0));
        assert_eq!(p.clips[1].start, 1.5);
        assert!((p.long(0) - 0.5).abs() < 1e-9 && (p.long(1) - 1.5).abs() < 1e-9);
        assert!(p.split(0, 0.0).is_err());
        // What is on another track is not its own.
        p.add_track("Music").unwrap();
        let other = Clip {
            name: "tune".into(),
            track: "Music".into(),
            start: 0.5,
            ..p.clips[0].clone()
        };
        p.clips.push(other);
        let before = p.clone();
        p.clips[0].start = 0.9;
        p.follow_change(&before);
        assert!((marker(p).0 - 0.9).abs() < 1e-9 && marker(p).1 == 3.0);
        *p = before.clone();
        for c in &mut p.clips[..2] {
            c.track = "Music".into();
        }
        p.follow_change(&before);
        assert_eq!(p.markers[0].track, "Music");
        // Longer than what is under it, it stays when that goes away.
        *p = before.clone();
        p.markers[0].end = 3.5;
        let longer = p.clone();
        for c in &mut p.clips[..2] {
            (c.track, c.start) = ("Music".into(), c.start + 9.0);
        }
        p.follow_change(&longer);
        assert_eq!((&*p.markers[0].track, marker(p)), ("Track 1", (1.0, 3.5)));
        *p = before;
        p.clips.pop();
        p.remove_track(1).unwrap();
        // The marker, moved, takes them along.
        p.place_marker(0, (0.0, 2.0), true, None);
        assert_eq!((p.clips[0].start, p.clips[1].start), (0.0, 0.5));
        // To another track and over what is there: that one stays.
        p.add_track("Other").unwrap();
        let there = Clip {
            name: "there".into(),
            track: "Other".into(),
            start: 5.0,
            ..p.clips[0].clone()
        };
        let mut q = p.clone();
        q.clips.push(there);
        q.place_marker(0, (5.0, 7.0), true, Some("Other"));
        let at: Vec<_> = q.clips.iter().map(|c| (&*c.track, c.start)).collect();
        assert_eq!(at, [("Other", 5.0), ("Other", 5.5), ("Other", 5.0)]);
        assert_eq!(q.markers[0].track, "Other");
        p.remove_track(1).unwrap();
        p.markers.clear();
        let copy = p.duplicate(1, p.long(1));
        assert!((p.clips[copy].start - 2.0).abs() < 1e-9);
        // Slower: longer, so the ones after it move.
        p.ripple = true;
        let before = p.clone();
        let slow = "[[effect]]\ntype='stretch'\ntimes=2";
        p.clips[0].effects = effects::Preset::parse(slow).unwrap().effects;
        p.follow_change(&before);
        assert!((p.clips[1].start - 1.0).abs() < 1e-9);
        p.rename_track(0, "Voice").unwrap();
        assert!(p.clips.iter().all(|c| c.track == "Voice"));
        assert!(p.remove_track(0).is_err());
        assert!(p.rename_clip(0, "My_sound_1").is_err());
        let m = p.add_marker("a/b.ogg", "Voice", (0.0, 1.0)).unwrap();
        assert_eq!(p.markers[m].format(), Format::Ogg);
        p.check().unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
