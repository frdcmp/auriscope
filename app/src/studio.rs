//! What the Studio knows: the session, one track with a marker for each line,
//! the microphone, what is being recorded and heard. It takes [`Command`]s and
//! draws nothing.
//!
//! On disk every take is a file of its own, never changed. The track is how
//! they are seen: one after the other, in the order of the lines, each as it
//! was cut.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result};
use auriscope::analysis::db_to_amp;
use auriscope::analysis::pyramid::WaveformPyramid;
use auriscope::audio::input::Input;
use auriscope::audio::{DecodedAudio, Engine, FileInfo, decode_file};
use auriscope::edit::{Edit, MAX_GAIN, MIN_GAIN, Piece, SHORTEST, STRIP_STEP};
use auriscope::effects::Preset;
use auriscope::project::{self, EXTENSION, Start};
use auriscope::session::{Problem, Script, Session, Slot, Status, Take, voice_channel};
use auriscope::sheet;
use gpui_kit::{AppContext as _, Context};

use crate::control::{Command, LineState, StudioState, Tool};
use crate::model::View;
use crate::prefs::Prefs;
use crate::text;

/// Frames of the track in a second, whatever the files have.
pub const RATE: f64 = 48_000.0;
/// Between one marker and the next.
pub const GAP: f64 = 0.4;
/// One bar of the picture of what is being recorded.
pub const BIN_SECS: f64 = 0.004;
/// Kept from before the key was pressed: people start with the key, not after.
const LEAD_SECS: f64 = 0.4;
/// Recorded after the key: the last consonant is still in the room.
const TAIL: Duration = Duration::from_millis(200);
/// Between the end of the reference and the recording.
const BREATH: Duration = Duration::from_millis(150);
/// Somebody forgot the key.
const LONGEST: Duration = Duration::from_secs(3600);
const TEST: Duration = Duration::from_secs(3);
/// How often the spreadsheet is looked at.
const WATCH: Duration = Duration::from_millis(800);
const SAID: Duration = Duration::from_secs(5);
/// Pauses longer than this are shortened to it.
const PAUSE: f64 = 0.12;

/// The session that was open last, for the report when the window closes.
pub static LAST: Mutex<Option<PathBuf>> = Mutex::new(None);

pub struct Sound {
    pub audio: Arc<DecodedAudio>,
    pub pyramid: WaveformPyramid,
}

impl Sound {
    fn new(audio: Arc<DecodedAudio>) -> Arc<Self> {
        let pyramid = WaveformPyramid::build(&audio.channels);
        Arc::new(Self { audio, pyramid })
    }
}

/// A line that has a recording, on the track.
#[derive(Clone)]
pub struct Clip {
    pub slot: usize,
    pub take: usize,
    /// Where the start of the recording would be; its edit is counted from
    /// there.
    pub base: f64,
    pub edit: Edit,
    pub sound: Arc<Sound>,
}

impl Clip {
    pub fn start(&self) -> f64 {
        self.base + self.edit.start()
    }

    pub fn end(&self) -> f64 {
        self.base + self.edit.end()
    }
}

pub enum Phase {
    Idle,
    /// The reference is heard; then, if so, the recording starts.
    Reference {
        engine: Box<Engine>,
        record: bool,
        over: Option<Instant>,
    },
    Recording {
        since: Instant,
        stop_at: Option<Instant>,
    },
    Testing(Instant),
}

/// One marker in what is heard.
struct Part {
    /// Where it is in the sound, and on the track, in seconds.
    from: f64,
    at: f64,
    long: f64,
    /// How much longer than the edit it is: an effect may change the speed.
    times: f64,
}

type Key = (Vec<(String, usize, Edit, String)>, bool);

struct Mix {
    key: Key,
    engine: Engine,
    /// Of the sound, whatever the loudspeakers have.
    rate: f64,
    parts: Vec<Part>,
}

struct Playing {
    /// Where the playhead goes back to, and where to stop.
    back: f64,
    until: Option<f64>,
}

struct Undo {
    id: String,
    file: PathBuf,
    pieces: Option<Vec<Piece>>,
}

/// Where a line goes that has no recording yet, and how long it may be.
#[derive(Clone, Copy)]
pub struct Room {
    pub at: f64,
    pub long: f64,
}

type Loaded = (PathBuf, Session, HashMap<PathBuf, Arc<Sound>>);

pub struct Studio {
    pub prefs: Prefs,
    pub session: Option<Session>,
    file: PathBuf,
    /// Which take of each line is on the track.
    pub shown: Vec<Option<usize>>,
    sounds: HashMap<PathBuf, Arc<Sound>>,
    pub clips: Vec<Clip>,
    pub room: Option<Room>,
    pub cur: usize,
    /// Which piece of the current marker.
    pub piece: usize,
    pub view: View,
    pub total: f64,
    pub head: f64,
    pub selection: Option<(f64, f64)>,
    pub tool: Tool,
    pub looping: bool,
    pub snap: bool,
    pub script_open: bool,
    pub gain_db: f32,

    pub phase: Phase,
    pub mic: Result<Input, String>,
    lead: Vec<f32>,
    buffer: Vec<f32>,
    pub level: f32,
    pub live: Vec<(f32, f32)>,
    rest: Vec<f32>,

    mix: Option<Mix>,
    playing: Option<Playing>,
    test: Option<Engine>,

    past: Vec<Undo>,
    future: Vec<Undo>,
    /// The finished file is older than its edit.
    stale: bool,
    /// Counts what changed, so that an answer that comes late is noticed.
    touched: u64,
    stamp: Option<SystemTime>,
    watched: Instant,
    pub busy: Option<&'static str>,
    pub said: Option<(String, Instant)>,
    pub error: Option<String>,
    /// The spreadsheet as it is now does not work.
    pub trouble: Option<String>,
}

/// A sound that is in no file.
fn sound(channels: Vec<Vec<f32>>, rate: u32) -> Arc<DecodedAudio> {
    let info = FileInfo {
        path: PathBuf::new(),
        container: String::new(),
        codec: String::new(),
        sample_rate: rate,
        channels: channels.len(),
        bits_per_sample: None,
        frames: channels.first().map_or(0, Vec::len),
        tags: Vec::new(),
        file_size: 0,
        modified: None,
        wav: None,
    };
    Arc::new(DecodedAudio { info, channels })
}

/// What opens in the Studio and not in the Player.
pub fn opens(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e == EXTENSION || e == "toml")
        || sheet::is_sheet(path)
}

fn first_shown(session: &Session) -> Vec<Option<usize>> {
    let lines = session.report.lines.iter();
    lines
        .map(|e| {
            let n = e.takes.len();
            e.kept_take.filter(|t| *t < n).or(n.checked_sub(1))
        })
        .collect()
}

fn load_sound(session: &Session, take: &Take) -> Result<Arc<Sound>> {
    let audio = decode_file(&session.script.out.join(&take.file), &|_| {})?;
    Ok(Sound::new(audio))
}

/// Everything slow about opening, away from the window.
fn load(path: &Path, projects: &Path) -> Result<Loaded> {
    let is = |e: &str| path.extension().is_some_and(|x| x == e);
    let file = if sheet::is_sheet(path) {
        project::of_sheet(path)?
    } else if is(EXTENSION) || is("toml") {
        path.to_path_buf()
    } else {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        project::create(projects, &free_name(projects, &stem), Start::Audio(path))?
    };
    let session = Session::open(Script::load(&file)?)?;
    let mut sounds = HashMap::new();
    for (entry, take) in session.report.lines.iter().zip(first_shown(&session)) {
        if let Some(take) = take.and_then(|t| entry.takes.get(t))
            && !sounds.contains_key(&take.file)
        {
            sounds.insert(take.file.clone(), load_sound(&session, take)?);
        }
    }
    Ok((file, session, sounds))
}

