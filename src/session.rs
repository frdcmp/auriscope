//! Recording from a script: what is to be said, what was said, and whether it
//! will do.
//!
//! A script is a TOML file listing lines. Each line is read aloud into the
//! microphone, measured on the spot, and kept or done again. The results are
//! plain WAV files and one JSON report, so whoever wrote the script — a person
//! or a program — can pick up from there, and send some lines back with a
//! reason. There is no window in here: this is everything that can be tested
//! without one.
//!
//! A project (`NAME.auri`) is a script that keeps its own results: whoever
//! writes it writes the lines, and Auriscope writes under them which takes
//! there are, which one was kept and how it was edited. See [`crate::project`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::analysis::stats::CLIP_THRESHOLD;
use crate::audio::DecodedAudio;
use crate::audio::decoder::write_wav_i24;
use crate::audio::{Format, encode};
use crate::edit::{Edit, Piece};
use crate::effects::Preset;
use crate::project;
use crate::sheet;

/// The report's file name, in the output folder.
pub const REPORT: &str = "session.json";
/// Where every take goes, kept or not. Nothing recorded is ever deleted.
const TAKES: &str = "takes";
/// Where the kept recordings go with their effects on.
const EFFECTS: &str = "fx";
/// What is left around the voice in a kept file. More after than before: a
/// voice starts at once and fades out.
const BEFORE_SECS: f64 = 0.06;
const AFTER_SECS: f64 = 0.12;
/// So that the ends don't click.
const EDGE_FADE: f64 = 0.005;
/// How far under its loudest instant a voice still counts as one. Further
/// down there are breaths, chairs and the key being pressed.
const VOICE_RANGE_DB: f32 = 25.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[serde(default)]
    pub title: String,
    /// Who is to record it.
    #[serde(default)]
    pub speaker: String,
    /// The language of the lines; the window is in English.
    #[serde(default)]
    pub language: String,
    /// The folder for the recordings, from the script's own folder.
    #[serde(default = "recordings")]
    pub out: PathBuf,
    /// Part of the microphone's name. Left out: the system's default one.
    pub mic: Option<String>,
    /// The effects for every line without its own: a preset's name, or a file.
    pub preset: Option<String>,
    /// A project made from a sound, to edit it: there is nothing to read.
    #[serde(default)]
    pub sound: bool,
    /// A project's: the spreadsheet its lines come from, from its own folder.
    #[serde(rename = "script", default)]
    pub source: Option<PathBuf>,
    #[serde(default)]
    pub checks: Checks,
    #[serde(rename = "line", default)]
    pub lines: Vec<Line>,
    /// A project's: what was recorded so far.
    #[serde(rename = "recording", default)]
    pub recordings: Vec<project::Recording>,
    /// The script's own folder.
    #[serde(skip)]
    pub folder: PathBuf,
    /// The project's file, when it is one.
    #[serde(skip)]
    pub project: Option<PathBuf>,
    /// The spreadsheet that was read, wherever it was found.
    #[serde(skip)]
    pub sheet: Option<PathBuf>,
}

fn recordings() -> PathBuf {
    "recordings".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The name of its file; `/` makes folders. Its ending is the format:
    /// `.mp3`, `.flac`, `.ogg`, or `.wav`, which may be left out.
    pub id: String,
    /// What is read, or done.
    pub text: String,
    /// How: the mood, the situation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub direction: String,
    /// A sound to hear before recording: its path, from the script's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// How long it should last, silence around it not counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_secs: Option<f64>,
    /// How many different versions are wanted: `id_1`, `id_2`… Left out: one,
    /// called `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variants: Option<usize>,
    /// Its effects, instead of the script's; empty for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Asks for a line already recorded to be done again, and says why. The
    /// same reason asks only once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retake: Option<String>,
}

/// When a take is worth a warning. Nothing here stops a person from keeping it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Checks {
    /// How far from `target_secs` is still fine, as a part of it.
    pub tolerance: f64,
    pub min_peak_dbfs: f32,
    /// The voice's level over the room's.
    pub min_voice_over_noise_db: f32,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            tolerance: 0.35,
            min_peak_dbfs: -24.0,
            min_voice_over_noise_db: 20.0,
        }
    }
}

/// One file to be recorded: a line, or one of its variants.
#[derive(Debug, Clone, Default)]
pub struct Slot {
    /// The name of its file, without the ending.
    pub id: String,
    pub format: Format,
    pub text: String,
    pub direction: String,
    pub reference: Option<PathBuf>,
    pub target_secs: Option<f64>,
    pub min_secs: Option<f64>,
    pub max_secs: Option<f64>,
    /// Which variant, of how many.
    pub variant: Option<(usize, usize)>,
    /// Its name in the script, or the file's.
    pub preset_name: String,
    pub preset: Option<Preset>,
    pub retake: Option<String>,
}

impl Slot {
    /// The name of its file.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.id, self.format.ending())
    }

    fn wear(&mut self, name: &str, folder: &Path) -> Result<()> {
        self.preset = match name {
            "" => None,
            _ => Some(Preset::find(name, folder)?),
        };
        self.preset_name = name.to_owned();
        Ok(())
    }
}

