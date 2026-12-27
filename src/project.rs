//! Projects: tracks with their effects, the clips on them, and the folder
//! everything of a project is in.
//!
//! ```text
//! Orc voices/
//!   Orc voices.auri     tracks, effects, clips and how they are cut, markers
//!   audio/              the recordings, as they came, never changed
//!   references/         what the lines are to sound like, copied from where the
//!                       spreadsheet says
//!   export/             what was exported, unless another folder was asked for
//! ```
//!
//! The `.auri` file is TOML. A person may read it, and a program may write it:
//! an open window follows what is written.
//!
//! A marker is a stretch of the timeline with the name of a file: it is what an
//! export makes of the tracks that are chosen. The lines of a spreadsheet are
//! markers, still to be recorded, on the track of who says them. What a line is
//! to sound like goes with it. The spreadsheet says nothing of how anything
//! sounds.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::audio::decoder::write_wav_i24;
use crate::audio::{Format, decode_file};
use crate::edit::{Edit, Piece};
use crate::effects::{self, Effect, Preset};
use crate::export::Export;
use crate::sheet::{self, Line};
use crate::take::check_id;

pub const EXTENSION: &str = "auri";
pub const AUDIO: &str = "audio";
const REFERENCES: &str = "references";
/// Of the file. A project with another number is not opened.
const FORMAT: u32 = 3;
/// Between one clip and the next, when they are put one after the other.
pub const GAP: f64 = 0.4;
pub const FIRST_TRACK: &str = "Track 1";
pub const MASTER: &str = "Master";
/// What the lines of a script are to sound like is called this, and the line.
pub const REFERENCE: &str = "Reference";

pub const VOLUME: (f32, f32) = (-60.0, 12.0);
/// Of a track on the screen.
pub const HEIGHT: (f32, f32) = (34.0, 1000.0);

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

fn none(path: &Path) -> bool {
    path.as_os_str().is_empty()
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
    /// The spreadsheets its lines come from, from the project's own folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<PathBuf>,

    /// A clip that gets longer moves the ones after it.
    #[serde(default)]
    pub ripple: bool,
    /// What it was exported with last.
    #[serde(default, skip_serializing_if = "usual")]
    pub export: Export,
    #[serde(default = "master")]
    pub master: Track,

    #[serde(default, rename = "preset", skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<Preset>,
    #[serde(default, rename = "track")]
    pub tracks: Vec<Track>,
    #[serde(default, rename = "clip")]
    pub clips: Vec<Clip>,
    #[serde(default, rename = "marker", skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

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
    /// Two channels: it records both, and its clips keep theirs. Otherwise it
    /// records one, and what it plays is one.
    #[serde(default)]
    pub stereo: bool,
    #[serde(default)]
    pub volume_db: f32,
    /// From -1, left, to 1.
    #[serde(default)]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    /// Off: none of its effects does anything.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub effects_on: bool,
    /// How tall it is on the screen, in pixels, when somebody has said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// What its lines are to sound like is heard with the rest.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hear_references: bool,
    /// And is not seen under its clips.
    #[serde(default, skip_serializing_if = "is_false")]
    pub references_folded: bool,
    /// The preset its effects came from. The effects are what counts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preset: String,
    #[serde(default, rename = "effect", skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
}