/// A folder that is not there yet.
fn free_name(folder: &Path, name: &str) -> String {
    let taken = |n: &String| folder.join(n).exists();
    let numbered = (2..).map(|i| format!("{name} {i}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|n| !taken(n))
        .unwrap_or_else(|| name.to_owned())
}

/// How much longer a preset makes a sound, without what rings after it.
fn times(preset: Option<&Preset>) -> f64 {
    let mut times = 1.0;
    for f in preset.iter().flat_map(|p| &p.effects) {
        if f.on && matches!(f.kind.key, "speed" | "stretch") {
            let at = f.kind.params.iter().position(|p| p.key == "times");
            let by = at.map_or(1.0, |i| f.values[i]);
            // Twice the speed is half the length; stretched twice, double.
            times *= if f.kind.key == "speed" { 1.0 / by } else { by };
        }
    }
    times
}

fn at_rate(ch: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return ch.to_vec();
    }
    let k = f64::from(from) / f64::from(to);
    (0..(ch.len() as f64 / k) as usize)
        .map(|i| {
            let x = i as f64 * k;
            let (a, f) = (x as usize, x.fract() as f32);
            let at = |i: usize| ch.get(i).copied().unwrap_or(0.0);
            at(a) * (1.0 - f) + at(a + 1) * f
        })
        .collect()
}

/// What the pointer holds of a piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grip {
    From,
    To,
    FadeIn,
    FadeOut,
    /// All of it, this far from its start.
    Body(f64),
}

/// The edit with piece `i` pulled to `t`, of a recording this long.
pub fn pulled(edit: &Edit, i: usize, grip: Grip, t: f64, long: f64) -> Edit {
    let mut edit = edit.clone();
    let before = i
        .checked_sub(1)
        .map_or(f64::NEG_INFINITY, |b| edit.pieces[b].end());
    let after = edit.pieces.get(i + 1).map_or(f64::INFINITY, |p| p.at);
    let p = &mut edit.pieces[i];
    let within = |v: f64, low: f64, high: f64| v.min(high).max(low);
    match grip {
        Grip::From => {
            let low = before.max(p.at - p.from).max(0.0);
            let by = within(t, low, p.end() - SHORTEST) - p.at;
            p.at += by;
            p.from += by;
        }
        Grip::To => {
            let high = after.min(p.at + long - p.from);
            p.to = p.from + within(t, p.at + SHORTEST, high) - p.at;
        }
        Grip::FadeIn => p.fade_in = within(t - p.at, 0.0, p.secs() - p.fade_out),
        Grip::FadeOut => p.fade_out = within(p.end() - t, 0.0, p.secs() - p.fade_in),
        Grip::Body(into) => p.at = within(t - into, before.max(0.0), after - p.secs()),
    }
    p.tidy();
    edit
}

/// The markers one after the other, as they are heard.
fn mixed(clips: Vec<(Clip, Option<Preset>)>) -> Result<(Arc<DecodedAudio>, Vec<Part>)> {
    let first = clips.first().context("nothing to play")?;
    let rate = first.0.sound.audio.sample_rate();
    let wide = clips.iter().map(|c| c.0.sound.audio.channels.len()).max();
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); wide.unwrap_or(1)];
    let mut parts = Vec::new();
    let mut from = 0.0;
    for (clip, preset) in clips {
        let audio = &clip.sound.audio;
        let mut made = clip.edit.render(&audio.channels, audio.sample_rate());
        if made.first().is_none_or(Vec::is_empty) {
            continue;
        }
        if let Some(p) = &preset {
            made = p.apply(&made, audio.sample_rate())?;
        }
        let times = times(preset.as_ref());
        let start = (from * f64::from(rate)) as usize;
        for (i, o) in out.iter_mut().enumerate() {
            let ch = at_rate(&made[i.min(made.len() - 1)], audio.sample_rate(), rate);
            o.resize(o.len().max(start + ch.len()), 0.0);
            o[start..].iter_mut().zip(&ch).for_each(|(a, b)| *a += b);
        }
        let long = clip.edit.end() - clip.edit.start();
        parts.push(Part {
            from,
            at: clip.start(),
            long,
            times,
        });
        from += long * times + GAP;
    }
    Ok((sound(out, rate), parts))
}

pub fn problem_text(p: Problem) -> &'static str {
    match p {
        Problem::Silent => "Nothing was heard",
        Problem::Clipped => "Distorted: further from the microphone, or lower its gain",
        Problem::TooQuiet => "Too quiet: closer, or louder",
        Problem::Noisy => "Noisy: the room is almost as loud as the voice",
        Problem::TooShort => "Shorter than asked",
        Problem::TooLong => "Longer than asked",
        Problem::CutStart => "The start is cut: press the key, then speak",
        Problem::CutEnd => "The end is cut: finish, then press the key",
    }
}

/// How long a line should be: the limits, and what to draw.
pub fn expected(slot: &Slot) -> f64 {
    let guess = || sheet::guess_secs(&slot.text);
    slot.max_secs
        .or(slot.target_secs)
        .or_else(|| slot.min_secs.map(|m| m * 1.5))
        .or_else(guess)
        .unwrap_or(2.0)
}

impl Studio {
    pub fn new() -> Self {
        Self {
            prefs: Prefs::load(),
            session: None,
            file: PathBuf::new(),
            shown: Vec::new(),
            sounds: HashMap::new(),
            clips: Vec::new(),
            room: None,
            cur: 0,
            piece: 0,
            view: View {
                start: 0.0,
                end: 10.0 * RATE,
            },
            total: 10.0,
            head: 0.0,
            selection: None,
            tool: Tool::Move,
            looping: false,
            snap: true,
            script_open: true,
            gain_db: 0.0,
            phase: Phase::Idle,
            mic: Err(String::new()),
            lead: Vec::new(),
            buffer: Vec::new(),
            level: 0.0,
            live: Vec::new(),
            rest: Vec::new(),
            mix: None,
            playing: None,
            test: None,
            past: Vec::new(),
            future: Vec::new(),
            stale: false,
            touched: 0,
            stamp: None,
            watched: Instant::now(),
            busy: None,
            said: None,
            error: None,
            trouble: None,
        }
    }

    // ---- what is open ------------------------------------------------------

    pub fn slot(&self) -> Option<&Slot> {
        self.session.as_ref()?.slots.get(self.cur)
    }

    pub fn clip(&self) -> Option<&Clip> {
        self.clips.iter().find(|c| c.slot == self.cur)
    }

    /// The take of the current line that is on the track.
    pub fn take(&self) -> Option<&Take> {
        let take = (*self.shown.get(self.cur)?)?;
        self.session.as_ref()?.report.lines[self.cur]
            .takes
            .get(take)
    }

    /// The current line has to be done again.
    pub fn redo(&self) -> bool {
        let entry = self
            .session
            .as_ref()
            .and_then(|s| s.report.lines.get(self.cur));
        entry.is_some_and(|e| e.status == Status::Waiting && !e.takes.is_empty())
    }