pub(crate) fn check_id(id: &str) -> Result<()> {
    let part_ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if !id.split('/').all(part_ok) || matches!(id.split('/').next(), Some(TAKES | EFFECTS)) {
        bail!("“{id}” can't be a file name: letters, digits, _ - . and / for folders");
    }
    Ok(())
}

/// The lines of a spreadsheet, with their references found.
fn lines_of(sheet: &Path) -> Result<Vec<Line>> {
    let read = sheet::read(sheet)?;
    read.sound()?;
    let folder = std::path::absolute(sheet.parent().unwrap_or(Path::new("")))?;
    let mut lines = read.lines;
    for line in &mut lines {
        if let Some(r) = &mut line.reference {
            *r = folder.join(&*r).to_string_lossy().into_owned();
        }
    }
    Ok(lines)
}

/// How long the voice in a sound lasts, the silence around it not counted.
pub fn voice_length(path: &Path) -> Option<f64> {
    let audio = crate::audio::decode_file(path, &|_| {})
        .inspect_err(|e| log::warn!("reference {}: {e:#}", path.display()))
        .ok()?;
    let slot = Slot::default();
    let m = measure(
        audio.channels.first()?,
        audio.sample_rate(),
        &slot,
        &Checks::default(),
    );
    let secs = if m.voice_secs > 0.0 {
        m.voice_secs
    } else {
        audio.info.duration_secs()
    };
    (secs > 0.0).then_some(secs)
}

impl Script {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let mut script: Script =
            toml::from_str(&text).with_context(|| format!("in {}", path.display()))?;
        let base = path.parent().unwrap_or(Path::new(""));
        script.folder = base.to_path_buf();
        if path.extension().is_some_and(|e| e == project::EXTENSION) {
            script.out = base.to_path_buf();
            script.project = Some(path.to_path_buf());
            if let Some(source) = &script.source {
                let sheet = project::bring_sheet(base, source)?;
                script.lines = lines_of(&sheet)?;
                script.sheet = Some(sheet);
            }
        } else {
            script.out = base.join(&script.out);
        }
        script.lengths_from_references();
        script.slots()?;
        Ok(script)
    }

    /// A line that says no length is to last as long as its reference.
    fn lengths_from_references(&mut self) {
        for line in &mut self.lines {
            if line
                .target_secs
                .or(line.min_secs)
                .or(line.max_secs)
                .is_none()
                && let Some(r) = &line.reference
            {
                line.target_secs = voice_length(&self.folder.join(r));
            }
        }
    }

    /// Every file there is to record, in order.
    pub fn slots(&self) -> Result<Vec<Slot>> {
        let mut slots: Vec<Slot> = Vec::new();
        for line in &self.lines {
            let (id, format) = Format::split(&line.id)?;
            check_id(id)?;
            if line.text.trim().is_empty() {
                bail!("line “{}” has no text", line.id);
            }
            let lengths = [line.target_secs, line.min_secs, line.max_secs];
            if lengths
                .iter()
                .flatten()
                .any(|s| !s.is_finite() || *s <= 0.0)
            {
                bail!("line “{}”: a length is more than 0 seconds", line.id);
            }
            let n = line.variants.unwrap_or(1);
            if n == 0 || n > 99 {
                bail!("line “{}”: from 1 to 99 variants", line.id);
            }
            let wanted = line.preset.as_ref().or(self.preset.as_ref());
            let preset = wanted
                .filter(|p| !p.is_empty())
                .map(|p| Preset::find(p, &self.folder))
                .transpose()
                .with_context(|| format!("line “{}”", line.id))?;
            let around = |k: f64| line.target_secs.map(|t| t * k);
            for i in 1..=n {
                slots.push(Slot {
                    id: match line.variants {
                        Some(_) => format!("{id}_{i}"),
                        None => id.to_owned(),
                    },
                    format: format.unwrap_or_default(),
                    text: line.text.clone(),
                    direction: line.direction.clone(),
                    reference: line.reference.as_ref().map(|r| self.folder.join(r)),
                    target_secs: line.target_secs,
                    min_secs: line.min_secs.or(around(1.0 - self.checks.tolerance)),
                    max_secs: line.max_secs.or(around(1.0 + self.checks.tolerance)),
                    variant: (n > 1).then_some((i, n)),
                    preset_name: wanted.cloned().unwrap_or_default(),
                    preset: preset.clone(),
                    retake: line.retake.clone(),
                });
            }
        }
        if slots.is_empty() {
            bail!("the script has no lines: [[line]] with id and text");
        }
        let mut seen = std::collections::HashSet::new();
        // Windows and macOS don't tell the case of a file name.
        if let Some(twice) = slots.iter().find(|s| !seen.insert(s.id.to_lowercase())) {
            bail!("two lines are called “{}”", twice.id);
        }
        Ok(slots)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// Nothing was said.
    Silent,
    Clipped,
    TooQuiet,
    Noisy,
    TooShort,
    TooLong,
    /// The voice was already there at the first instant, or still at the last.
    CutStart,
    CutEnd,
}