impl Track {
    fn new(name: &str, colour: &str) -> Self {
        Self {
            name: name.into(),
            colour: colour.into(),
            stereo: false,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            effects_on: true,
            height: None,
            hear_references: false,
            references_folded: false,
            preset: String::new(),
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preset: String,
    #[serde(default, rename = "effect", skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(default, rename = "recording", skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Take>,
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
    /// The file as the script calls it, when it is a line of the script: what
    /// follows is said there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub line: String,
    /// Which script, as the project calls it.
    #[serde(default, skip_serializing_if = "none")]
    pub script: PathBuf,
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

/// A list of effects as it is changed: the preset it came from, whether it is
/// heard, and the effects.
pub struct Chain<'a> {
    pub preset: &'a mut String,
    pub on: &'a mut bool,
    pub effects: &'a mut Vec<Effect>,
}

macro_rules! chain_of {
    ($of:expr) => {{
        let of = $of;
        Chain {
            preset: &mut of.preset,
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
            ripple: false,
            export: Export::default(),
            master: master(),
            presets: Vec::new(),
            tracks: Vec::new(),
            clips: Vec::new(),
            markers: Vec::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Which {
            format: Option<u32>,
        }
        let which: Which = toml::from_str(text)?;
        if which.format != Some(FORMAT) {
            bail!(
                "this project was not made with this version of Auriscope (format = {FORMAT}); its recordings are in the folder {AUDIO}"
            );
        }
        let project: Self = toml::from_str(text)?;
        project.check()?;
        Ok(project)
    }

    /// What would not work, said by name.
    pub fn check(&self) -> Result<()> {
        check_rate(self.sample_rate)?;
        self.master.check().context(MASTER)?;

        if let Some(e) = self.master.effects.iter().find(|e| e.whole()) {
            bail!("{}", not_on_master(e.kind.label));
        }
        for (i, t) in self.tracks.iter().enumerate() {
            t.check().with_context(|| format!("track “{}”", t.name))?;
            if t.name.trim().is_empty() || same(&t.name, MASTER) {
                bail!("a track can't be called “{}”", t.name);
            }
            if self.tracks[..i].iter().any(|o| same(&o.name, &t.name)) {
                bail!("two tracks are called “{}”", t.name);
            }
        }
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

    // ---- tracks ------------------------------------------------------------

    pub fn track(&self, name: &str) -> Option<usize> {
        self.tracks.iter().position(|t| same(&t.name, name))
    }

    pub fn track_of(&self, clip: usize) -> Option<&Track> {
        self.track(&self.clips.get(clip)?.track)
            .map(|t| &self.tracks[t])
    }

    /// What its scripts are called together.
    pub fn script_name(&self) -> String {
        let names = self.scripts.iter().filter_map(|s| s.file_stem());
        let names: Vec<_> = names.map(|n| n.to_string_lossy()).collect();
        match names.is_empty() {
            true => "Markers".into(),
            false => names.join(", "),
        }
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

    pub fn free_track_name(&self) -> String {
        let named = (1..).map(|n| format!("Track {n}"));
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

    /// Takes a track out, and the clips on it. Its markers stay, to be recorded
    /// on the first track that is left.
    pub fn remove_track(&mut self, track: usize) -> Result<()> {
        if self.tracks.len() < 2 {
            bail!("it is the only track");
        }
        let gone = self.tracks.remove(track).name;
        self.clips.retain(|c| !same(&c.track, &gone));
        let first = self.tracks[0].name.clone();
        for m in 0..self.markers.len() {
            if same(&self.markers[m].track, &gone) {
                self.move_to(m, &first);
            }
        }
        Ok(())
    }

    /// The effects of a track, of a clip, by its place, or of the master.
    pub fn chain(&mut self, rack: &Rack, i: usize) -> Option<Chain<'_>> {
        Some(match rack {
            Rack::Track => chain_of!(self.tracks.get_mut(i)?),
            Rack::Clip => chain_of!(self.clips.get_mut(i)?),

            Rack::Master => chain_of!(&mut self.master),
        })
    }

    /// A preset by its name: the project's own first, then the person's and
    /// Auriscope's.
    pub fn preset(&self, name: &str) -> Result<Preset> {
        match self.presets.iter().find(|p| same(&p.name, name)) {
            Some(p) => Ok(p.clone()),
            None => Preset::find(name, Path::new("")),
        }
    }

    /// Puts a preset in the project, in place of one with the same name.
    pub fn keep_preset(&mut self, preset: Preset) {
        match self
            .presets
            .iter_mut()
            .find(|p| same(&p.name, &preset.name))
        {
            Some(old) => *old = preset,
            None => self.presets.push(preset),
        }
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
        // Gone to another track together: that is where it is recorded.
        let to = now.first().map(|i| self.clips[*i].track.clone());
        let to = to.filter(|t| now.iter().all(|i| same(&self.clips[*i].track, t)));
        let ends = |p: &Self, of: &[usize]| {
            let spans: Vec<_> = of.iter().filter_map(|i| p.span(*i)).collect();
            let start = spans.iter().map(|s| s.0).reduce(f64::min)?;
            Some((start, spans.iter().map(|s| s.1).fold(start, f64::max)))
        };
        let (Some(old), Some(new)) = (ends(before, &old), ends(self, &now)) else {
            return;
        };
        if let Some(track) = to {
            self.move_to(marker, &track);
        }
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

    /// Another one like it, right after it. Its number.
    pub fn duplicate(&mut self, clip: usize) -> usize {
        let long = self.long(clip);
        let mut new = self.clips[clip].clone();
        new.name = self.free_name(&new.name);
        new.start += long;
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
            span: self.span(i),
        };
        self.clips.iter().enumerate().map(one).collect()
    }

    fn report_markers(&self) -> Vec<MarkerReport> {
        let one = |(i, m): (usize, &Marker)| MarkerReport {
            file: m.file.clone(),
            track: m.track.clone(),
            line: m.line.clone(),
            script: m.script.clone(),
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

    /// The lines as the scripts have them now. What was recorded for a line that
    /// is gone stays, under a marker like any other.
    fn follow(&mut self, scripts: &[Script]) {
        let mut old = std::mem::take(&mut self.markers);
        let there = scripts.iter().filter(|s| self.scripts.contains(&s.path));
        let lines: Vec<_> = there
            .flat_map(|s| s.lines.iter().map(move |w| (&s.path, w)))
            .collect();
        for (script, w) in lines {
            let line = &w.line;
            let is = |m: &Marker| m.script == *script && same(id(&m.line), id(&line.file));
            let known = old.iter().position(|m| m.is_line() && is(m));
            let new = known.is_none();
            let mut m = known.map(|i| old.remove(i)).unwrap_or_default();
            if self.track(&m.track).is_none() {
                let folder = line.file.split_once('/').map_or(FIRST_TRACK, |f| f.0);
                m.track = self.track_called(folder);
            }
            if new {
                // Another of the track by that name keeps it.
                let all = || old.iter().chain(&self.markers);
                let all = || all().filter(|o| same(&o.track, &m.track));
                let track = &m.track;
                let taken = |n: &str| all().any(|o| same(bare(track, o.id()), bare(track, n)));
                let own = id(&line.file);
                m.file.clone_from(&line.file);
                if taken(own) {
                    let ending = m.format().ending();
                    let mut free = (2..).map(|n| format!("{own}_{n}"));
                    let free = free.find(|n| !taken(n)).unwrap_or_default();
                    m.file = format!("{free}.{ending}");
                }
            } else if m.file == m.line {
                m.file.clone_from(&line.file);
            }
            m.line.clone_from(&line.file);
            m.script.clone_from(script);
            m.text.clone_from(&line.text);
            m.direction.clone_from(&line.direction);
            (m.min_secs, m.max_secs) = (line.min_secs, line.max_secs);
            if new {
                // After all there is on its track, also what was not looked at yet.
                let there = old.iter().filter(|o| same(&o.track, &m.track));
                let ends = there.map(|m| m.end + GAP);
                m.start = ends.fold(self.next_place(&m.track), f64::max);
                let long = w.reference.as_ref().map(|r| r.secs);
                m.end = m.start + long.unwrap_or_else(|| m.expected());
            }
            m.reference.clone_from(&w.reference);
            self.markers.push(m);
        }
        for mut m in old {
            if m.is_line() {
                m.line.clear();
                m.script = PathBuf::new();
                m.reference = None;
                self.markers.push(m);
                let last = self.markers.len() - 1;
                if self.clip_of(last).is_none() {
                    self.markers.pop();
                }
            } else {
                self.markers.push(m);
            }
        }
    }
}

impl Default for Project {
    fn default() -> Self {
        Self::new()
    }
}

pub fn not_on_master(effect: &str) -> String {
    format!("{effect} needs a whole sound: put it on a track or a clip, not on the master")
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
    /// no name: as they are, whatever is done to the tracks they are under.
    pub fn with_references(&self) -> Self {
        let mut all = self.clone();
        // No track of the person's is called nothing: once is enough.
        if self.tracks.iter().any(|t| t.name.is_empty()) {
            return all;
        }
        all.tracks.push(Track {
            stereo: true,
            // Which of them are heard is said of each.
            solo: self.tracks.iter().any(|t| t.solo),
            ..Track::new("", "")
        });
        let clips = self.references_as_clips().into_iter().map(|(m, c)| Clip {
            mute: !self.hears_reference(m),
            ..c
        });
        all.clips.extend(clips);
        all
    }

    /// Whether what a marker is to sound like is heard with the rest.
    pub fn hears_reference(&self, marker: usize) -> bool {
        let alone = self.tracks.iter().any(|t| t.solo);
        let Some(m) = self.markers.get(marker) else {
            return false;
        };
        let track = self.track(&m.track).map(|t| &self.tracks[t]);
        m.reference.is_some() && track.is_some_and(|t| t.hear_references && (t.solo || !alone))
    }

    pub fn hears_references(&self) -> bool {
        (0..self.markers.len()).any(|m| self.hears_reference(m))
    }

    /// All that is heard of it when it plays, and that is mixed.
    pub fn sounding(&self) -> Self {
        match self.hears_references() {
            true => self.with_references(),
            false => self.clone(),
        }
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
    /// What its script calls it; empty when it is not a line of one.
    pub line: String,
    pub script: PathBuf,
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
    scripts: Vec<Script>,
    /// Of the file, as it was read or written last.
    seen: u64,
}

fn mark(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// A spreadsheet as it was read last. One that was taken out of the project
/// stays here: Undo wants it back.
struct Script {
    /// As the project calls it.
    path: PathBuf,
    lines: Vec<Wanted>,
}

/// A line of the script, and its reference as the project has it.
struct Wanted {
    line: Line,
    reference: Option<Reference>,
}

/// The lines of a spreadsheet, that `script` says where it is from the project's
/// folder. Their references are copied into the project, once each.
fn lines_of(folder: &Path, script: &Path, project: &Project) -> Result<Vec<Wanted>> {
    let read = sheet::read(&folder.join(script))?;
    read.sound()?;
    let beside = folder.join(script.parent().unwrap_or(Path::new("")));
    let mut brought = HashMap::new();
    let mut all = Vec::new();
    for line in read.lines {
        let reference = match line.reference.as_ref().map(|r| beside.join(r)) {
            None => None,
            // Not there any more: the project has its own.
            Some(from) if !from.is_file() => {
                let had = project
                    .markers
                    .iter()
                    .find(|m| m.script == script && same(id(&m.line), id(&line.file)));
                let had = had.and_then(|m| m.reference.clone());
                had.filter(|r| copy_of(&r.file, &from) && folder.join(&r.file).is_file())
            }
            Some(from) => match brought.get(&from) {
                Some(known) => Option::clone(known),
                None => {
                    let new = bring(folder, &from)?;
                    brought.insert(from, new.clone());
                    new
                }
            },
        };
        all.push(Wanted { line, reference });
    }
    Ok(all)
}

/// Copies a reference into the project, unless the same sound is there. Another
/// by that name stays as it is: an earlier project may want it back. None: it
/// is no sound.
fn bring(folder: &Path, from: &Path) -> Result<Option<Reference>> {
    let Ok(audio) = decode_file(from, &|_| {}) else {
        return Ok(None);
    };
    let sound = std::fs::read(from).with_context(|| format!("read {}", from.display()))?;
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ending) = (part(from.file_stem()), part(from.extension()));
    let names = std::iter::once(stem.clone()).chain((2..).map(|n| format!("{stem}_{n}")));
    let mut files = names.map(|n| PathBuf::from(format!("{REFERENCES}/{n}.{ending}")));
    let long = sound.len() as u64;
    let is_it = |to: &Path| {
        std::fs::metadata(to).is_ok_and(|m| m.len() == long)
            && std::fs::read(to).is_ok_and(|there| there == sound)
    };
    let fits = |f: &PathBuf| !folder.join(f).exists() || is_it(&folder.join(f));
    let file = files.find(fits).context("no free name for the reference")?;
    let to = folder.join(&file);
    if !to.exists() {
        std::fs::create_dir_all(folder.join(REFERENCES))
            .and_then(|()| std::fs::write(&to, &sound))
            .with_context(|| format!("write {}", to.display()))?;
    }
    let secs = audio.info.duration_secs();
    Ok(Some(Reference { file, secs }))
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
        let mut new = Self {
            file: std::path::absolute(&file)?,
            project,
            scripts: Vec::new(),
            seen: mark(&text),
        };
        for path in new.project.scripts.clone() {
            let sheet = new.folder().join(&path);
            if !sheet.is_file() {
                bail!("the script is not there any more: {}", sheet.display());
            }
            let lines = lines_of(new.folder(), &path, &new.project)?;
            new.scripts.push(Script { path, lines });
        }
        new.settle();
        let folder = new.folder().to_path_buf();
        let takes = new.project.clips.iter_mut().flat_map(|c| &mut c.takes);
        for take in takes.filter(|t| t.secs <= 0.0) {
            take.secs = decode_file(&folder.join(&take.file), &|_| {})?
                .info
                .duration_secs();
        }
        Ok(new)
    }

    /// After the project was put back as it was before: the script still says
    /// which lines there are.
    pub fn settle(&mut self) {
        self.project.follow(&self.scripts);
        if self.project.tracks.is_empty() {
            self.project.add_track(FIRST_TRACK).ok();
        }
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

    /// The spreadsheets, where they are.
    pub fn sheets(&self) -> Vec<PathBuf> {
        let all = self.project.scripts.iter();
        all.map(|s| self.folder().join(s)).collect()
    }

    /// The lines of another spreadsheet, each on the track of who says it, after
    /// all there is. How many.
    pub fn add_script(&mut self, sheet: &Path) -> Result<usize> {
        let path = from_folder(self.folder(), &std::path::absolute(sheet)?);
        if self.project.scripts.contains(&path) {
            bail!("the project has that script already");
        }
        let lines = lines_of(self.folder(), &path, &self.project)?;
        let many = lines.len();
        self.scripts.retain(|s| s.path != path);
        self.project.scripts.push(path.clone());
        self.scripts.push(Script { path, lines });
        self.settle();
        Ok(many)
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

    /// When somebody else's is in its place, and this one is not to be lost.
    pub fn save_beside(&self) -> Result<PathBuf> {
        let beside = self.folder().join(format!("{} (mine).auri", self.name()));
        write(&beside, &toml::to_string(&self.project)?)?;
        Ok(beside)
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
        let file = PathBuf::from(format!("{AUDIO}/{name}.wav"));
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
            let file = format!("{AUDIO}/{n}.wav");
            p.clip(n).is_none() && p.marker(n).is_none() && !self.folder().join(file).exists()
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

    /// Puts a sound file on a track. The clip's number.
    pub fn import(&mut self, path: &Path, track: &str, start: f64) -> Result<usize> {
        let audio = decode_file(path, &|_| {})?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let stem = plain(&stem);
        let ending = path.extension().unwrap_or_default().to_string_lossy();
        let folder = self.folder();
        let names = std::iter::once(stem.clone()).chain((2..).map(|n| format!("{stem}_{n}")));
        let file = names
            .map(|n| PathBuf::from(format!("{AUDIO}/{n}.{ending}")))
            .find(|f| !folder.join(f).exists())
            .context("no free name for the sound")?;
        std::fs::create_dir_all(folder.join(AUDIO))?;
        std::fs::copy(path, folder.join(&file))
            .with_context(|| format!("copy {}", path.display()))?;
        let name = self.project.clip_name(&stem);
        // A track with nothing on it is as what comes first.
        let p = &mut self.project;
        let bare = !p.clips.iter().any(|c| same(&c.track, track))
            && !p.markers.iter().any(|m| same(&m.track, track));
        if let Some(t) = p.track(track).filter(|_| bare) {
            p.tracks[t].stereo = audio.channels.len() > 1;
        }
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

/// The project of a spreadsheet, made at this rate if there is none yet.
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

/// A spreadsheet as a project in this folder calls it: beside each other, the
/// two can move together.
fn from_folder(home: &Path, sheet: &Path) -> PathBuf {
    let within = sheet.strip_prefix(home).map(Path::to_path_buf);
    let beside = || {
        let beside = sheet.strip_prefix(home.parent()?).ok()?;
        Some(Path::new("..").join(beside))
    };
    let path = within.ok().or_else(beside);
    let path = path.unwrap_or_else(|| sheet.to_path_buf());
    path.to_string_lossy().replace('\\', "/").into()
}

/// What a new project starts with.
pub enum Start<'a> {
    Empty,
    /// The lines of a spreadsheet.
    Script(&'a Path),
    /// A sound to edit.
    Audio(&'a Path),
}

/// Makes `folder/NAME/NAME.auri` with its `audio` folder, and returns the file.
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
        let path = std::path::absolute(path)?;
        project.scripts = vec![from_folder(&home, &path)];
        project.ripple = true;
    }
    if let (Start::Audio(path), None) = (&start, rate) {
        project.sample_rate = decode_file(path, &|_| {})?.sample_rate();
    }
    std::fs::create_dir_all(home.join(AUDIO))
        .with_context(|| format!("create {}", home.display()))?;
    let file = home.join(format!("{name}.{EXTENSION}"));
    write(&file, &toml::to_string(&project)?)?;
    let mut session = Session::open(&file)?;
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
        let text = "format = 3
[[preset]]
name = 'Mine'
[[preset.effect]]
type = 'normalize'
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
        assert_eq!(p.preset("mine").unwrap().effects.len(), 1);
        let again = Project::parse(&toml::to_string(&p).unwrap()).unwrap();
        assert_eq!(again, p);
        let says = |from: &str, to: &str| {
            let e = Project::parse(&text.replace(from, to)).unwrap_err();
            format!("{e:#}")
        };
        assert!(says("format = 3", "").contains("not made with this version"));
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
        // Not in the mix until its track is.
        assert_eq!(s.project.sounding(), s.project);
        s.project.tracks[0].hear_references = true;
        assert_eq!(s.project.sounding().sounding().clips.len(), 1);
        assert!(!s.project.sounding().clips[0].mute);
        s.project.tracks[1].solo = true;
        assert_eq!(s.project.sounding(), s.project);
        (
            s.project.tracks[1].solo,
            s.project.tracks[0].hear_references,
        ) = (false, false);
        assert_eq!(s.project.script_name(), "lines");
        assert_eq!(Project::new().script_name(), "Markers");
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
            ["audio/ORC_0001.wav", "audio/ORC_0002.wav"].map(PathBuf::from)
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

        // Another text, a line that is gone with its recording, a new one.
        sheet("File,Text\nORC/a,One!\nd,Four\n");
        let mut s = Session::open(&csv).unwrap();
        let of = |s: &Session, n: &str| s.project.markers[s.project.marker(n).unwrap()].clone();
        assert_eq!(of(&s, "Better").text, "One!");
        assert!(!of(&s, "ELF/b").is_line() && of(&s, "d").is_line());
        assert!(s.project.marker("c").is_none());
        assert!(s.project.markers.iter().all(|m| m.reference.is_none()));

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
    fn the_references_are_copied_into_the_project() {
        let dir = dir("references");
        let wav = |name: &str, secs: usize| {
            let to = dir.join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            write_wav_i16(&to, RATE, &[voice().repeat(secs)]).unwrap();
            to
        };
        let (one, _) = (wav("en/halt.wav", 1), wav("it/halt.wav", 2));
        let csv = dir.join("lines.csv");
        let text = format!(
            "File,Text,Reference\nIT/a,Uno,en/halt.wav\nFR/a,Un,{}\nDE/a,Eins,it/halt.wav\n",
            one.display()
        );
        std::fs::write(&csv, text).unwrap();
        let open = || {
            let mut s = Session::open(&csv).unwrap();
            s.save().unwrap();
            let all = s.project.markers.iter().map(|m| m.reference.clone());
            let all = all.map(|r| r.map(|r| r.file.to_string_lossy().into_owned()));
            all.map(Option::unwrap_or_default).collect::<Vec<_>>()
        };
        let own = ["halt.wav", "halt.wav", "halt_2.wav"].map(|n| format!("{REFERENCES}/{n}"));
        assert_eq!(open(), own, "once each, wherever the path starts from");
        assert_eq!(open(), own);
        let there = || std::fs::read_dir(dir.join("lines/references")).unwrap();
        assert_eq!(there().count(), 2);
        // Another sound in its place is another file; gone, the project has it.
        wav("en/halt.wav", 3);
        let new = open();
        assert_eq!(new[0], format!("{REFERENCES}/halt_3.wav"));
        std::fs::remove_dir_all(dir.join("en")).unwrap();
        std::fs::remove_dir_all(dir.join("it")).unwrap();
        assert_eq!(open(), new);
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
        let two = sheet("two.csv", "File,Text\nORC/a,Again\nCAT/c,Meow\n");
        let mut s = Session::open(&one).unwrap();
        assert_eq!(s.add_script(&two).unwrap(), 2);
        assert!(s.add_script(&two).is_err());
        let names = |s: &Session| -> Vec<_> {
            let all = s.project.markers.iter();
            all.map(|m| (m.file.clone(), m.track.clone())).collect()
        };
        let all = names(&s);
        let of = |f: &str, t: &str| (f.to_owned(), t.to_owned());
        assert_eq!(all[2..], [of("ORC/a_2.wav", "ORC"), of("CAT/c.wav", "CAT")]);
        assert_eq!(s.project.tracks.len(), 3, "who is in both has one track");
        let m = &s.project.markers;
        assert!(m[2].start > m[0].end && m[1].start == 0.0 && m[3].start == 0.0);
        s.save().unwrap();
        let again = Session::open(&s.file).unwrap();
        assert_eq!((names(&again), again.sheets().len()), (all, 2));
        // Undone, its lines are gone; done again, they are back.
        let had = s.project.clone();
        s.project.scripts.pop();
        s.settle();
        assert_eq!(s.project.markers.len(), 2);
        s.project = had;
        s.settle();
        assert_eq!(s.project.markers.len(), 4);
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
        let copy = p.duplicate(1);
        assert!((p.clips[copy].start - 2.0).abs() < 1e-9);
        // Slower: longer, so the ones after it move.
        p.ripple = true;
        let before = p.clone();
        let slow = "[[effect]]\ntype='stretch'\ntimes=2";
        p.clips[0].effects = Preset::parse(slow).unwrap().effects;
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