    /// The lines come from a spreadsheet, or from somebody's TOML.
    pub fn led(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.script.sheet.is_some() || s.script.project.is_none())
    }

    /// The effects may be chosen here: no spreadsheet says them.
    pub fn free_effects(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.script.sheet.is_none())
    }

    pub fn recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    pub fn idle(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    pub fn live_secs(&self) -> f64 {
        self.live.len() as f64 * BIN_SECS
    }

    /// The name of what is open, for the window.
    pub fn name(&self) -> Option<String> {
        let s = self.session.as_ref()?;
        if s.script.project.is_none() && !s.script.title.is_empty() {
            return Some(s.script.title.clone());
        }
        let path = s.script.sheet.as_ref().unwrap_or(&self.file);
        let name = match s.script.sheet {
            Some(_) => path.file_name(),
            None => path.file_stem(),
        };
        Some(name?.to_string_lossy().into_owned())
    }

    pub fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.leave();
        self.busy = Some(text::OPENING);
        self.error = None;
        self.touched += 1;
        self.load(path, true, cx);
    }

    fn load(&mut self, path: PathBuf, fresh: bool, cx: &mut Context<Self>) {
        let projects = self.prefs.projects();
        let touched = self.touched;
        let work = cx.background_spawn(async move { load(&path, &projects) });
        cx.spawn(async move |this, cx| {
            let loaded = work.await;
            this.update(cx, |this, cx| {
                this.loaded(loaded, fresh, touched, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn loaded(
        &mut self,
        loaded: Result<Loaded>,
        fresh: bool,
        touched: u64,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        // Something was recorded or cut meanwhile: read again what is there now.
        if !fresh && (touched != self.touched || !self.idle()) {
            self.stamp = None;
            return;
        }
        let (file, session, sounds) = match loaded {
            Ok(l) => l,
            Err(e) if fresh => {
                self.error = Some(format!("{e:#}"));
                return;
            }
            Err(e) => {
                self.trouble = Some(format!("{e:#}"));
                return;
            }
        };
        self.trouble = None;
        let before = self.slot().map(|s| s.id.clone());
        let shown = first_shown(&session);
        let same = before.and_then(|id| session.slots.iter().position(|s| s.id == id));
        let cur = same
            .filter(|_| !fresh)
            .or_else(|| session.next_waiting(0))
            .unwrap_or(0);
        self.stamp = stamp(&session);
        self.file = std::path::absolute(&file).unwrap_or(file);
        if fresh {
            if session.script.project.is_some() {
                self.prefs.opened(&self.file);
            }
            if let Some(mic) = &session.script.mic {
                self.prefs.mic = Some(mic.clone());
            }
            *LAST.lock().unwrap() = Some(self.file.clone());
            self.past.clear();
            self.future.clear();
            self.script_open = session.script.sheet.is_some() || session.slots.len() > 1;
        }
        self.session = Some(session);
        self.shown = shown;
        self.sounds = sounds;
        self.cur = cur;
        self.stop();
        self.arrange();
        if fresh {
            self.fit();
            self.go(cur);
            if self.mic.is_err() {
                self.open_mic();
            }
        } else {
            self.say(text::SCRIPT_CHANGED);
        }
        cx.notify();
    }

    /// Before the session goes: nothing said or cut is lost.
    pub fn leave(&mut self) {
        if self.recording() {
            self.listen();
            self.finish();
        }
        self.phase = Phase::Idle;
        self.put_away();
        self.stop();
        self.mix = None;
        if let Some(s) = &self.session {
            s.save().ok();
        }
        self.prefs.save();
    }

    pub fn close(&mut self) {
        self.leave();
        self.session = None;
        self.clips.clear();
        self.room = None;
        self.shown.clear();
        self.sounds.clear();
        self.trouble = None;
        self.error = None;
        // Nobody is being recorded: the microphone's light goes off.
        self.mic = Err(String::new());
    }

    fn new_project(&mut self, cx: &mut Context<Self>) {
        let folder = self.prefs.projects();
        let made = project::create(&folder, &free_name(&folder, "Recording"), Start::Empty);
        match made {
            Ok(file) => self.open(file, cx),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    pub fn say(&mut self, what: impl Into<String>) {
        self.said = Some((what.into(), Instant::now()));
    }

    fn attempt<T>(&mut self, what: Result<T>) -> Option<T> {
        self.touched += 1;
        match what {
            Ok(t) => {
                self.error = None;
                Some(t)
            }
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        }
    }

    // ---- the track -----------------------------------------------------------

    /// Puts the markers one after the other. The playhead stays where it was
    /// in the current one.
    pub fn arrange(&mut self) {
        let into = self.clip().map(|c| self.head - c.start());
        let recording = !self.idle() && !matches!(self.phase, Phase::Testing(_));
        let live = self.live_secs();
        // Seeing everything, one goes on seeing everything.
        let all = self.view.len() >= self.total * RATE - 1.0;
        let Some(session) = &self.session else { return };
        self.clips.clear();
        self.room = None;
        let mut x = GAP;
        for (slot, entry) in session.report.lines.iter().enumerate() {
            let take = self.shown[slot].filter(|_| !(recording && slot == self.cur));
            let there = take.and_then(|t| {
                let k = entry.takes.get(t)?;
                Some((t, k.edit(), self.sounds.get(&k.file)?.clone()))
            });
            match there {
                Some((take, edit, sound)) if !edit.pieces.is_empty() => {
                    let long = edit.end() - edit.start();
                    self.clips.push(Clip {
                        slot,
                        take,
                        base: x - edit.start(),
                        edit,
                        sound,
                    });
                    x += long + GAP;
                }
                _ if slot == self.cur => {
                    let long = expected(&session.slots[slot]);
                    self.room = Some(Room { at: x, long });
                    x += if recording { long.max(live) } else { long } + GAP;
                }
                _ => {}
            }
        }
        self.total = (x + 0.6).max(4.0);
        match all {
            true => self.fit(),
            false => self.view = self.view.moved(0.0, self.total * RATE),
        }
        if let (Some(into), Some(c)) = (into, self.clip()) {
            self.head = c.start() + into.clamp(0.0, c.end() - c.start());
        }
        self.head = self.head.clamp(0.0, self.total);
        let pieces = self.clip().map_or(0, |c| c.edit.pieces.len());
        self.piece = self.piece.min(pieces.saturating_sub(1));
    }

    pub fn fit(&mut self) {
        self.view = View {
            start: 0.0,
            end: self.total * RATE,
        };
    }

    /// Brings a stretch into view, moving as little as it takes.
    fn show(&mut self, a: f64, b: f64) {
        let (a, b) = (a * RATE, b * RATE);
        let total = self.total * RATE;
        let v = self.view;
        if (b - a) > v.len() * 0.9 {
            self.view = View::placed(a - (b - a) * 0.1, (b - a) * 1.2, total);
        } else if a < v.start || b > v.end {
            self.view = View::placed(a - (v.len() - (b - a)) * 0.35, v.len(), total);
        }
    }

    /// To a line; its marker comes into view.
    pub fn go(&mut self, slot: usize) {
        let Some(session) = &self.session else { return };
        let slot = slot.min(session.slots.len() - 1);
        self.put_away();
        self.stop();
        self.cur = slot;
        self.piece = 0;
        self.selection = None;
        self.arrange();
        let there = self.clip().map(|c| (c.start(), c.end()));
        let there = there.or(self.room.map(|r| (r.at, r.at + r.long)));
        if let Some((a, b)) = there {
            self.head = a;
            self.show((a - 0.2).max(0.0), b + 0.2);
        }
    }

    fn go_on(&mut self) {
        let next = self
            .session
            .as_ref()
            .and_then(|s| s.next_waiting(self.cur + 1));
        match next {
            Some(next) => self.go(next),
            None => self.say(text::ALL_DONE),
        }
    }

    /// The playhead, and the marker under it.
    pub fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, self.total);
        let under = self
            .clips
            .iter()
            .find(|c| t >= c.start() - 0.02 && t <= c.end() + 0.02);
        let slot = under.map(|c| c.slot);
        if let Some(slot) = slot.filter(|s| *s != self.cur) {
            self.put_away();
            self.stop();
            // Leaving an empty line, its room closes: the marker moves.
            let into = t - self.clips.iter().find(|c| c.slot == slot).unwrap().start();
            self.cur = slot;
            self.piece = 0;
            self.arrange();
            let start = self.clip().map_or(t, Clip::start);
            self.head = start + into;
        } else {
            self.stop();
            self.head = t;
        }
        if let Some(i) = self
            .clip()
            .and_then(|c| c.edit.piece_at(self.head - c.base))
        {
            self.piece = i;
        }
    }

    // ---- editing ---------------------------------------------------------------

    /// Puts away an edit of the current marker, and remembers the one before.
    pub fn commit(&mut self, edit: Option<Edit>) {
        let (Some(take), Some(session)) =
            (self.shown.get(self.cur).copied().flatten(), &self.session)
        else {
            return;
        };
        let entry = &session.report.lines[self.cur];
        let before = &entry.takes[take];
        let pieces = edit.as_ref().map(|e| e.pieces.clone());
        if before.pieces == pieces || edit.as_ref().is_some_and(|e| *e == before.edit()) {
            self.arrange();
            return;
        }
        let undo = Undo {
            id: entry.id.clone(),
            file: before.file.clone(),
            pieces: before.pieces.clone(),
        };
        self.past.push(undo);
        self.future.clear();
        self.put_edit(take, edit.as_ref());
    }

    /// How the current marker looks while it is being pulled about.
    pub fn preview(&mut self, edit: Edit) {
        let cur = self.cur;
        if let Some(c) = self.clips.iter_mut().find(|c| c.slot == cur) {
            c.edit = edit;
        }
    }

    fn put_edit(&mut self, take: usize, edit: Option<&Edit>) {
        let cur = self.cur;
        let Some(session) = &mut self.session else {
            return;
        };
        let done = session.set_edit(cur, take, edit);
        let entry = &session.report.lines[cur];
        self.stale |= entry.status == Status::Kept && entry.kept_take == Some(take);
        self.attempt(done);
        self.stop();
        self.arrange();
    }

    fn step(&mut self, back: bool) -> Result<(), String> {
        let from = if back {
            &mut self.past
        } else {
            &mut self.future
        };
        let Some(undo) = from.pop() else {
            return Err("nothing to undo".into());
        };
        let Some(session) = &self.session else {
            return Ok(());
        };
        let lines = &session.report.lines;
        let found = lines.iter().enumerate().find_map(|(i, e)| {
            let take = e.takes.iter().position(|t| t.file == undo.file)?;
            (e.id == undo.id).then_some((i, take))
        });
        // The line is gone: so is what was done to it.
        let Some((slot, take)) = found else {
            return Ok(());
        };
        let now = Undo {
            pieces: lines[slot].takes[take].pieces.clone(),
            id: undo.id,
            file: undo.file,
        };
        if back {
            self.future.push(now);
        } else {
            self.past.push(now);
        }
        if slot != self.cur {
            self.go(slot);
        }
        self.show_take(take);
        let edit = undo.pieces.map(|pieces| Edit { pieces });
        self.put_edit(take, edit.as_ref());
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    fn edit(&mut self, change: impl FnOnce(&mut Edit, f64)) -> Result<(), String> {
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let (mut edit, base) = (clip.edit.clone(), clip.base);
        change(&mut edit, base);
        if edit.pieces.is_empty() {
            return Err("nothing would be left of it".into());
        }
        self.commit(Some(edit));
        Ok(())
    }

    /// Takes out the selection, or the chosen piece.
    fn cut(&mut self, close: bool) -> Result<(), String> {
        let (range, piece) = (self.selection, self.piece);
        self.edit(|e, base| match range {
            Some((a, b)) => e.cut(a - base, b - base, close),
            None if e.pieces.len() > 1 => e.remove(piece, close),
            None => e.pieces.clear(),
        })?;
        if let Some((a, _)) = self.selection.take() {
            self.head = a;
        }
        Ok(())
    }

    /// Shortens the pauses inside the voice.
    fn pauses(&mut self) -> Result<(), String> {
        let floor = self.take().map_or(-60.0, |t| t.measure.noise_dbfs);
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let audio = clip.sound.audio.clone();
        let rate = f64::from(audio.sample_rate());
        let quiet_db = (floor + 9.0).clamp(-65.0, -30.0);
        let quiet = move |t: f64| {
            let (a, b) = ((t * rate) as usize, ((t + STRIP_STEP) * rate) as usize);
            audio.channels.iter().all(|ch| {
                let s = &ch[a.min(ch.len())..b.min(ch.len())];
                let power = s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32;
                power.sqrt() < db_to_amp(quiet_db)
            })
        };
        let mut changed = false;
        self.edit(|e, _| changed = e.strip(PAUSE, quiet))?;
        if !changed {
            self.say(text::NO_PAUSES);
        }
        Ok(())
    }

    /// Before leaving a line: its file follows its edit.
    pub fn put_away(&mut self) {
        if std::mem::take(&mut self.stale) {
            let cur = self.cur;
            if let Some(s) = &mut self.session {
                let done = s.remake(cur);
                self.attempt(done);
            }
        }
    }

    fn show_take(&mut self, take: usize) {
        let Some(session) = &self.session else { return };
        let Some(found) = session.report.lines[self.cur].takes.get(take) else {
            return;
        };
        if !self.sounds.contains_key(&found.file) {
            let file = found.file.clone();
            let loaded = load_sound(session, found);
            let Some(sound) = self.attempt(loaded) else {
                return;
            };
            self.sounds.insert(file, sound);
        }
        self.stop();
        self.shown[self.cur] = Some(take);
        self.piece = 0;
        self.arrange();
        if let Some(a) = self.clip().map(Clip::start) {
            self.head = a;
        }
    }

    fn keep(&mut self, go_on: bool) -> Result<(), String> {
        let take = self.shown.get(self.cur).copied().flatten();
        let (Some(take), true) = (take, self.clip().is_some()) else {
            return Err(text::NO_RECORDING.into());
        };
        self.stale = false;
        let cur = self.cur;
        let done = self.session.as_mut().map(|s| s.keep(cur, take));
        if self.attempt(done.transpose()).is_some() && go_on {
            self.go_on();
        }
        Ok(())
    }

    /// Without a script there is nothing to choose: whatever is on the track is
    /// wanted.
    fn keep_all(&mut self) {
        if self.led() {
            return;
        }
        for (slot, take) in self.shown.clone().into_iter().enumerate() {
            let waits = |s: &Session| s.report.lines[slot].status == Status::Waiting;
            if let (Some(take), Some(s)) = (take, self.session.as_mut())
                && waits(s)
            {
                let done = s.keep(slot, take);
                self.attempt(done);
            }
        }
    }

    /// After lines were added or taken out.
    fn lines_moved(&mut self, cur: usize) {
        if let Some(s) = &self.session {
            self.cur = cur.min(s.slots.len() - 1);
        }
        self.piece = 0;
        self.stop();
        self.arrange();
        if let Some(a) = self.clip().map(Clip::start) {
            self.head = a;
        }
    }

    /// Makes two markers of one, at the playhead.
    fn marker(&mut self) -> Result<(), String> {
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let (take, at) = (clip.take, self.head - clip.base);
        let cur = self.cur;
        self.put_away();
        let done = self.session.as_mut().map(|s| s.split(cur, take, at));
        if let Some(Some(new)) = self.attempt(done.transpose()) {
            self.shown.insert(new, Some(0));
            self.lines_moved(new);
        }
        Ok(())
    }

    // ---- the microphone ----------------------------------------------------------

    pub fn open_mic(&mut self) {
        self.lead.clear();
        self.rest.clear();
        self.live.clear();
        // The old one is closed first: some cards open only once.
        self.mic = Err(String::new());
        if cfg!(test) {
            return;
        }
        self.mic = Input::open(self.prefs.mic.as_deref()).map_err(|e| format!("{e:#}"));
        if let (Ok(mic), Some(s)) = (&self.mic, &mut self.session) {
            s.report.microphone = mic.device_name.clone();
        }
    }

    /// The Player is in front: nothing plays here, and the microphone's light
    /// goes off.
    pub fn rest(&mut self) {
        self.put_away();
        self.stop();
        self.mic = Err(String::new());
    }

    /// In front again.
    pub fn wake(&mut self) {
        if self.session.is_some() && self.mic.is_err() {
            self.open_mic();
        }
    }

    /// Takes in what the microphone heard since the last time.
    fn listen(&mut self) {
        let Ok(mic) = &mut self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let taking = matches!(self.phase, Phase::Recording { .. } | Phase::Testing(_));
        let into = if taking {
            &mut self.buffer
        } else {
            &mut self.lead
        };
        let before = into.len();
        mic.drain(into);
        let new = &into[before..];
        let peak = new.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        if taking {
            self.rest.extend_from_slice(new);
        } else {
            let keep = (LEAD_SECS * f64::from(rate)) as usize * channels;
            let extra = self.lead.len().saturating_sub(keep);
            self.lead.drain(..extra);
        }
        let step = ((f64::from(rate) * BIN_SECS) as usize * channels).max(1);
        let whole = self.rest.len() - self.rest.len() % step;
        self.live.extend(self.rest[..whole].chunks(step).map(edges));
        self.rest.drain(..whole);
        self.level = peak.max(self.level * 0.88);
        if mic.failed() {
            // What was said so far is kept.
            if self.recording() {
                self.finish();
            }
            self.phase = Phase::Idle;
            self.mic = Err(text::MIC_GONE.into());
        }
    }

    fn record(&mut self, again: bool) -> Result<(), String> {
        match &mut self.phase {
            Phase::Recording { stop_at, .. } => {
                stop_at.get_or_insert(Instant::now() + TAIL);
                return Ok(());
            }
            // Enough of the reference.
            Phase::Reference { record: true, .. } => {
                self.begin(false);
                return Ok(());
            }
            Phase::Reference { .. } => self.phase = Phase::Idle,
            Phase::Testing(_) => return Ok(()),
            Phase::Idle => {}
        }
        if self.session.is_none() {
            return Err(text::NOTHING_OPEN.into());
        }
        if self.mic.is_err() {
            self.open_mic();
        }
        if let Err(e) = &self.mic {
            let e = format!("{}: {e}", text::NO_MIC);
            self.error = Some(e.clone());
            return Err(e);
        }
        self.put_away();
        self.stop();
        self.error = None;
        self.selection = None;
        // Without a script every recording is a marker of its own.
        if !self.led() && !again && self.take().is_some() {
            let cur = self.cur;
            let done = self
                .session
                .as_mut()
                .map(|s| s.insert(Some(cur), "line", text::NEW_LINE));
            let Some(Some(new)) = self.attempt(done.transpose()) else {
                return Ok(());
            };
            self.shown.insert(new, None);
            self.cur = new;
        }
        if self.prefs.reference_first && self.reference(true)? {
            return Ok(());
        }
        self.begin(true);
        Ok(())
    }

    /// Plays the reference of the line. `false`: it has none.
    fn reference(&mut self, record: bool) -> Result<bool, String> {
        let Some(path) = self.slot().and_then(|s| s.reference.clone()) else {
            return Ok(false);
        };
        if !path.is_file() {
            self.say(format!("{}: {}", text::NO_REFERENCE, path.display()));
            return Ok(false);
        }
        self.stop();
        let made = decode_file(&path, &|_| {}).and_then(Engine::new);
        let Some(engine) = self.attempt(made) else {
            return Ok(false);
        };
        engine.shared.set_gain(self.gain());
        engine.play();
        self.phase = Phase::Reference {
            engine: Box::new(engine),
            record,
            over: None,
        };
        self.live.clear();
        self.arrange();
        if let Some(r) = self.room.filter(|_| record) {
            self.show((r.at - 0.3).max(0.0), r.at + r.long + 0.3);
        }
        Ok(true)
    }

    /// Starts taking. `lead`: with the instant before, unless the speakers were
    /// playing in it.
    fn begin(&mut self, lead: bool) {
        self.buffer = std::mem::take(&mut self.lead);
        if !lead {
            self.buffer.clear();
        }
        self.live.clear();
        self.rest = self.buffer.clone();
        self.phase = Phase::Recording {
            since: Instant::now(),
            stop_at: None,
        };
        self.arrange();
        if let Some(r) = self.room {
            self.head = r.at;
            self.show((r.at - 0.3).max(0.0), r.at + r.long + 0.3);
        }
    }

    /// The channel the person chose, or the one the voice is in.
    fn heard(&mut self) -> Option<(Vec<f32>, u32)> {
        let mic = self.mic.as_ref().ok()?;
        let heard = std::mem::take(&mut self.buffer);
        let channels = mic.channels;
        let one = match self.prefs.channel.filter(|c| *c < channels) {
            Some(c) => heard.iter().skip(c).step_by(channels).copied().collect(),
            None => voice_channel(&heard, channels),
        };
        Some((one, mic.sample_rate))
    }

    fn finish(&mut self) {
        self.phase = Phase::Idle;
        if let Some((samples, rate)) = self.heard() {
            self.take_in(samples, rate);
        }
    }

    /// A new take of the current line: cut around the voice, on the track.
    fn take_in(&mut self, samples: Vec<f32>, rate: u32) {
        self.live.clear();
        let cur = self.cur;
        let done = self.session.as_mut().map(|s| {
            let take = s.add_take(cur, &samples, rate)?;
            Ok(take.file.clone())
        });
        let Some(Some(file)) = self.attempt(done.transpose()) else {
            self.arrange();
            return;
        };
        self.sounds
            .insert(file, Sound::new(sound(vec![samples], rate)));
        let n = self
            .session
            .as_ref()
            .map_or(0, |s| s.report.lines[cur].takes.len());
        self.show_take(n - 1);
        if let Some((a, b)) = self.clip().map(|c| (c.start(), c.end())) {
            self.show((a - 0.2).max(0.0), b + 0.2);
        }
        // With no script there is nothing to go on to: it is kept as it is.
        if !self.led() {
            self.keep(false).ok();
        }
    }

    // ---- listening -----------------------------------------------------------------

    fn gain(&self) -> f32 {
        match self.gain_db {
            db if db <= -60.0 => 0.0,
            db => db_to_amp(db),
        }
    }

    pub fn set_gain(&mut self, db: f32) {
        self.gain_db = db;
        let gain = self.gain();
        if let Some(m) = &self.mix {
            m.engine.shared.set_gain(gain);
        }
        if let Phase::Reference { engine, .. } = &self.phase {
            engine.shared.set_gain(gain);
        }
    }

    /// Silence, and the playhead back where it started.
    pub fn stop(&mut self) {
        if let Some(p) = self.playing.take() {
            self.head = p.back;
        }
        if let Some(m) = &self.mix {
            m.engine.pause();
        }
        self.test = None;
        if matches!(self.phase, Phase::Reference { .. }) {
            self.phase = Phase::Idle;
        }
    }

    /// The current marker from the playhead, or the selection; or everything
    /// from there on.
    fn play(&mut self, all: bool, dry: bool, cx: &mut Context<Self>) -> Result<(), String> {
        let chosen: Vec<Clip> = if all {
            let after = |c: &&Clip| c.end() > self.head + 0.01;
            let some: Vec<_> = self.clips.iter().filter(after).cloned().collect();
            if some.is_empty() {
                self.clips.clone()
            } else {
                some
            }
        } else {
            self.clip().cloned().into_iter().collect()
        };
        let session = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
        let (Some(first), Some(last)) = (chosen.first(), chosen.last()) else {
            return Err(text::NO_RECORDING.into());
        };
        let (start, end) = (first.start(), last.end());
        let inside = |t: f64| t >= start && t < end - 0.01;
        let (from, until) = match self.selection {
            Some((a, b)) if !all && b > start && a < end => (a.max(start), Some(b.min(end))),
            _ if inside(self.head) => (self.head, None),
            _ => (start, None),
        };
        let slots = &session.slots;
        let key: Key = (
            chosen
                .iter()
                .map(|c| {
                    let slot = &slots[c.slot];
                    let preset = slot.preset_name.clone();
                    (slot.id.clone(), c.take, c.edit.clone(), preset)
                })
                .collect(),
            dry,
        );
        if self.mix.as_ref().is_some_and(|m| m.key == key) {
            // The same sound; the markers may have moved since.
            if let Some(m) = &mut self.mix {
                m.parts
                    .iter_mut()
                    .zip(&chosen)
                    .for_each(|(p, c)| p.at = c.start());
            }
            self.start(from, until);
            return Ok(());
        }
        let work: Vec<_> = chosen
            .into_iter()
            .map(|c| {
                let preset = slots[c.slot].preset.clone().filter(|_| !dry);
                (c, preset)
            })
            .collect();
        self.touched += 1;
        let touched = self.touched;
        let work = cx.background_spawn(async move { mixed(work) });
        cx.spawn(async move |this, cx| {
            let made = work.await;
            this.update(cx, |this, cx| {
                // Something else was asked for meanwhile.
                if this.touched != touched || !this.idle() {
                    return;
                }
                let made = made.and_then(|(audio, parts)| {
                    let rate = f64::from(audio.sample_rate());
                    Ok((Engine::new(audio)?, rate, parts))
                });
                match made {
                    Ok((engine, rate, parts)) => {
                        engine.shared.set_gain(this.gain());
                        this.mix = Some(Mix {
                            key,
                            engine,
                            rate,
                            parts,
                        });
                        this.start(from, until);
                    }
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        Ok(())
    }

    fn start(&mut self, from: f64, until: Option<f64>) {
        let looping = self.looping;
        let Some(m) = &self.mix else { return };
        let rate = m.rate;
        let frame = |t: f64| (m.place(t) * rate).max(0.0) as u64;
        let (Some(first), Some(last)) = (m.parts.first(), m.parts.last()) else {
            return;
        };
        let around = match until {
            Some(b) => (from, b),
            None => (first.at, last.at + last.long),
        };
        m.engine
            .shared
            .set_loop(looping.then(|| (frame(around.0), frame(around.1))));
        m.engine.seek(frame(from));
        m.engine.play();
        self.playing = Some(Playing { back: from, until });
        self.head = from;
    }

    /// The playhead follows what is heard, and goes back when it is over.
    fn follow(&mut self) {
        let (Some(p), Some(m)) = (&self.playing, &self.mix) else {
            return;
        };
        let t = m.time(m.engine.playhead() as f64 / m.rate);
        let over = p.until.is_some_and(|b| t >= b) && !self.looping;
        if !m.engine.is_playing() || over {
            self.stop();
        } else {
            self.head = t;
            let (a, b) = (self.view.start / RATE, self.view.end / RATE);
            if t > b || t < a {
                self.view = self.view.moved((t - a) * RATE, self.total * RATE);
            }
        }
    }

    // ---- time ------------------------------------------------------------------------

    /// Something is heard or recorded: every frame counts.
    pub fn moving(&self) -> bool {
        !self.idle() || self.is_playing()
    }

    /// What goes on by itself. `true`: something moves, and wants to be drawn.
    pub fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        if self.session.is_none() {
            return false;
        }
        let level = self.level;
        self.listen();
        let now = Instant::now();
        let mut next = None;
        match &mut self.phase {
            Phase::Recording { since, stop_at } => {
                if since.elapsed() > LONGEST || stop_at.is_some_and(|t| now >= t) {
                    self.finish();
                } else {
                    self.arrange();
                    if let Some(r) = self.room {
                        self.head = r.at + self.live_secs();
                        if self.head * RATE > self.view.end - self.view.len() * 0.05 {
                            let by = self.view.len() * 0.3;
                            self.view = self.view.moved(by, self.total * RATE);
                        }
                    }
                }
            }
            Phase::Testing(since) if since.elapsed() > TEST => {
                self.phase = Phase::Idle;
                self.live.clear();
                self.rest.clear();
                if let Some((samples, rate)) = self.heard().filter(|h| !h.0.is_empty()) {
                    let made = Engine::new(sound(vec![samples], rate));
                    if let Some(e) = self.attempt(made) {
                        e.shared.set_gain(self.gain());
                        e.play();
                        self.test = Some(e);
                    }
                }
            }
            Phase::Reference {
                engine,
                record,
                over,
            } if !engine.is_playing() => {
                let since = *over.get_or_insert(now);
                if !*record {
                    next = Some(false);
                } else if since.elapsed() > BREATH {
                    next = Some(true);
                }
            }
            _ => {}
        }
        match next {
            Some(true) => self.begin(false),
            Some(false) => {
                self.phase = Phase::Idle;
                self.arrange();
            }
            None => {}
        }
        self.follow();
        self.watch(cx);
        let said = self.said.as_ref().is_some_and(|s| s.1.elapsed() > SAID);
        if said {
            self.said = None;
        }
        said || !self.idle() || self.playing.is_some() || (level - self.level).abs() > 0.002
    }

    /// The spreadsheet leads: when it is saved, the lines follow.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watched.elapsed() < WATCH || !self.idle() || self.is_playing() {
            return;
        }
        self.watched = Instant::now();
        let Some(now) = self.session.as_ref().and_then(stamp) else {
            return;
        };
        if self.stamp != Some(now) {
            self.stamp = Some(now);
            self.put_away();
            self.load(self.file.clone(), false, cx);
        }
    }

    // ---- commands ----------------------------------------------------------------------

    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) -> Result<(), String> {
        use Command::*;
        let free = matches!(
            command,
            Open { .. } | NewRecording | Close | State | Gain { .. } | Mic { .. }
        );
        if self.session.is_none() && !free {
            return Err(text::NOTHING_OPEN.into());
        }
        // While somebody is speaking only the end of it can be asked for.
        let calm = matches!(
            command,
            Record { .. }
                | Toggle
                | Pause
                | State
                | Escape
                | Gain { .. }
                | View { .. }
                | Zoom { .. }
                | Fit
        );
        if self.recording() && !calm {
            return Err(text::RECORDING_NOW.into());
        }
        let cur = self.cur;
        match command {
            Open { path } => self.open(path, cx),
            NewRecording => self.new_project(cx),
            Close => self.close(),
            Record { again } => self.record(again)?,
            Toggle | Pause if self.recording() => self.record(false)?,
            Toggle | PlayAll | PlayDry if self.is_playing() => self.stop(),
            Pause => self.stop(),
            Toggle | Play => self.play(false, false, cx)?,
            PlayAll => self.play(true, false, cx)?,
            PlayDry => self.play(false, true, cx)?,
            Escape => {
                self.selection = None;
                if !self.recording() {
                    self.stop();
                    self.arrange();
                }
            }
            Reference => {
                if matches!(self.phase, Phase::Reference { .. }) {
                    self.stop();
                } else if !self.reference(false)? {
                    return Err(text::NO_REFERENCE.into());
                }
            }
            ReferenceFirst { on } => {
                self.prefs.reference_first = on;
                self.prefs.save();
            }
            Keep => self.keep(true)?,
            Skip => {
                self.put_away();
                let done = self.session.as_mut().map(|s| s.skip(cur));
                if self.attempt(done.transpose()).is_some() {
                    self.go_on();
                }
            }
            Line { which } => {
                let session = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
                let slot = match which.as_str() {
                    "next" => cur + 1,
                    "previous" => cur.saturating_sub(1),
                    id => (session.slots.iter())
                        .position(|s| {
                            s.id.eq_ignore_ascii_case(id) || s.file_name().eq_ignore_ascii_case(id)
                        })
                        .or_else(|| id.parse::<usize>().ok()?.checked_sub(1))
                        .filter(|i| *i < session.slots.len())
                        .ok_or_else(|| format!("no line is called “{id}”"))?,
                };
                self.go(slot);
            }
            Command::Take { number } => {
                let takes = self
                    .session
                    .as_ref()
                    .map_or(0, |s| s.report.lines[cur].takes.len());
                if number == 0 || number > takes {
                    return Err(format!("there are {takes} takes"));
                }
                self.put_away();
                self.show_take(number - 1);
            }
            Effect { name } => {
                if !self.free_effects() {
                    return Err(text::EFFECT_IN_SCRIPT.into());
                }
                self.stop();
                let done = self.session.as_mut().map(|s| s.set_preset(cur, &name));
                if self.attempt(done.transpose()).is_none() {
                    return Err(self.error.clone().unwrap_or_default());
                }
                let entry = self.session.as_ref().map(|s| &s.report.lines[cur]);
                self.stale |= entry.is_some_and(|e| e.status == Status::Kept);
            }
            Mic { name } => {
                self.prefs.mic = name.filter(|n| !n.is_empty());
                self.prefs.save();
                self.open_mic();
                if let Err(e) = &self.mic {
                    return Err(e.clone());
                }
                // Heard only while something is open to record into.
                if self.session.is_none() {
                    self.mic = Err(String::new());
                }
            }
            MicChannel { number } => {
                self.prefs.channel = number.and_then(|n| n.checked_sub(1));
                self.prefs.save();
            }
            MicTest => {
                if self.idle() && self.mic.is_ok() {
                    self.stop();
                    self.buffer.clear();
                    self.phase = Phase::Testing(Instant::now());
                }
            }
            Command::Tool { name } => self.tool = name,
            Snap { on } => self.snap = on,
            ScriptPanel { on } => self.script_open = on,
            Undo => self.step(true)?,
            Redo => self.step(false)?,
            Split => {
                let t = self.head;
                self.edit(|e, base| {
                    e.split(t - base);
                })?;
            }
            Join => {
                let piece = self.piece;
                self.edit(|e, _| e.join(piece))?;
            }
            Cut => self.cut(true)?,
            Mute => self.cut(false)?,
            Crop => {
                let (a, b) = self.selection.ok_or("nothing is selected")?;
                self.edit(|e, base| e.keep(a - base, b - base))?;
                self.selection = None;
            }
            Pauses => self.pauses()?,
            Trim => self.commit(None),
            Whole => {
                let long = self.take().map_or(0.0, |t| t.measure.recorded_secs);
                self.edit(|e, _| *e = Edit::span(0.0, long, 0.0))?;
            }
            Volume { db } => {
                let piece = self.piece;
                self.edit(|e, _| {
                    if let Some(p) = e.pieces.get_mut(piece) {
                        p.gain_db = db.clamp(MIN_GAIN, MAX_GAIN);
                    }
                })?;
            }
            Marker => self.marker()?,
            Rename { name } => {
                self.put_away();
                let done = self
                    .session
                    .as_mut()
                    .map(|s| s.rename(cur, &name.trim().replace(' ', "_")));
                if self.attempt(done.transpose()).is_none() {
                    return Err(self.error.clone().unwrap_or_default());
                }
            }
            Remove => {
                self.stale = false;
                let done = self.session.as_mut().map(|s| s.remove(cur));
                if self.attempt(done.transpose()).is_some() {
                    self.shown.remove(cur);
                    self.lines_moved(cur);
                }
            }
            Export => {
                self.put_away();
                self.keep_all();
                let session = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
                let lines = &session.report.lines;
                let done = lines.iter().filter(|l| l.file.is_some()).count();
                let not_kept = |l: &&auriscope::session::Entry| {
                    l.status == Status::Waiting && !l.takes.is_empty()
                };
                let left = lines.iter().filter(not_kept).count();
                let folder = self.export_folder();
                if done == 0 {
                    return Err(text::NOTHING_KEPT.into());
                }
                if let Some(f) = &folder {
                    cx.reveal_path(f);
                }
                self.say(text::exported(done, left));
            }
            Seek { at } => self.seek(at),
            Nudge { by } => self.seek(self.head + by),
            Select { from, to } => self.select(from, to),
            Unselect => self.selection = None,
            Loop { on } => {
                self.looping = on;
                if self.is_playing() {
                    self.stop();
                }
            }
            View { from, to } => {
                if to <= from {
                    return Err("the end is before the start".into());
                }
                let total = self.total * RATE;
                self.view = self::View::placed(from * RATE, (to - from) * RATE, total);
            }
            Zoom { by } => {
                let at = (self.head * RATE - self.view.start) / self.view.len();
                let at = if (0.0..=1.0).contains(&at) { at } else { 0.5 };
                self.view = self.view.zoomed(by.max(0.001), at, self.total * RATE);
            }
            Fit => self.fit(),
            Gain { db } => self.set_gain(db),
            State => {}
            _ => return Err(text::ONLY_PLAYER.into()),
        }
        cx.notify();
        Ok(())
    }

    pub fn select(&mut self, a: f64, b: f64) {
        let (a, b) = (a.min(b).max(0.0), a.max(b).min(self.total));
        self.selection = (b - a > SHORTEST).then_some((a, b));
    }

    /// Where the finished files go.
    pub fn export_folder(&self) -> Option<PathBuf> {
        let s = self.session.as_ref()?;
        let out = std::path::absolute(&s.script.out).ok()?;
        Some(match s.script.project {
            Some(_) => out.join(project::EXPORT),
            None => out,
        })
    }

    pub fn state(&self) -> Option<StudioState> {
        let s = self.session.as_ref()?;
        let line = |(i, (slot, e)): (usize, (&Slot, &auriscope::session::Entry))| {
            let clip = self.clips.iter().find(|c| c.slot == i);
            let take = self.shown[i].and_then(|t| e.takes.get(t));
            LineState {
                file: slot.id.clone(),
                text: slot.text.clone(),
                status: e.status,
                takes: e.takes.len(),
                take: self.shown[i].map(|t| t + 1),
                marker: clip.map(|c| (c.start(), c.end())),
                voice_secs: take.map(|t| t.measure.voice_secs),
                problems: take.map_or(Vec::new(), |t| t.measure.problems.clone()),
                exported: e.file.as_ref().map(|f| s.script.out.join(f)),
            }
        };
        Some(StudioState {
            project: self.file.clone(),
            script: s.script.sheet.clone(),
            line: s.slots[self.cur].id.clone(),
            phase: match self.phase {
                Phase::Idle if self.is_playing() => "playing",
                Phase::Idle => "idle",
                Phase::Reference { .. } => "reference",
                Phase::Recording { .. } => "recording",
                Phase::Testing(_) => "testing",
            },
            at: self.head,
            selection: self.selection,
            view: (self.view.start / RATE, self.view.end / RATE),
            looping: self.looping,
            reference_first: self.prefs.reference_first,
            microphone: self.mic.as_ref().ok().map(|m| m.device_name.clone()),
            complete: s.report.complete,
            busy: self.busy.map(Into::into),
            error: self.error.clone().or(self.trouble.clone()),
            lines: s
                .slots
                .iter()
                .zip(&s.report.lines)
                .enumerate()
                .map(line)
                .collect(),
        })
    }
}

impl Mix {
    /// Where a time of the track is in the sound.
    fn place(&self, t: f64) -> f64 {
        let i = self.parts.partition_point(|p| p.at <= t).saturating_sub(1);
        let p = &self.parts[i];
        p.from + (t - p.at).clamp(0.0, p.long) * p.times
    }

    /// And the other way round.
    fn time(&self, s: f64) -> f64 {
        let i = self
            .parts
            .partition_point(|p| p.from <= s)
            .saturating_sub(1);
        let p = &self.parts[i];
        let into = (s - p.from) / p.times;
        p.at + into.clamp(0.0, p.long)
    }
}

fn edges(c: &[f32]) -> (f32, f32) {
    c.iter()
        .fold((0.0f32, 0.0f32), |(a, b), s| (a.min(*s), b.max(*s)))
}

fn stamp(session: &Session) -> Option<SystemTime> {
    let sheet = session.script.sheet.as_ref()?;
    std::fs::metadata(sheet).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u32 = 48_000;

    fn voice(secs: f64) -> Vec<f32> {
        (0..(secs * f64::from(HZ)) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(HZ);
                let on = if t > 0.5 && t < secs - 0.5 {
                    0.5
                } else {
                    0.0005
                };
                ((t * 1400.0).sin() * on) as f32
            })
            .collect()
    }

    fn studio(name: &str, sheet: &str) -> (PathBuf, Studio) {
        let dir = std::env::temp_dir().join(format!("auriscope-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Studio::new();
        let path = dir.join("lines.csv");
        let (file, session, sounds) = if sheet.is_empty() {
            let made = project::create(&dir, "Free", Start::Empty).unwrap();
            load(&made, &dir).unwrap()
        } else {
            std::fs::write(&path, sheet).unwrap();
            load(&path, &dir).unwrap()
        };
        s.shown = first_shown(&session);
        (s.file, s.session, s.sounds) = (file, Some(session), sounds);
        s.arrange();
        (dir, s)
    }

    #[test]
    fn a_recording_becomes_a_marker_as_long_as_the_voice() {
        let (dir, mut s) = studio(
            "track",
            "File,Text,Min seconds,Max seconds\na,One,0.5,2\nb,Two,,\nc,Three,,\n",
        );
        assert!(s.clips.is_empty());
        assert_eq!(s.room.unwrap().long, 2.0, "room for the longest");
        s.take_in(voice(3.0), HZ);
        let c = s.clip().unwrap();
        // Two seconds of voice, and the air around it.
        assert!((c.end() - c.start() - 2.18).abs() < 0.05);
        assert!((c.start() - GAP).abs() < 1e-9);
        s.keep(true).unwrap();
        assert_eq!(s.cur, 1);
        s.take_in(voice(2.0), HZ);
        assert!((s.clips[1].start() - s.clips[0].end() - GAP).abs() < 1e-9);

        // Doing the first again, longer, moves the second along.
        let was = s.clips[1].start();
        s.go(0);
        s.take_in(voice(5.0), HZ);
        assert!((s.clips[1].start() - was - 2.0).abs() < 0.05);
        assert_eq!(s.shown, [Some(1), Some(0), None]);

        // An edge that is cut, undone and done again.
        let long = |s: &Studio| s.clip().unwrap().end() - s.clip().unwrap().start();
        let before = long(&s);
        let mut e = s.clip().unwrap().edit.clone();
        e.pieces[0].to -= 1.0;
        s.commit(Some(e));
        assert!((long(&s) - before + 1.0).abs() < 1e-6);
        s.step(true).unwrap();
        assert!((long(&s) - before).abs() < 1e-6);
        s.step(false).unwrap();
        assert!((long(&s) - before + 1.0).abs() < 1e-6);
        assert!(s.step(false).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn without_a_script_a_marker_is_cut_in_two() {
        let (dir, mut s) = studio("free", "");
        assert!(!s.led());
        s.take_in(voice(4.0), HZ);
        let status = |s: &Studio, i: usize| s.session.as_ref().unwrap().report.lines[i].status;
        assert_eq!(status(&s, 0), Status::Kept, "kept by itself");
        s.head = s.clip().unwrap().start() + 1.0;
        s.marker().unwrap();
        assert_eq!((s.clips.len(), s.cur), (2, 1));
        assert!((s.clips[0].end() - s.clips[0].start() - 1.0).abs() < 1e-6);
        assert_eq!(status(&s, 1), Status::Kept);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_piece_is_pulled_only_as_far_as_there_is_sound() {
        let mut e = Edit::span(1.0, 5.0, 0.0);
        e.split(3.0);
        let p = |e: &Edit, i: usize| (e.pieces[i].from, e.pieces[i].to, e.pieces[i].at);
        assert_eq!(p(&pulled(&e, 0, Grip::From, -9.0, 6.0), 0), (0.0, 3.0, 0.0));
        assert_eq!(p(&pulled(&e, 0, Grip::To, 9.0, 6.0), 0), (1.0, 3.0, 1.0));
        assert_eq!(p(&pulled(&e, 1, Grip::To, 9.0, 6.0), 1), (3.0, 6.0, 3.0));
        assert_eq!(
            p(&pulled(&e, 1, Grip::Body(0.5), 0.0, 6.0), 1),
            (3.0, 5.0, 3.0)
        );
        assert_eq!(
            p(&pulled(&e, 1, Grip::Body(0.5), 4.5, 6.0), 1),
            (3.0, 5.0, 4.0)
        );
        assert_eq!(
            pulled(&e, 1, Grip::FadeOut, 0.0, 6.0).pieces[1].fade_out,
            2.0
        );
    }

    #[test]
    fn what_is_heard_and_the_track_agree_on_the_time() {
        let (dir, mut s) = studio("time", "File,Text\na,One\nb,Two\n");
        s.take_in(voice(2.0), HZ);
        s.go(1);
        s.take_in(voice(3.0), HZ);
        let clips: Vec<_> = s.clips.iter().cloned().map(|c| (c, None)).collect();
        let (audio, parts) = mixed(clips).unwrap();
        assert_eq!(parts.len(), 2);
        let ends = s.clips[1].end() - s.clips[0].start();
        assert!((audio.info.duration_secs() - ends).abs() < 0.01);
        assert!((parts[1].from - (parts[1].at - parts[0].at)).abs() < 1e-6);
        std::fs::remove_dir_all(&dir).ok();
    }
}