/// What a take measures.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Measure {
    /// The whole recording.
    pub recorded_secs: f64,
    /// From the first sound to the last.
    pub voice_secs: f64,
    pub voice_start_secs: f64,
    pub peak_dbfs: f32,
    pub noise_dbfs: f32,
    pub clipped_samples: usize,
    pub problems: Vec<Problem>,
}

/// The samples of the channel the voice is in. An interface with two inputs
/// records two channels, and the microphone is on one of them.
pub fn voice_channel(interleaved: &[f32], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let energy = |c: usize| -> f64 {
        interleaved
            .iter()
            .skip(c)
            .step_by(channels)
            .map(|s| f64::from(*s) * f64::from(*s))
            .sum()
    };
    let best = (0..channels)
        .map(|c| (c, energy(c)))
        // The first of equals: a mono microphone shown as stereo.
        .fold(
            (0, -1.0),
            |best, now| if now.1 > best.1 { now } else { best },
        )
        .0;
    interleaved
        .iter()
        .skip(best)
        .step_by(channels)
        .copied()
        .collect()
}

const FRAME_SECS: f64 = 0.01;

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// Without what is under a voice: a knock on the table, a hand on the
/// microphone. Two first-order high-passes; only for measuring.
fn without_thumps(samples: &[f32], rate: u32) -> Vec<f32> {
    const HZ: f32 = 200.0;
    let k = 1.0 / (1.0 + std::f32::consts::TAU * HZ / rate.max(1) as f32);
    let mut out = samples.to_vec();
    for _ in 0..2 {
        let (mut before, mut last) = (0.0, 0.0);
        for s in &mut out {
            last = k * (last + *s - before);
            before = std::mem::replace(s, last);
        }
    }
    out
}

/// Measures a take, and says what is wrong with it for this line.
///
/// `lead` is how much was recorded before the key was pressed: a voice that
/// starts inside it was not cut, and the noise is read there first.
pub fn measure(samples: &[f32], rate: u32, slot: &Slot, checks: &Checks) -> Measure {
    let secs = |n: usize| n as f64 / f64::from(rate.max(1));
    let peak = samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    let clipped_samples = samples.iter().filter(|s| s.abs() >= CLIP_THRESHOLD).count();
    let size = ((f64::from(rate) * FRAME_SECS) as usize).max(1);
    let frames: Vec<f32> = without_thumps(samples, rate)
        .chunks(size)
        .map(|f| db((f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt()))
        .collect();
    let mut sorted = frames.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |k: f64| {
        sorted
            .get(((sorted.len().max(1) - 1) as f64 * k) as usize)
            .copied()
            .unwrap_or(-120.0)
    };
    let (noise, loud) = (at(0.1), at(1.0));
    let mut out = Measure {
        recorded_secs: secs(samples.len()),
        voice_secs: 0.0,
        voice_start_secs: 0.0,
        peak_dbfs: db(peak),
        noise_dbfs: noise,
        clipped_samples,
        problems: Vec::new(),
    };
    // Voice is what stands out of the room, and is not a rustle beside it.
    let threshold = (noise + 10.0).max(loud - VOICE_RANGE_DB);
    // One frame alone is a click of the keyboard, not a voice.
    let on = |i: usize| frames[i] >= threshold;
    let pair = |i: &usize| on(*i) && on(*i + 1);
    let last = frames.len().saturating_sub(1);
    let ends = ((0..last).find(pair), (0..last).rev().find(pair));
    let (Some(first), Some(end)) = ends else {
        out.problems.push(Problem::Silent);
        return out;
    };
    if db(peak) < -50.0 || loud - noise < 6.0 {
        out.problems.push(Problem::Silent);
        return out;
    }
    let to = ((end + 2) * size).min(samples.len());
    out.voice_start_secs = secs(first * size);
    out.voice_secs = secs(to - first * size);
    let mut say = |yes: bool, p: Problem| {
        if yes {
            out.problems.push(p);
        }
    };
    say(clipped_samples > 0, Problem::Clipped);
    say(db(peak) < checks.min_peak_dbfs, Problem::TooQuiet);
    say(
        loud - noise < checks.min_voice_over_noise_db,
        Problem::Noisy,
    );
    say(
        slot.min_secs.is_some_and(|m| out.voice_secs < m),
        Problem::TooShort,
    );
    say(
        slot.max_secs.is_some_and(|m| out.voice_secs > m),
        Problem::TooLong,
    );
    say(first == 0, Problem::CutStart);
    say(end + 2 >= frames.len(), Problem::CutEnd);
    out
}

/// The voice alone, with a little air around it and no click at the ends: what
/// a take is until somebody edits it.
pub fn automatic(m: &Measure) -> Edit {
    if m.voice_secs <= 0.0 {
        return Edit::span(0.0, m.recorded_secs, 0.0);
    }
    let from = (m.voice_start_secs - BEFORE_SECS).max(0.0);
    let to = (m.voice_start_secs + m.voice_secs + AFTER_SECS).min(m.recorded_secs);
    Edit::span(from, to, EDGE_FADE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Waiting,
    Kept,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Take {
    /// From the output folder.
    pub file: PathBuf,
    /// How it was edited; left out, it is cut around the voice.
    #[serde(default, rename = "piece", skip_serializing_if = "Option::is_none")]
    pub pieces: Option<Vec<Piece>>,
    #[serde(flatten)]
    pub measure: Measure,
}

impl Take {
    pub fn edit(&self) -> Edit {
        match &self.pieces {
            Some(p) => Edit::checked(p.clone(), self.measure.recorded_secs),
            None => automatic(&self.measure),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub text: String,
    pub status: Status,
    /// The trimmed recording that was kept, from the output folder.
    pub file: Option<PathBuf>,
    /// The same with its effects on, when it has any.
    #[serde(default)]
    pub processed: Option<PathBuf>,
    /// Which of the takes it came from, counting from 0.
    pub kept_take: Option<usize>,
    pub takes: Vec<Take>,
    /// The effects chosen in the window instead of the script's; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The effects a project's finished file was made with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_with: Option<String>,
    /// The last reason for a retake that was answered.
    pub retake_done: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub title: String,
    pub speaker: String,
    pub microphone: String,
    pub sample_rate: u32,
    /// Every line was kept or skipped.
    pub complete: bool,
    pub lines: Vec<Entry>,
}

/// A script being recorded.
pub struct Session {
    pub script: Script,
    pub slots: Vec<Slot>,
    pub report: Report,
}

impl Session {
    /// Starts, or goes on from where the same folder was left.
    pub fn open(script: Script) -> Result<Self> {
        let mut slots = script.slots()?;
        let path = script.out.join(REPORT);
        let mut microphone = String::new();
        let mut before: BTreeMap<String, Entry> = if script.project.is_some() {
            let known = script.recordings.iter();
            known.map(|r| (r.id.clone(), r.entry())).collect()
        } else {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let old = serde_json::from_slice::<Report>(&bytes)
                        .with_context(|| format!("{} is not a session's report", path.display()))?;
                    microphone = old.microphone;
                    old.lines.into_iter().map(|e| (e.id.clone(), e)).collect()
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
                Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
            }
        };
        let lines: Vec<Entry> = slots
            .iter()
            .map(|slot| {
                let mut e = before.remove(&slot.id).unwrap_or(Entry {
                    id: slot.id.clone(),
                    text: String::new(),
                    status: Status::Waiting,
                    file: None,
                    processed: None,
                    kept_take: None,
                    takes: Vec::new(),
                    preset: None,
                    made_with: None,
                    retake_done: None,
                });
                // Another text is another recording.
                let changed = !e.text.is_empty() && e.text != slot.text;
                let again = slot.retake.is_some() && slot.retake != e.retake_done;
                let gone = e
                    .file
                    .as_ref()
                    .is_some_and(|f| !script.out.join(f).exists());
                // A project makes its files again by itself.
                let gone = gone && script.project.is_none();
                if changed || again || (e.status == Status::Kept && gone) {
                    e.status = Status::Waiting;
                }
                e.text = slot.text.clone();
                e
            })
            .collect();
        for (slot, entry) in slots.iter_mut().zip(&lines) {
            if let Some(name) = &entry.preset {
                slot.wear(name, &script.folder)
                    .with_context(|| format!("line “{}”", slot.id))?;
            }
        }
        if script.project.is_some() {
            for slot in &slots {
                project::bring_preset(&script.folder, &slot.preset_name)?;
            }
        }
        let report = Report {
            title: script.title.clone(),
            speaker: script.speaker.clone(),
            microphone,
            sample_rate: 0,
            complete: false,
            lines,
        };
        let mut session = Self {
            script,
            slots,
            report,
        };
        session.report.complete = session.next_waiting(0).is_none();
        // The preset may have changed since: what was kept follows it.
        for slot in 0..session.slots.len() {
            let moved = session.measure_again(slot);
            let entry = &session.report.lines[slot];
            match (entry.status, entry.kept_take) {
                (Status::Kept, Some(take))
                    if moved
                        || session.lost(slot)
                        || session.other_effects(slot)
                        || session.other_format(slot) =>
                {
                    session.cut(slot, take)?
                }
                (Status::Kept, _) if session.script.project.is_none() => session.process(slot)?,
                _ => {}
            }
        }
        let kept = |l: &Entry| l.status == Status::Kept;
        if session.script.project.is_none() && session.report.lines.iter().any(kept) {
            session.save()?;
        }
        Ok(session)
    }

    fn lost(&self, slot: usize) -> bool {
        let file = self.report.lines[slot].file.as_ref();
        self.script.project.is_some() && file.is_none_or(|f| !self.script.out.join(f).exists())
    }

    /// The script asks for other effects than the finished file has.
    fn other_effects(&self, slot: usize) -> bool {
        let with = self.report.lines[slot].made_with.as_ref();
        with.is_some_and(|w| *w != self.slots[slot].preset_name)
    }

    /// The script asks for another format than the finished file has.
    fn other_format(&self, slot: usize) -> bool {
        let file = self.report.lines[slot].file.as_ref();
        file.is_some_and(|f| Format::of_file(f).ok() != Some(self.slots[slot].format))
    }

    fn own_lines(&self) -> Result<PathBuf> {
        let one_each = self.script.lines.len() == self.slots.len();
        match &self.script.project {
            Some(file) if self.script.sheet.is_none() && one_each => Ok(file.clone()),
            _ => bail!("the lines come from the script: change them there"),
        }
    }

    /// Adds a line after another, or at the end, to a project without a
    /// script. Its number.
    pub fn insert(&mut self, after: Option<usize>, base: &str, text: &str) -> Result<usize> {
        let file = self.own_lines()?;
        self.save()?;
        let id = project::insert_line(&file, after, base, text)?;
        let at = after.map_or(self.slots.len(), |i| (i + 1).min(self.slots.len()));
        let line = Line {
            id: id.clone(),
            text: text.to_owned(),
            ..Line::default()
        };
        let preset_name = self.script.preset.clone().unwrap_or_default();
        let mut slot = Slot {
            id: id.clone(),
            text: text.to_owned(),
            ..Slot::default()
        };
        slot.wear(&preset_name, &self.script.folder)?;
        let entry = Entry {
            id,
            text: text.to_owned(),
            status: Status::Waiting,
            file: None,
            processed: None,
            kept_take: None,
            takes: Vec::new(),
            preset: None,
            made_with: None,
            retake_done: None,
        };
        self.script.lines.insert(at, line);
        self.slots.insert(at, slot);
        self.report.lines.insert(at, entry);
        self.report.complete = false;
        Ok(at)
    }

    /// Makes two lines of one, at a time of its edit. The second one's number.
    pub fn split(&mut self, slot: usize, take: usize, at: f64) -> Result<usize> {
        let entry = &self.report.lines[slot];
        let whole = entry.takes.get(take).context("no such take")?;
        let edit = whole.edit();
        let (mut left, mut right) = (edit.clone(), edit.clone());
        left.keep(edit.start(), at);
        right.keep(at, edit.end());
        if left.pieces.is_empty() || right.pieces.is_empty() {
            bail!("there is no sound on both sides of that point");
        }
        let second = Take {
            pieces: Some(right.pieces),
            ..whole.clone()
        };
        let kept = entry.status == Status::Kept && entry.kept_take == Some(take);
        let base = entry.id.trim_end_matches(|c: char| c.is_ascii_digit());
        let base = base.strip_suffix('_').unwrap_or(&entry.id).to_owned();
        let text = entry.text.clone();
        let new = self.insert(Some(slot), &base, &text)?;
        if self.slots[slot].format != Format::Wav {
            let ending = self.slots[slot].format.ending();
            self.rename(new, &format!("{}.{ending}", self.slots[new].id))?;
        }
        if let Some(name) = self.report.lines[slot].preset.clone() {
            self.slots[new].wear(&name, &self.script.folder)?;
            self.report.lines[new].preset = Some(name);
        }
        self.report.lines[slot].takes[take].pieces = Some(left.pieces);
        self.report.lines[new].takes.push(second);
        if kept {
            self.keep(slot, take)?;
            self.keep(new, 0)?;
        }
        self.save()?;
        Ok(new)
    }

    /// Another name for a line, and for its file.
    pub fn rename(&mut self, slot: usize, to: &str) -> Result<()> {
        let from = self.slots[slot].id.clone();
        let (to, format) = Format::split(to)?;
        let format = format.unwrap_or(self.slots[slot].format);
        if from == to && format == self.slots[slot].format {
            return Ok(());
        }
        check_id(to)?;
        let same = |s: &Slot| s.id.to_lowercase() == to.to_lowercase();
        if (self.slots.iter().enumerate()).any(|(i, s)| i != slot && same(s)) {
            bail!("another one is called “{to}”");
        }
        let file = self.own_lines()?;
        self.save()?;
        let written = match format {
            Format::Wav => to.to_owned(),
            _ => format!("{to}.{}", format.ending()),
        };
        let line = &mut self.script.lines[slot].id;
        project::rename_line(&file, slot, (&*line, &written), (&from, to))?;
        *line = written;
        self.slots[slot].id = to.to_owned();
        self.slots[slot].format = format;
        self.report.lines[slot].id = to.to_owned();
        let old = self.report.lines[slot].file.take();
        if let (Some(old), Some(take)) = (old, self.report.lines[slot].kept_take) {
            // Its finished file, which is made again under the new name.
            std::fs::remove_file(self.script.out.join(old)).ok();
            self.cut(slot, take)?;
        }
        self.save()
    }

    /// Takes a line out. Its recordings stay on disk.
    pub fn remove(&mut self, slot: usize) -> Result<()> {
        let file = self.own_lines()?;
        if self.slots.len() < 2 {
            bail!("it is the only one");
        }
        self.save()?;
        project::remove_line(&file, slot)?;
        self.script.lines.remove(slot);
        self.slots.remove(slot);
        self.report.lines.remove(slot);
        self.report.complete = self.next_waiting(0).is_none();
        self.save()
    }

    /// The first line still to do, from `from` on and then from the top.
    pub fn next_waiting(&self, from: usize) -> Option<usize> {
        let n = self.slots.len();
        (0..n)
            .map(|i| (from + i) % n)
            .find(|i| self.report.lines[*i].status == Status::Waiting)
    }

    /// Writes a take to disk and measures it.
    pub fn add_take(&mut self, slot: usize, samples: &[f32], rate: u32) -> Result<&Take> {
        let measure = measure(samples, rate, &self.slots[slot], &self.script.checks);
        let entry = &mut self.report.lines[slot];
        let out = &self.script.out;
        let folder = match self.script.project {
            Some(_) => project::AUDIO,
            None => TAKES,
        };
        // A number never used, whatever the report remembers.
        let file = (1..)
            .map(|n| PathBuf::from(folder).join(format!("{}.take{n}.wav", entry.id)))
            .find(|f| !out.join(f).exists())
            .context("no free name for the take")?;
        write(&out.join(&file), &[samples.to_vec()], rate, write_wav_i24)?;
        entry.takes.push(Take {
            file,
            pieces: None,
            measure,
        });
        self.report.sample_rate = rate;
        self.save()?;
        let takes = &self.report.lines[slot].takes;
        takes.last().context("the take just added")
    }

    /// Keeps a take: its voice, trimmed, becomes the line's file.
    pub fn keep(&mut self, slot: usize, take: usize) -> Result<()> {
        self.cut(slot, take)?;
        self.settle(slot, Status::Kept)
    }

    /// Puts a take's edit away; `None` goes back to the automatic one. The
    /// line's files are made by [`Session::remake`].
    pub fn set_edit(&mut self, slot: usize, take: usize, edit: Option<&Edit>) -> Result<()> {
        let takes = &mut self.report.lines[slot].takes;
        takes.get_mut(take).context("no such take")?.pieces = edit.map(|e| e.pieces.clone());
        self.save()
    }

    /// Changes a line's effects; empty for none.
    pub fn set_preset(&mut self, slot: usize, name: &str) -> Result<()> {
        self.slots[slot].wear(name, &self.script.folder)?;
        if self.script.project.is_some() {
            project::bring_preset(&self.script.folder, name)?;
        }
        self.report.lines[slot].preset = Some(name.to_owned());
        self.save()
    }

    /// Makes a kept line's files again, after its edit or its effects changed.
    pub fn remake(&mut self, slot: usize) -> Result<()> {
        let entry = &self.report.lines[slot];
        match (entry.status, entry.kept_take) {
            (Status::Kept, Some(take)) => {
                self.cut(slot, take)?;
                self.save()
            }
            _ => Ok(()),
        }
    }

    /// A take as it is heard: its edit, and the line's effects on it.
    pub fn finished(
        &self,
        slot: usize,
        audio: &DecodedAudio,
        edit: &Edit,
        dry: bool,
    ) -> Result<Vec<Vec<f32>>> {
        let sound = edit.render(&audio.channels, audio.sample_rate());
        if sound.first().is_none_or(Vec::is_empty) {
            bail!("nothing is left of this take");
        }
        match &self.slots[slot].preset {
            Some(p) if !dry => p.apply(&sound, audio.sample_rate()),
            _ => Ok(sound),
        }
    }

    /// Makes a line's files from one of its takes.
    fn cut(&mut self, slot: usize, take: usize) -> Result<()> {
        let entry = &self.report.lines[slot];
        let chosen = entry.takes.get(take).context("no such take")?;
        let audio = crate::audio::decode_file(&self.script.out.join(&chosen.file), &|_| {})?;
        let name = self.slots[slot].file_name();
        // A project's file is the finished one; a script's comes both ways.
        let project = self.script.project.is_some();
        let sound = self.finished(slot, &audio, &chosen.edit(), !project)?;
        let file = if project {
            Path::new(project::EXPORT).join(name)
        } else {
            name.into()
        };
        let rate = audio.sample_rate();
        write(&self.script.out.join(&file), &sound, rate, encode::write)?;
        let entry = &mut self.report.lines[slot];
        let before = entry.file.replace(file.clone());
        if let Some(old) = before.filter(|old| *old != file) {
            // The same sound, in the format or with the name it had.
            std::fs::remove_file(self.script.out.join(old)).ok();
        }
        entry.kept_take = Some(take);
        if project {
            entry.made_with = Some(self.slots[slot].preset_name.clone());
            Ok(())
        } else {
            self.process(slot)
        }
    }

    /// Measures again the takes there already are: the lengths asked for may
    /// have changed, or the way of measuring. True when the kept one is no
    /// longer cut where its voice is.
    fn measure_again(&mut self, slot: usize) -> bool {
        let entry = &mut self.report.lines[slot];
        let mut moved = false;
        for (i, take) in entry.takes.iter_mut().enumerate() {
            let Ok(audio) = crate::audio::decode_file(&self.script.out.join(&take.file), &|_| {})
            else {
                continue;
            };
            let rate = audio.sample_rate();
            self.report.sample_rate = rate;
            let checks = &self.script.checks;
            let now = measure(&audio.channels[0], rate, &self.slots[slot], checks);
            let before = std::mem::replace(&mut take.measure, now);
            let far = |a: f64, b: f64| (a - b).abs() > 1e-3;
            if entry.kept_take == Some(i) && take.pieces.is_none() {
                moved = far(before.voice_start_secs, take.measure.voice_start_secs)
                    || far(before.voice_secs, take.measure.voice_secs);
            }
        }
        moved
    }

    /// Makes the kept recording's version with the effects on.
    fn process(&mut self, slot: usize) -> Result<()> {
        self.report.lines[slot].processed = None;
        let entry = &self.report.lines[slot];
        let (Some(preset), Some(file)) = (&self.slots[slot].preset, &entry.file) else {
            return Ok(());
        };
        // From the take: an MP3 made from an MP3 loses twice.
        let take = entry.kept_take.and_then(|t| entry.takes.get(t));
        let from = take.map_or(file, |t| &t.file);
        let audio = crate::audio::decode_file(&self.script.out.join(from), &|_| {})?;
        let out = match take {
            Some(t) => self.finished(slot, &audio, &t.edit(), false)?,
            None => preset.apply(&audio.channels, audio.sample_rate())?,
        };
        let to = PathBuf::from(EFFECTS).join(file);
        write(
            &self.script.out.join(&to),
            &out,
            audio.sample_rate(),
            encode::write,
        )?;
        self.report.lines[slot].processed = Some(to);
        Ok(())
    }

    /// Leaves a line out, or as it was before a retake was asked for.
    pub fn skip(&mut self, slot: usize) -> Result<()> {
        self.settle(slot, Status::Skipped)
    }

    fn settle(&mut self, slot: usize, status: Status) -> Result<()> {
        let entry = &mut self.report.lines[slot];
        entry.status = status;
        entry.retake_done = self.slots[slot].retake.clone();
        self.report.complete = self.next_waiting(0).is_none();
        self.save()
    }

    pub fn save(&self) -> Result<()> {
        if let Some(file) = &self.script.project {
            return project::save(file, &self.report);
        }
        std::fs::create_dir_all(&self.script.out)
            .with_context(|| format!("create {}", self.script.out.display()))?;
        let path = self.script.out.join(REPORT);
        // Written aside first: whoever is reading never finds half of it.
        let new = path.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec_pretty(&self.report)?)?;
        std::fs::rename(&new, &path).with_context(|| format!("write {}", path.display()))
    }
}

type Writer = fn(&Path, u32, &[Vec<f32>]) -> Result<()>;

fn write(path: &Path, sound: &[Vec<f32>], rate: u32, writer: Writer) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    writer(path, rate, sound).with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn script(text: &str) -> Script {
        toml::from_str(text).unwrap()
    }

    /// A room with a voice in it, from `from` for `secs`.
    fn take(total: f64, from: f64, secs: f64, level: f32) -> Vec<f32> {
        let mut dice = 1u32;
        (0..(total * f64::from(RATE)) as usize)
            .map(|i| {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let room = (dice as f32 / u32::MAX as f32 - 0.5) * 0.002;
                let t = i as f64 / f64::from(RATE);
                let voice = t >= from && t < from + secs;
                room + if voice {
                    (t * 1400.0).sin() as f32 * level
                } else {
                    0.0
                }
            })
            .collect()
    }

    fn slot(extra: &str) -> Slot {
        script(&format!("[[line]]\nid='a'\ntext='A'\n{extra}"))
            .slots()
            .unwrap()[0]
            .clone()
    }

    #[test]
    fn variants_become_files_and_bad_names_are_refused() {
        let s = script(
            "[[line]]\nid='GOBLIN/Fight'\ntext='Get them!'\ntarget_secs=1.0\nvariants=2\n[[line]]\nid='x'\ntext='X'",
        );
        let slots = s.slots().unwrap();
        let ids: Vec<_> = slots.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["GOBLIN/Fight_1", "GOBLIN/Fight_2", "x"]);
        assert_eq!(slots[0].variant, Some((1, 2)));
        assert!((slots[0].max_secs.unwrap() - 1.35).abs() < 1e-9);
        for bad in ["../x", "/x", "a//b", "a b", "", "takes/x", "a\\\\b"] {
            let text = format!("[[line]]\nid=\"{bad}\"\ntext='X'");
            assert!(script(&text).slots().is_err(), "{bad}");
        }
        assert!(
            script("[[line]]\nid='a'\ntext='1'\n[[line]]\nid='A'\ntext='2'")
                .slots()
                .is_err()
        );
        assert!(script("title='x'").slots().is_err());
        let s = script(
            "preset='orc'\n[[line]]\nid='a'\ntext='A'\n[[line]]\nid='b'\ntext='B'\npreset=''",
        );
        let names: Vec<_> = s
            .slots()
            .unwrap()
            .into_iter()
            .map(|s| s.preset.map(|p| p.name))
            .collect();
        assert_eq!(names, [Some("Orc".into()), None]);
        assert!(
            script("preset='nope'\n[[line]]\nid='a'\ntext='A'")
                .slots()
                .is_err()
        );
    }

    #[test]
    fn a_good_take_has_no_problems_and_bad_ones_say_why() {
        let checks = Checks::default();
        let s = slot("target_secs=0.8");
        let m = measure(&take(2.0, 0.5, 0.8, 0.5), RATE, &s, &checks);
        assert_eq!(m.problems, []);
        assert!((m.voice_secs - 0.8).abs() < 0.03, "{}", m.voice_secs);
        assert!((m.voice_start_secs - 0.5).abs() < 0.02);
        let problems = |v: &[f32]| measure(v, RATE, &s, &checks).problems;
        assert_eq!(problems(&take(3.0, 0.5, 2.0, 0.5)), [Problem::TooLong]);
        assert_eq!(problems(&take(2.0, 0.5, 0.2, 0.5)), [Problem::TooShort]);
        assert_eq!(problems(&take(2.0, 0.5, 0.8, 0.03)), [Problem::TooQuiet]);
        assert_eq!(problems(&take(1.6, 0.8, 0.8, 0.5)), [Problem::CutEnd]);
        assert_eq!(problems(&take(2.0, 0.0, 0.8, 0.5)), [Problem::CutStart]);
        assert_eq!(problems(&take(2.0, 0.0, 0.0, 0.5)), [Problem::Silent]);
        assert_eq!(problems(&[]), [Problem::Silent]);
        let loud: Vec<f32> = take(2.0, 0.5, 0.8, 3.0)
            .iter()
            .map(|s| s.clamp(-1.0, 1.0))
            .collect();
        assert_eq!(problems(&loud), [Problem::Clipped]);
    }

    /// From the first real session: a rustle and a key, well over the room but
    /// far under the voice, made every take "too long".
    #[test]
    fn small_noises_around_the_voice_are_not_voice() {
        let mut v = take(2.5, 1.0, 0.8, 0.4);
        for (from, secs) in [(0.1, 0.15), (2.1, 0.1)] {
            let rustle = take(2.5, from, secs, 0.012);
            v.iter_mut().zip(rustle).for_each(|(a, b)| *a += b);
        }
        for (i, s) in v.iter_mut().enumerate().skip(RATE as usize * 22 / 10) {
            *s += (i as f32 / RATE as f32 * std::f32::consts::TAU * 25.0).sin() * 0.03;
        }
        let m = measure(&v, RATE, &slot("target_secs=0.8"), &Checks::default());
        assert_eq!(m.problems, []);
        assert!((m.voice_secs - 0.8).abs() < 0.03, "{}", m.voice_secs);
    }

    #[test]
    fn the_channel_with_the_voice_is_the_one_used() {
        let voice = take(1.0, 0.2, 0.5, 0.5);
        let both: Vec<f32> = voice.iter().flat_map(|v| [0.0001, *v]).collect();
        assert_eq!(voice_channel(&both, 2), voice);
        assert_eq!(voice_channel(&voice, 1), voice);
    }

    #[test]
    fn a_session_goes_on_where_it_was_and_does_retakes_once() {
        let dir = std::env::temp_dir().join(format!("auriscope-session-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let open = |extra: &str| {
            let mut s = script(&format!(
                "[[line]]\nid='o/a'\ntext='A'\n{extra}\n[[line]]\nid='b'\ntext='B'"
            ));
            s.out = dir.clone();
            Session::open(s).unwrap()
        };
        let sound = take(2.0, 0.5, 0.8, 0.5);
        let mut s = open("");
        s.add_take(0, &sound, RATE).unwrap();
        s.add_take(0, &sound, RATE).unwrap();
        s.keep(0, 1).unwrap();
        assert_eq!(s.next_waiting(0), Some(1));
        assert!(!s.report.complete);
        s.skip(1).unwrap();
        assert!(s.report.complete);
        let kept = crate::audio::decode_file(&dir.join("o/a.wav"), &|_| {}).unwrap();
        assert!((kept.info.duration_secs() - 0.98).abs() < 0.04);

        s.report.microphone = "Mine".into();
        s.save().unwrap();
        let again = open("").report;
        assert!(again.complete, "nothing is asked twice");
        assert_eq!(
            (again.microphone.as_str(), again.sample_rate),
            ("Mine", RATE)
        );
        let mut s = open("retake='more angry'");
        assert_eq!(s.next_waiting(0), Some(0));
        s.add_take(0, &sound, RATE).unwrap();
        assert!(dir.join("takes/o/a.take3.wav").exists());
        s.keep(0, 2).unwrap();
        assert!(open("retake='more angry'").report.complete);
        assert!(!open("retake='and faster'").report.complete);
        assert!(open("").report.lines[0].processed.is_none());
        assert!(
            open("preset='echo'").report.complete,
            "effects ask for no new recording"
        );
        let with = crate::audio::decode_file(&dir.join("fx/o/a.wav"), &|_| {}).unwrap();
        assert!(with.info.duration_secs() > kept.info.duration_secs() + 0.3);
        std::fs::remove_file(dir.join("o/a.wav")).unwrap();
        assert_eq!(
            open("").next_waiting(0),
            Some(0),
            "a file that is gone is asked for"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
