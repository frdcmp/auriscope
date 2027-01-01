//! What the Studio knows: the project, its tracks as they are heard and seen,
//! the microphone, what is being recorded and exported. It takes [`Command`]s
//! and draws nothing.
//!
//! Every change goes through [`Studio::change`]: it can be undone, it is heard
//! at once, and it is on disk a moment later.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result, bail};
use auriscope::analysis::db_to_amp;
use auriscope::analysis::pyramid::WaveformPyramid;
use auriscope::audio::input::Input;
use auriscope::audio::load::Load;
use auriscope::audio::monitor::Monitor;
use auriscope::audio::{DecodedAudio, Engine, FileInfo, decode_file};
use auriscope::edit::{Edit, MAX_GAIN, MIN_GAIN, SHORTEST, STRIP_STEP};
use auriscope::export::{self, Made, Progress};
use auriscope::instrument;
use auriscope::midi::{Score, is_midi};
use auriscope::mix::{Desk, Heard, Program, Ready, Recipe, Voice, Way, Wire, audible};
use auriscope::project::{
    self, Changed, Clip as Sheet, EXTENSION, GAP, HEIGHT, Incoming, Loop, MASTER, Marker, Project,
    Rack, Session, Snapshot, Start, Track, VOLUME, nothing_on, pair,
};
use auriscope::take::{Measure, voice_channel};
use auriscope::tempo::{self, Tempo};
use auriscope::{effects, sheet};
use gpui_kit::{AppContext as _, Bounds, Context, Pixels};

use crate::control::{
    Command, Dropout, ExportState, LoadReport, Said, Shown, StudioState, Tool, Whose, hex,
};
use crate::flow::{self, Flow, Run, Step};
use crate::front::Fronts;
use crate::model::View;
use crate::plugin::Tell;
use crate::prefs::Prefs;
use crate::stage::LOW;
use crate::track::{lanes, resting};
use crate::{rack, text};

/// Frames of the timeline in a second, whatever the project has.
pub const RATE: f64 = 48_000.0;
/// One bar of the picture of what is being recorded.
pub const BIN_SECS: f64 = 0.004;
/// Bars after the last sound, to put others in.
const ROOM: f64 = 8.0;
/// Somebody forgot the key.
const LONGEST: Duration = Duration::from_secs(3600);
const TEST: Duration = Duration::from_secs(3);
/// How often the files are looked at.
/// Of what is seen, how much may be before the start, where nothing goes.
const LEAD: f64 = 0.05;
/// How far out one can go: this many times all there is.
const WIDEST: f64 = 3.0;
/// The closest one can go, in frames.
const CLOSEST: f64 = 32.0;
/// Between one backup and the next, while something changes.
const BACKUP: Duration = Duration::from_secs(600);
const WATCH: Duration = Duration::from_millis(800);
const SAID: Duration = Duration::from_secs(5);
/// How often the numbers of what is heard at once are drawn.
const COUNT: Duration = Duration::from_millis(250);
/// So soon after the last, it is the same dropout.
const HICCUP: Duration = Duration::from_millis(500);
/// So many dropouts are kept.
const DROPOUTS: usize = 100;
/// Pauses longer than this are shortened to it.
const PAUSE: f64 = 0.12;
/// A knob that goes on turning within this is one change.
const SAME: Duration = Duration::from_secs(1);
/// After a change, before it is written.
const SETTLED: Duration = Duration::from_millis(300);
const UNDOS: usize = 300;
/// Of the key of a change made by pulling something about.
const PULL: &str = "pull";

/// A recording, as it is on disk.
pub struct Sound {
    pub audio: Arc<DecodedAudio>,
    pub pyramid: WaveformPyramid,
    pub measure: Measure,
    /// The notes that make it.
    pub score: Option<Score>,
}

impl Sound {
    fn new(audio: Arc<DecodedAudio>) -> Arc<Self> {
        let pyramid = WaveformPyramid::build(&audio.channels);
        let first = audio.channels.first().map_or(&[][..], |c| c);
        let measure = Measure::of(first, audio.sample_rate());
        Arc::new(Self {
            audio,
            pyramid,
            measure,
            score: None,
        })
    }
}

/// A clip that has a sound, where it is seen.
#[derive(Clone)]
pub struct Clip {
    /// Its number in the project, and its track's.
    pub of: usize,
    pub lane: usize,
    pub at: f64,
    /// How much longer than its cut it is: an effect may change the speed.
    pub times: f64,
    pub edit: Edit,
    pub sound: Arc<Sound>,
}

impl Clip {
    pub fn start(&self) -> f64 {
        self.at
    }

    pub fn end(&self) -> f64 {
        self.place(self.edit.end())
    }

    /// Where a time of the recording's edit is.
    pub fn place(&self, t: f64) -> f64 {
        self.at + (t - self.edit.start()) * self.times
    }

    /// And the other way round.
    pub fn within(&self, t: f64) -> f64 {
        self.edit.start() + (t - self.at) / self.times
    }
}

/// Where files that are dragged in would go.
pub struct Landing {
    pub paths: Vec<PathBuf>,
    /// How long each says it is.
    pub secs: Vec<Option<f64>>,
    pub lane: usize,
    pub at: f64,
}

pub enum Phase {
    Idle,
    Recording {
        since: Instant,
        /// What the recording will be called.
        name: String,
        /// The other tracks are playing: where the first sample would be on
        /// the timeline, as it was reckoned each time.
        along: Option<Vec<f64>>,
    },
    Testing(Instant),
}

/// What the microphone heard, all its inputs one after the other.
struct Inputs {
    all: Vec<f32>,
    channels: usize,
}

impl Inputs {
    /// Of these inputs, from 1; of none: the one the voice is in.
    fn of(&self, from: Option<Vec<usize>>) -> Vec<Vec<f32>> {
        let channels = self.channels.max(1);
        let of = |c: usize| self.all.iter().skip(c).step_by(channels).copied().collect();
        match from {
            Some(all) => all.into_iter().map(|n| of(n - 1)).collect(),
            None => vec![voice_channel(&self.all, self.channels)],
        }
    }
}

/// Where a recording goes, and how long it may be.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// The marker it is for; none: it will have one of its own.
    pub marker: Option<usize>,
    /// The clip it is another take of.
    pub of: Option<usize>,
    pub lane: usize,
    pub at: f64,
    pub long: f64,
}

#[derive(Clone, Copy)]
struct Playing {
    /// Where the playhead goes back to.
    back: f64,
    /// Only this part: the selection, or a clip by itself.
    part: Option<(f64, f64)>,
    /// Since when it goes through the time before the start, where nothing sounds.
    before: Option<Instant>,
}

struct Exporting {
    progress: Arc<Progress>,
    /// `None`: it is still going.
    made: Option<Result<Vec<Made>, String>>,
}

type Loaded = (Session, HashMap<PathBuf, Arc<Sound>>);

/// A window beside the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Beside {
    Script,
    /// By its own number.
    Effect(u64),
}

/// The window of an effect.
#[derive(Debug, Clone)]
pub struct Floating {
    /// Its own, whatever its number becomes.
    pub id: u64,
    pub whose: Whose,
    /// From 1.
    pub number: usize,
    pub kind: &'static str,
    /// Where it was when it was shut.
    pub bounds: Option<Bounds<Pixels>>,
    shown: bool,
}

/// What Paste puts on a track.
#[derive(Clone)]
struct Copied {
    clip: auriscope::project::Clip,
    /// Of a selection between the lines of the grid: how far into it the clip
    /// begins, and how long it is.
    between: Option<(f64, f64)>,
}

/// A track that is held by its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carrying {
    pub lane: usize,
    /// Its place in the list if it was let go now, from 0.
    pub to: usize,
    /// Where its top is, from the top of all the lanes.
    pub top: f32,
}

/// A window less wide than this has icons where there were words, and no inspector
/// until it is asked for.
const TIGHT: f32 = 1100.0;

/// How long lanes take to go to a new place.
const SLIDE: Duration = Duration::from_millis(170);

/// Lanes on their way: where each was, by its name, and since when they move.
#[derive(Debug, Clone)]
pub struct Slide {
    pub from: Vec<(String, f32)>,
    /// The one that was let go: it is over the others until it is there.
    pub over: Option<String>,
    since: Instant,
}

impl Slide {
    /// How much of the way is done, fast at first; none when all of it is.
    pub fn done(&self) -> Option<f32> {
        let t = self.since.elapsed().as_secs_f32() / SLIDE.as_secs_f32();
        (t < 1.0).then(|| 1.0 - (1.0 - t).powi(3))
    }
}

/// What a meter shows: how loud it is, how loud it just was, and the most it has been
/// since it plays.
#[derive(Debug, Clone, Copy, Default)]
pub struct Level {
    pub now: [f32; 2],
    pub held: [f32; 2],
    pub top: f32,
}

impl Level {
    fn raise(&mut self, to: [f32; 2]) {
        for (i, v) in to.into_iter().enumerate() {
            self.now[i] = v.max(self.now[i] * 0.88);
            self.held[i] = v.max(self.held[i] * 0.98);
            self.top = self.top.max(v);
        }
    }

    fn moves(&self) -> bool {
        self.held.iter().any(|v| *v > 0.001)
    }
}

pub struct Studio {
    pub prefs: Prefs,
    /// The Player is in front.
    resting: bool,
    pub session: Option<Session>,
    sounds: HashMap<PathBuf, Arc<Sound>>,
    /// The notes as they are played; none: the instrument could not.
    voices: HashMap<Voice, Option<Arc<Sound>>>,
    /// Those that are being played, away from here.
    voicing: HashSet<Voice>,
    /// The windows of the instruments.
    fronts: Fronts,
    pub clips: Vec<Clip>,
    /// What the lines are to sound like, with their markers.
    pub references: Vec<(usize, Clip)>,
    pub room: Option<Room>,
    /// The chosen marker, the chosen clip, and which piece of it.
    pub mark: Option<usize>,
    /// The part of the song that was chosen.
    pub section: Option<usize>,
    pub cur: Option<usize>,
    pub piece: usize,
    pub track: usize,
    pub rack: Rack,
    /// The windows of the effects, the last that was asked for last. Those that
    /// are shut stay, to open where they were.
    windows: Vec<Floating>,
    /// How many there have been.
    windowed: u64,
    /// The one to bring to the front.
    pub raise: Option<Beside>,
    /// Where the script's was when it was shut.
    pub script_bounds: Option<Bounds<Pixels>>,
    pub view: View,
    pub total: f64,
    /// How far down the tracks are scrolled, in pixels.
    pub scroll: f32,
    pub head: f64,
    pub selection: Option<(f64, f64)>,
    pub tool: Tool,
    /// A clip or a selection was chosen since the loop was set: it goes there next.
    pub picked: bool,
    /// Of a marker and the clip under it, the marker was chosen.
    flagged: bool,
    pub snap: bool,
    /// The metronome is on.
    pub metronome: bool,
    /// How long it counts in before what is being recorded, in seconds.
    pub lead: f64,
    pub script_open: bool,
    /// The window is narrow: there is less in it.
    tight: bool,
    /// Whether the inspector was opened or closed, since it is as wide as it is.
    inspector: Option<bool>,
    /// The script is recorded, line after line.
    pub run: Option<Run>,
    /// The track whose lines alone are in the script's window.
    script_of: Option<String>,
    pub export_open: bool,
    /// Lines that were read and wait for a yes.
    pub incoming: Option<Incoming>,
    pub history_open: bool,
    pub load_open: bool,
    /// Where the sound broke, the last one last.
    pub dropouts: Vec<Dropout>,
    /// How many of them each way of the sound told so far.
    told: [u32; 2],
    /// The track that is soloed because it is chosen; empty: the master is.
    soloed: Option<String>,
    broke: [Option<Instant>; 2],
    /// When the numbers of what is heard at once were drawn.
    counted: Instant,
    /// The copies of the project, the last one first.
    pub kept: Rc<Vec<Snapshot>>,
    /// When the last backup was looked to.
    backed: Instant,
    /// The spreadsheet that was written last.
    pub written: Option<PathBuf>,
    pub carrying: Option<Carrying>,
    /// How far under its top the track is held.
    pub grab: f32,
    pub slide: Option<Slide>,
    /// How much room the timeline has, of its height: the window says it.
    pub space: Cell<f32>,
    copied: Option<Copied>,
    /// Files held over the tracks, before they are let go.
    pub landing: Option<Landing>,
    pub gain_db: f32,

    pub phase: Phase,
    pub mic: Result<Input, String>,
    /// The track whose input is heard at once, and what lets it be.
    monitor: Option<(String, Wire, Monitor)>,
    buffer: Vec<f32>,
    pub level: f32,
    pub live: Vec<(f32, f32)>,
    /// The same, of each input by itself.
    pub live_of: Vec<Vec<(f32, f32)>>,
    rest: Vec<f32>,
    /// The other tracks that record with the one that has the room.
    pub with: Vec<usize>,

    /// Each clip with its effects, by its name, and whether they are left out.
    made: HashMap<(String, bool), (Recipe, Ready)>,
    making: HashSet<(String, bool)>,
    /// Something changed that is not heard yet.
    stir: bool,
    dry: bool,
    /// The only clip that is heard.
    alone: Option<usize>,
    desk: Option<Desk>,
    engine: Option<Engine>,
    /// To play as soon as everything is ready.
    wanted: Option<Playing>,
    playing: Option<Playing>,
    pub meter: [f32; 2],
    /// Of each track after its volume, and of the master, the last.
    pub levels: Vec<Level>,
    test: Option<Engine>,

    past: Vec<Project>,
    future: Vec<Project>,
    /// What the last change was, and when.
    last: Option<(String, Instant)>,
    dirty: Option<Instant>,
    /// Counts what is opened, so that an answer that comes late is noticed.
    opened: u64,
    stamp: Option<SystemTime>,
    watched: Instant,
    exporting: Option<Exporting>,
    pub busy: Option<&'static str>,
    pub said: Option<(String, Instant)>,
    pub error: Option<String>,
    /// The spreadsheet, or the project's file, does not work as it is now.
    pub trouble: Option<String>,
}

/// The input that was chosen for all, from 0, or the pair it is in; both from 1.
fn usual(chosen: Option<usize>, stereo: bool, channels: usize) -> Option<Vec<usize>> {
    let chosen = chosen.map(|c| c + 1).filter(|n| *n <= channels);
    if stereo {
        let both = pair(chosen.unwrap_or(1));
        return Some(both).filter(|b| b[1] <= channels);
    }
    chosen.map(|n| vec![n])
}

/// A short tone at the left, then one at the right.
fn beeps() -> Vec<Vec<f32>> {
    const LONG: usize = 19_200;
    let tone = |hz| flow::tone(hz, LONG);
    let still = || std::iter::repeat_n(0.0, LONG);
    vec![
        tone(440.0).chain(still()).collect(),
        still().chain(tone(660.0)).collect(),
    ]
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
    path.extension().is_some_and(|e| e == EXTENSION) || sheet::is_sheet(path)
}

/// Notes that nothing has played yet: silence, as long as at the slowest tempo. It
/// is seen, and never heard.
fn unplayed(score: Score) -> Arc<Sound> {
    const RATE: u32 = 1000;
    let long = score.long * 60.0 / tempo::BPM.0 * f64::from(RATE);
    let audio = sound(vec![vec![0.0; long.ceil() as usize]], RATE);
    Arc::new(Sound {
        pyramid: WaveformPyramid::build(&audio.channels),
        measure: Measure::of(&[], RATE),
        audio,
        score: Some(score),
    })
}

/// What an instrument made of the notes.
fn played(voice: &Voice, folder: &Path, score: Option<Score>) -> Result<Arc<Sound>> {
    let audio = sound(voice.play(folder)?, voice.rate());
    let first = audio.channels.first().map_or(&[][..], |c| c);
    Ok(Arc::new(Sound {
        pyramid: WaveformPyramid::build(&audio.channels),
        measure: Measure::of(first, audio.sample_rate()),
        audio,
        score,
    }))
}

fn load_sound(folder: &Path, file: &Path) -> Result<Arc<Sound>> {
    if is_midi(file) {
        return Ok(unplayed(Score::open(&folder.join(file))?));
    }
    let audio =
        decode_file(&folder.join(file), &|_| {}).with_context(|| file.display().to_string())?;
    Ok(Sound::new(audio))
}

/// Everything slow about opening, away from the window.
fn load(path: &Path, projects: &Path, rate: u32) -> Result<Loaded> {
    let file = if sheet::is_sheet(path) {
        project::of_sheet(path, rate)?
    } else if Session::is_kept(path) {
        Session::back_to(path)?
    } else if opens(path) {
        path.to_path_buf()
    } else {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        project::create(
            projects,
            &free_name(projects, &stem),
            Start::Audio(path),
            None,
        )?
    };
    let session = Session::open(&file)?;
    let mut sounds = HashMap::new();
    for file in session.project.files() {
        if !sounds.contains_key(file) {
            sounds.insert(file.clone(), load_sound(session.folder(), file)?);
        }
    }
    Ok((session, sounds))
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

fn said(e: anyhow::Error) -> String {
    format!("{e:#}")
}

impl Studio {
    pub fn new() -> Self {
        Self {
            prefs: Prefs::load(),
            resting: false,
            session: None,
            sounds: HashMap::new(),
            voices: HashMap::new(),
            voicing: HashSet::new(),
            fronts: Fronts::default(),
            clips: Vec::new(),
            references: Vec::new(),
            room: None,
            mark: None,
            section: None,
            cur: None,
            piece: 0,
            track: 0,
            rack: Rack::Track,
            windows: Vec::new(),
            windowed: 0,
            raise: None,
            script_bounds: None,
            view: View {
                start: 0.0,
                end: 10.0 * RATE,
            },
            total: 10.0,
            scroll: 0.0,
            head: 0.0,
            selection: None,
            tool: Tool::Move,
            picked: false,
            flagged: false,
            snap: true,
            metronome: false,
            lead: 0.0,
            script_open: false,
            tight: false,
            inspector: None,
            run: None,
            script_of: None,
            export_open: false,
            incoming: None,
            history_open: false,
            load_open: false,
            dropouts: Vec::new(),
            told: [0; 2],
            soloed: None,
            broke: [None; 2],
            counted: Instant::now(),
            kept: Default::default(),
            backed: Instant::now(),
            written: None,
            carrying: None,
            grab: 0.0,
            slide: None,
            space: Cell::new(0.0),
            copied: None,
            landing: None,
            gain_db: 0.0,
            phase: Phase::Idle,
            mic: Err(String::new()),
            monitor: None,
            buffer: Vec::new(),
            level: 0.0,
            live: Vec::new(),
            live_of: Vec::new(),
            with: Vec::new(),
            rest: Vec::new(),
            made: HashMap::new(),
            making: HashSet::new(),
            stir: false,
            dry: false,
            alone: None,
            desk: None,
            engine: None,
            wanted: None,
            playing: None,
            meter: [0.0; 2],
            levels: Vec::new(),
            test: None,
            past: Vec::new(),
            future: Vec::new(),
            last: None,
            dirty: None,
            opened: 0,
            stamp: None,
            watched: Instant::now(),
            exporting: None,
            busy: None,
            said: None,
            error: None,
            trouble: None,
        }
    }

    // ---- what is open ------------------------------------------------------

    pub fn project(&self) -> Option<&Project> {
        self.session.as_ref().map(|s| &s.project)
    }

    /// The chosen clip, as the project has it.
    pub fn sheet(&self) -> Option<&Sheet> {
        self.project()?.clips.get(self.cur?)
    }

    /// And where it is seen, when it has a sound.
    pub fn clip(&self) -> Option<&Clip> {
        self.clips.iter().find(|c| Some(c.of) == self.cur)
    }

    /// The chosen marker itself, and not what is under it: that is what is deleted.
    pub fn marker_chosen(&self) -> bool {
        self.flagged && self.mark.is_some()
    }

    /// This clip itself is chosen, and not only the marker over it.
    pub fn clip_chosen(&self, of: usize) -> bool {
        self.cur == Some(of) && !self.marker_chosen()
    }

    pub fn marker(&self) -> Option<&Marker> {
        self.project()?.markers.get(self.mark?)
    }

    /// There is a recording of the chosen marker.
    pub fn recorded(&self) -> Option<usize> {
        self.project()?.clip_of(self.mark?)
    }

    pub fn track_now(&self) -> Option<&Track> {
        self.project()?.tracks.get(self.track)
    }

    /// The effects that are shown, and whether they are heard.
    pub fn racked(&self) -> Option<(bool, &[effects::Effect])> {
        self.list(&self.here())
    }

    fn list(&self, (rack, i): &(Rack, usize)) -> Option<(bool, &[effects::Effect])> {
        let p = self.project()?;
        Some(match rack {
            Rack::Track => {
                let t = p.tracks.get(*i)?;
                (t.effects_on, &t.effects)
            }
            Rack::Clip => {
                let c = p.clips.get(*i)?;
                (c.effects_on, &c.effects)
            }

            Rack::Master => (p.master.effects_on, &p.master.effects),
        })
    }

    /// The list that is shown, and its place among the tracks or the clips.
    fn here(&self) -> (Rack, usize) {
        let i = match self.rack {
            Rack::Track => self.track,
            Rack::Clip => self.cur.unwrap_or(usize::MAX),
            Rack::Master => 0,
        };
        (self.rack.clone(), i)
    }

    fn place(&self, whose: &Whose) -> Option<(Rack, usize)> {
        let p = self.project()?;
        Some(match whose {
            Whose::Track(name) => (Rack::Track, p.track(name)?),
            Whose::Clip(name) => (Rack::Clip, p.clip(name)?),

            Whose::Master => (Rack::Master, 0),
        })
    }

    fn named(&self, (rack, i): &(Rack, usize)) -> Option<Whose> {
        let p = self.project()?;
        Some(match rack {
            Rack::Track => Whose::Track(p.tracks.get(*i)?.name.clone()),
            Rack::Clip => Whose::Clip(p.clips.get(*i)?.name.clone()),

            Rack::Master => Whose::Master,
        })
    }

    pub fn effect_of(&self, whose: &Whose, number: usize) -> Option<&effects::Effect> {
        let list = self.list(&self.place(whose)?)?;
        list.1.get(number.checked_sub(1)?)
    }

    // ---- the windows of the effects --------------------------------------------

    pub fn floating(&self) -> impl Iterator<Item = &Floating> {
        self.windows.iter().filter(|f| f.shown)
    }

    /// Whether the effect of the list that is shown has its window open.
    pub fn floats(&self, number: usize) -> bool {
        let whose = self.named(&self.here());
        let is = |f: &Floating| f.number == number && Some(&f.whose) == whose.as_ref();
        self.floating().any(is)
    }

    /// Which windows there are to be beside the main one.
    pub fn beside(&self) -> Vec<Beside> {
        let script = (self.script_open && self.session.is_some()).then_some(Beside::Script);
        let effects = self.floating().map(|f| Beside::Effect(f.id));
        script.into_iter().chain(effects).collect()
    }

    /// Where a window that was shut had been put.
    pub fn window_was(&mut self, which: Beside, bounds: Bounds<Pixels>) {
        match which {
            Beside::Script => self.script_bounds = Some(bounds),
            Beside::Effect(id) => {
                if let Some(f) = self.windows.iter_mut().find(|f| f.id == id) {
                    f.bounds = Some(bounds);
                }
            }
        }
    }

    pub fn shut_window(&mut self, which: Beside) {
        match which {
            Beside::Script => {
                self.script_open = false;
                self.leave_run();
            }
            Beside::Effect(id) => {
                if let Some(f) = self.windows.iter_mut().find(|f| f.id == id) {
                    f.shown = false;
                }
            }
        }
    }

    fn show_window(&mut self, whose: Whose, number: usize) -> Result<(), String> {
        let list = self.place(&whose).and_then(|p| self.list(&p));
        let list = list.map_or(&[][..], |l| l.1);
        let effect = number.checked_sub(1).and_then(|i| list.get(i));
        let kind = effect.ok_or_else(|| text::effects_there(list.len()))?.kind;
        let known = |f: &Floating| f.number == number && f.whose == whose;
        let mut f = match self.windows.iter().position(known) {
            Some(i) => self.windows.remove(i),
            None => {
                self.windowed += 1;
                Floating {
                    id: self.windowed,
                    whose,
                    number,
                    kind: kind.key,
                    bounds: None,
                    shown: true,
                }
            }
        };
        self.raise = Some(Beside::Effect(f.id));
        f.shown = true;
        self.windows.push(f);
        Ok(())
    }

    /// The windows of what is not there any more go.
    fn settle_windows(&mut self) {
        let mut all = std::mem::take(&mut self.windows);
        all.retain(|f| {
            let e = self.effect_of(&f.whose, f.number);
            e.is_some_and(|e| e.kind.key == f.kind)
        });
        self.windows = all;
    }

    /// What was changed in the windows of the instruments, and they follow the rest.
    fn settle_fronts(&mut self) -> bool {
        let mut any = false;
        while let Some((track, said)) = self.fronts.next() {
            any = true;
            let done = match said {
                Tell::Open => Ok(()),
                Tell::Set { file, preset } => {
                    let done = self.set_instrument(&track, &file, preset.as_deref());
                    std::fs::remove_file(&file).ok();
                    self.follow_fronts(Some(&track));
                    done
                }
                Tell::On(on) => {
                    let track = Some(track);
                    self.instrument_on(on, track.as_deref())
                }
                Tell::Failed(e) => Err(e),
            };
            if let Err(e) = done {
                self.error = Some(e);
            }
        }
        self.follow_fronts(None);
        any
    }

    fn follow_fronts(&mut self, from: Option<&str>) {
        if let Some(s) = &self.session {
            let fronts = &mut self.fronts;
            fronts.follow(&s.project, s.folder(), &self.prefs, from);
        }
    }

    fn set_instrument(
        &mut self,
        track: &str,
        file: &Path,
        preset: Option<&str>,
    ) -> Result<(), String> {
        let of = self.lane(Some(track))?;
        // Turned about for a while, it is one change.
        let key = format!("instrument {track}");
        self.change(&key, |s| s.set_instrument(of, file, preset))
    }

    fn instrument_on(&mut self, on: bool, track: Option<&str>) -> Result<(), String> {
        let of = self.lane(track)?;
        self.change("", |s| {
            let i = s.project.tracks[of].instrument.as_mut();
            i.context(text::NO_INSTRUMENT)?.on = on;
            Ok(())
        })
    }

    /// They follow what has another name now.
    fn windows_go(&mut self, from: &Whose, to: &Whose) {
        for f in self.windows.iter_mut().filter(|f| f.whose == *from) {
            f.whose = to.clone();
        }
    }

    pub fn recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    pub fn idle(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    /// This clip or reference is being heard by itself.
    pub fn plays_alone(&self, of: usize) -> bool {
        self.playing.is_some() && self.alone == Some(of)
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some() || self.wanted.is_some()
    }

    /// How much is recorded; under 0 while it counts in.
    pub fn live_secs(&self) -> f64 {
        self.live.len() as f64 * BIN_SECS - self.lead
    }

    /// The bars and beats, when there is a grid of them.
    pub fn bars(&self) -> Option<&Tempo> {
        let tempo = self.project().map(|p| &p.tempo);
        tempo.filter(|t| t.grid.is_some())
    }

    /// The same, when things go on the lines.
    pub fn snaps(&self) -> Option<&Tempo> {
        self.bars().filter(|_| self.snap)
    }

    /// A time that was pointed at: on the nearest line, if there are.
    pub fn on_line(&self, t: f64) -> f64 {
        self.snaps().map_or(t, |tempo| tempo.nearest(t))
    }

    /// Its clicks are heard: never over a clip by itself, or a script.
    fn clicks(&self) -> bool {
        self.metronome && self.alone.is_none() && self.run.is_none()
    }

    /// How far after a clip this long the same one goes.
    fn repeat(&self, long: f64) -> f64 {
        self.snaps().map_or(long, |tempo| tempo.repeat(long))
    }

    /// The name of what is open, for the window.
    pub fn name(&self) -> Option<String> {
        self.session.as_ref().map(Session::name)
    }

    pub fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.leave();
        self.busy = Some(text::OPENING);
        self.error = None;
        self.load(path, true, cx);
    }

    fn load(&mut self, path: PathBuf, fresh: bool, cx: &mut Context<Self>) {
        let (projects, rate) = (self.prefs.projects(), self.prefs.rate);
        self.opened += 1;
        let opened = self.opened;
        let work = cx.background_spawn(async move { load(&path, &projects, rate) });
        cx.spawn(async move |this, cx| {
            let loaded = work.await;
            this.update(cx, |this, cx| {
                if this.opened == opened {
                    this.loaded(loaded, fresh, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn loaded(&mut self, loaded: Result<Loaded>, fresh: bool, cx: &mut Context<Self>) {
        self.busy = None;
        // Something was done meanwhile: that is written first, then it is read
        // again.
        if !fresh && (self.dirty.is_some() || !self.idle()) {
            self.stamp = None;
            return;
        }
        let (session, sounds) = match loaded {
            Ok(l) => l,
            Err(e) if fresh => return self.error = Some(said(e)),
            Err(e) => return self.trouble = Some(said(e)),
        };
        self.trouble = None;
        self.stamp = stamp(&session);
        let before = self.session.replace(session);
        if fresh {
            self.sounds = sounds;
            self.start_with(cx);
        } else {
            self.sounds.extend(sounds);
            if let Some(b) = before {
                self.changed_under(b.project);
            }
        }
        cx.notify();
    }

    /// Another project is open: nothing of the one before is left.
    fn start_with(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.session else { return };
        self.prefs.opened(&s.file);
        (self.script_open, self.script_of) = (false, None);
        self.run = None;
        let markers = 0..s.project.markers.len();
        let first = markers.clone().find(|i| s.project.clip_of(*i).is_none());
        let first = first.or(markers.clone().next());
        self.past.clear();
        self.future.clear();
        self.last = None;
        self.made.clear();
        (self.desk, self.engine) = (None, None);
        (self.track, self.rack) = (0, Rack::Track);
        self.windows.clear();
        (self.incoming, self.written) = (None, None);
        // Its recordings are in the folder of the other project.
        self.copied = None;
        (self.selection, self.exporting, self.export_open) = (None, None, false);
        (self.head, self.scroll) = (0.0, 0.0);
        (self.mark, self.cur) = (None, None);
        self.arrange();
        self.fit();
        if let Some(first) = first {
            self.go(first);
        }
        self.history_open = false;
        self.dropouts.clear();
        self.soloed = None;
        self.back_up(text::AS_OPENED);
        self.refresh(cx);
        if self.mic.is_err() {
            self.open_mic();
        }
    }

    /// The project was written by somebody else: what was here can be had back.
    fn changed_under(&mut self, was: Project) {
        let Some(s) = &self.session else { return };
        if s.project == was {
            return;
        }
        let clip = self.cur.and_then(|c| was.clips.get(c));
        let clip = clip.and_then(|c| s.project.clip(&c.name));
        let mark = self.mark.and_then(|m| was.markers.get(m));
        let mark = mark.and_then(|m| {
            let there = s.project.marker_on(&m.track, m.id());
            there.or_else(|| s.project.marker(m.id()))
        });
        let track = was.tracks.get(self.track);
        let track = track.and_then(|t| s.project.track(&t.name));
        (self.mark, self.cur) = (mark, clip);
        self.track = track.unwrap_or(0);
        self.remember(was);
        self.last = None;
        self.say(text::PROJECT_CHANGED);
        self.arrange();
        self.stir = true;
    }

    fn remember(&mut self, was: Project) {
        self.past.push(was);
        self.future.clear();
        if self.past.len() > UNDOS {
            self.past.remove(0);
        }
    }

    /// Before the project goes: nothing said or changed is lost.
    pub fn leave(&mut self) {
        self.run = None;
        if self.recording() {
            self.listen();
            self.finish();
        }
        self.phase = Phase::Idle;
        self.stop();
        if self.dirty.is_some()
            && let Err(e) = self.save()
            && let Some(s) = &self.session
        {
            // Somebody else's is in its place: ours is a copy.
            log::error!("{e:#}");
            if let Err(e) = s.keep(false, text::NOT_MINE) {
                log::error!("{e:#}");
            }
        }
        self.dirty = None;
        self.prefs.save();
    }

    pub fn close(&mut self) {
        self.leave();
        self.fronts.hide_all();
        if let Some(e) = &self.exporting {
            e.progress.stop.store(true, Ordering::Relaxed);
        }
        self.opened += 1;
        self.session = None;
        self.monitor = None;
        self.clips.clear();
        self.room = None;
        self.sounds.clear();
        self.voices.clear();
        self.voicing.clear();
        self.made.clear();
        (self.desk, self.engine, self.exporting) = (None, None, None);
        self.export_open = false;
        (self.incoming, self.written) = (None, None);
        self.trouble = None;
        self.error = None;
        // Nobody is being recorded: the microphone's light goes off.
        self.mic = Err(String::new());
    }

    /// A copy of the project as it is, if it is not as the last one.
    fn back_up(&mut self, why: &str) {
        self.backed = Instant::now();
        let Some(s) = &self.session else { return };
        if let Err(e) = s.keep(false, why) {
            self.error = Some(said(e));
        }
        self.kept = Rc::new(s.kept());
    }

    fn save_version(&mut self, note: &str) -> Result<(), String> {
        let s = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
        s.keep(true, note).map_err(said)?;
        self.kept = Rc::new(s.kept());
        if let Some(name) = self.kept.iter().find(|k| k.version).map(|k| k.name.clone()) {
            self.say(text::version_kept(&name));
        }
        Ok(())
    }

    fn go_back(&mut self, name: &str) -> Result<(), String> {
        if self.recording() {
            return Err(text::RECORDING_NOW.into());
        }
        let of = self.kept.iter().find(|k| k.name == name);
        let of = of.ok_or_else(|| format!("no version is called “{name}”"))?;
        let then = Session::read_kept(&of.file).map_err(said)?;
        self.stop();
        self.back_up(text::BEFORE_BACK);
        // It may have fewer of everything.
        (self.mark, self.cur, self.selection) = (None, None, None);
        (self.track, self.rack) = (0, Rack::Track);
        self.windows.clear();
        self.change("", |s| {
            s.project = then;
            Ok(())
        })?;
        self.need_sounds();
        self.arrange();
        self.history_open = false;
        Ok(())
    }

    fn save(&mut self) -> Result<()> {
        if let Some(s) = &mut self.session {
            s.save()?;
            self.stamp = stamp(s);
        }
        self.dirty = None;
        Ok(())
    }

    fn new_project(
        &mut self,
        name: Option<String>,
        rate: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let rate = rate.unwrap_or(self.prefs.rate);
        let folder = self.prefs.projects();
        let name = name.unwrap_or_else(|| free_name(&folder, text::NEW_PROJECT_NAME));
        let file = project::create(&folder, &name, Start::Empty, Some(rate)).map_err(said)?;
        self.open(file, cx);
        Ok(())
    }

    pub fn say(&mut self, what: impl Into<String>) {
        self.said = Some((what.into(), Instant::now()));
    }

    // ---- changes -------------------------------------------------------------

    /// Changes the project. The same `key` again soon after goes on with the
    /// same change; an empty one never does. While something is pulled about
    /// it always starts from how it was.
    pub fn change<T>(
        &mut self,
        key: &str,
        how: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T, String> {
        let s = self.session.as_mut().ok_or(text::NOTHING_OPEN)?;
        let pulled = key.starts_with(PULL);
        let on = |(k, t): &(String, Instant)| k == key && (pulled || t.elapsed() < SAME);
        let same = !key.is_empty() && self.last.as_ref().is_some_and(on);
        let was = s.project.clone();
        if let Some(first) = self.past.last().filter(|_| same && pulled) {
            s.project = first.clone();
        }
        let before = s.project.clone();
        let done = how(s).and_then(|done| s.project.check_groups().map(|()| done));
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                s.project = was;
                return Err(said(e));
            }
        };
        s.project.follow_change(&before);
        if s.project == was {
            return Ok(done);
        }
        if !same {
            self.remember(was);
        }
        self.future.clear();
        self.last = Some((key.to_owned(), Instant::now()));
        self.error = None;
        self.changed();
        Ok(done)
    }

    fn changed(&mut self) {
        self.dirty = Some(Instant::now());
        self.stir = true;
        self.arrange();
    }

    fn step(&mut self, back: bool) -> Result<(), String> {
        let s = self.session.as_mut().ok_or(text::NOTHING_OPEN)?;
        let (from, to) = match back {
            true => (&mut self.past, &mut self.future),
            false => (&mut self.future, &mut self.past),
        };
        let then = from
            .pop()
            .ok_or(if back { text::NO_UNDO } else { text::NO_REDO })?;
        let was = std::mem::replace(&mut s.project, then);
        // How it is seen and exported is not a change of the sound.
        s.project.export = was.export.clone();
        s.project.around = was.around;
        s.project.master.height = was.master.height;
        // What is alone because it is chosen is not either.
        let solo = self.prefs.solo_selected;
        for t in &mut s.project.tracks {
            if let Some(i) = was.track(&t.name) {
                t.height = was.tracks[i].height;
                t.references_folded = was.tracks[i].references_folded;
                t.closed = t.folder && was.tracks[i].closed;
                if solo {
                    t.solo = was.tracks[i].solo;
                }
            }
        }
        to.push(was);
        self.last = None;
        self.need_sounds();
        self.changed();
        Ok(())
    }

    /// The recordings that are on a track again.
    fn need_sounds(&mut self) {
        let Some(s) = &self.session else { return };
        let mut failed = None;
        for file in s.project.files() {
            if !self.sounds.contains_key(file) {
                match load_sound(s.folder(), file) {
                    Ok(sound) => drop(self.sounds.insert(file.clone(), sound)),
                    Err(e) => failed = Some(said(e)),
                }
            }
        }
        self.error = failed.or(self.error.take());
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    // ---- the timeline ----------------------------------------------------------

    /// Where everything is seen.
    fn arrange(&mut self) {
        // Seeing everything, one goes on seeing everything.
        let was = self.whole();
        let all =
            (self.view.start - was.start).abs() < 1.0 && (self.view.end - was.end).abs() < 1.0;
        let recording = !self.idle() && !matches!(self.phase, Phase::Testing(_));
        let live = self.live_secs();
        let Some(session) = &self.session else { return };
        let project = &session.project;
        self.cur = self.cur.filter(|c| *c < project.clips.len());
        self.mark = self.mark.filter(|m| *m < project.markers.len());
        self.section = self.section.filter(|s| *s < project.sections.len());
        self.track = self.track.min(project.tracks.len().saturating_sub(1));
        self.clips.clear();
        for (of, c) in project.clips.iter().enumerate() {
            let (Some(take), Some(lane)) = (c.chosen(), project.track(&c.track)) else {
                continue;
            };
            let voice = Voice::of(project, of).and_then(|v| self.voices.get(&v)?.as_ref());
            let Some(sound) = voice.or_else(|| self.sounds.get(&take.file)) else {
                continue;
            };
            let edit = take.edit();
            let long = edit.end() - edit.start();
            if long <= 0.0 {
                continue;
            }
            self.clips.push(Clip {
                of,
                lane,
                at: c.start,
                times: project.long(of) / long,
                edit,
                sound: sound.clone(),
            });
        }
        self.references.clear();
        for (k, (marker, c)) in project.references_as_clips().into_iter().enumerate() {
            let sound = c
                .chosen()
                .and_then(|t| Some((t, self.sounds.get(&t.file)?)));
            if let Some((take, sound)) = sound.filter(|(t, _)| t.secs > 0.0) {
                let clip = Clip {
                    // As in the project that has them: after its own.
                    of: project.clips.len() + k,
                    lane: project.track(&project.markers[marker].track).unwrap_or(0),
                    at: c.start,
                    times: 1.0,
                    edit: take.edit(),
                    sound: sound.clone(),
                };
                self.references.push((marker, clip));
            }
        }
        if !recording {
            // A marker that has nothing yet shows where it will be.
            let empty = self.mark.filter(|m| project.clip_of(*m).is_none());
            self.room = empty.map(|m| {
                let there = &project.markers[m];
                Room {
                    marker: Some(m),
                    of: None,
                    lane: project.track(&there.track).unwrap_or(0),
                    at: there.start,
                    long: there.end - there.start,
                }
            });
        }
        let room = self.room.map_or(0.0, |r| r.at + r.long.max(live));
        let marks = project.markers.iter().map(|m| m.end);
        let refers = self.references.iter().map(|r| r.1.end());
        // The metronome goes on after the last sound.
        let on = self.metronome && self.playing.is_some();
        let head = if on { self.head } else { 0.0 };
        let end = marks.chain(refers).chain([head]);
        let end = end.fold(project.end().max(room), f64::max);
        let room = project
            .tempo
            .grid
            .map_or(0.0, |_| ROOM * project.tempo.bar());
        self.total = (end + (end * 0.08).clamp(1.0, 20.0).max(room)).max(8.0);
        match all {
            true => self.fit(),
            false => self.along(0.0),
        }
        self.head = self.head.min(self.total);
        let pieces = self.clip().map_or(0, |c| c.edit.pieces.len());
        self.piece = self.piece.min(pieces.saturating_sub(1));
    }

    /// All there is, with a little before it.
    fn whole(&self) -> View {
        let end = self.total * RATE;
        View {
            start: -end * LEAD / (1.0 - LEAD),
            end,
        }
    }

    pub fn fit(&mut self) {
        self.view = self.whole();
    }

    /// Looks from here on, at this much, as far as one can go.
    fn look(&mut self, start: f64, len: f64) {
        let total = self.total * RATE;
        let len = len.clamp(CLOSEST, total * WIDEST);
        let low = -len * LEAD;
        let start = start.clamp(low, (total - len).max(low));
        self.view = View {
            start,
            end: start + len,
        };
    }

    /// Along the time, by these frames.
    pub fn along(&mut self, by: f64) {
        self.look(self.view.start + by, self.view.len());
    }

    /// Closer or further, with the point at `at` (0 to 1) staying where it is.
    pub fn zoom(&mut self, by: f64, at: f64) {
        let len = (self.view.len() * by).clamp(CLOSEST, self.total * RATE * WIDEST);
        self.look(self.view.start + (self.view.len() - len) * at, len);
    }

    /// Brings a stretch into view, moving as little as it takes.
    fn show(&mut self, a: f64, b: f64) {
        let (a, b) = (a * RATE, b * RATE);
        let v = self.view;
        if (b - a) > v.len() * 0.9 {
            self.look(a - (b - a) * 0.1, (b - a) * 1.2);
        } else if a < v.start || b > v.end {
            self.look(a - (v.len() - (b - a)) * 0.35, v.len());
        }
    }

    /// To a marker; it comes into view.
    pub fn go(&mut self, marker: usize) {
        self.stop();
        self.selection = None;
        self.choose_marker(marker);
        if let Some((a, b)) = self.marker().map(|m| (m.start, m.end)) {
            self.head = a;
            self.show((a - 0.2).max(0.0), b + 0.2);
        }
    }

    /// To a part of the song: what plays goes on from there.
    pub fn go_section(&mut self, i: usize) {
        let Some((a, b)) = self.project().and_then(|p| p.section(i)) else {
            return;
        };
        self.seek(a);
        (self.selection, self.section, self.picked) = (None, Some(i), true);
        self.show(a, b);
    }

    fn change_section<T>(
        &mut self,
        how: impl FnOnce(&mut Project, usize) -> T,
    ) -> Result<T, String> {
        let of = self.section.ok_or(text::NO_SECTION)?;
        self.change("", |s| Ok(how(&mut s.project, of)))
    }

    /// Chooses a marker, and its recording, without moving anything.
    /// Whose lines alone the script's window has.
    pub fn whose_lines(&self) -> Option<&str> {
        let of = self.script_of.as_deref().filter(|_| self.script_open)?;
        self.project()?.track(of).map(|_| of)
    }

    /// The lines one goes through: all, or those of the one that was asked for.
    pub fn lines(&self) -> Vec<usize> {
        let markers = self.project().map_or(&[][..], |p| &p.markers);
        let of = self.whose_lines();
        let here = |t: &str| of.is_none_or(|o| o.eq_ignore_ascii_case(t));
        let all = markers.iter().enumerate();
        all.filter(|(_, m)| here(&m.track))
            .map(|(i, _)| i)
            .collect()
    }

    /// Something is to be said: of a script, or written here. The markers of
    /// what was only recorded are no lines.
    pub fn has_script(&self) -> bool {
        let said = |m: &Marker| m.is_line() || !m.text.is_empty();
        self.project().is_some_and(|p| p.markers.iter().any(said))
    }

    /// A marker for a line that is written here, after all there is on the chosen
    /// track. The one that was made and left empty is taken again.
    pub fn new_line(&mut self) -> Result<(), String> {
        let bare = self.marker().is_some_and(|m| m.text.is_empty());
        if bare && self.recorded().is_none() {
            return Ok(());
        }
        let project = self.project().ok_or(text::NOTHING_OPEN)?;
        // A folder has nothing on it: then the first that can.
        let holds = |i: &usize| project.tracks.get(*i).is_some_and(Track::holds);
        let mut lanes = [self.track].into_iter().chain(0..project.tracks.len());
        let lane = lanes.find(holds).ok_or(text::NO_TRACK)?;
        let track = project.tracks[lane].name.clone();
        let clips = self.clips.iter().filter(|c| c.lane == lane);
        let marks = project.markers.iter().filter(|m| m.track == track);
        let ends = clips.map(Clip::end).chain(marks.map(|m| m.end));
        let at = ends.reduce(f64::max).map_or(0.0, |end| end + 1.0);
        let name = project.free_name(text::LINE);
        let there = (at, at + 3.0);
        let new = self.change("", |s| s.project.add_marker(&name, &track, there))?;
        self.go(new);
        Ok(())
    }

    pub fn choose_marker(&mut self, marker: usize) {
        let Some(project) = self.project() else {
            return;
        };
        let Some(m) = project.markers.get(marker) else {
            return;
        };
        let lane = project.track(&m.track).unwrap_or(0);
        let clip = project.clip_of(marker);
        (self.mark, self.cur, self.piece, self.track) = (Some(marker), clip, 0, lane);
        self.flagged = true;
        self.arrange();
    }

    /// To a clip; it comes into view.
    fn go_clip(&mut self, clip: usize) {
        self.stop();
        self.selection = None;
        self.choose(clip, 0);
        (self.picked, self.section) = (true, None);
        if let Some((a, b)) = self.clip().map(|c| (c.start(), c.end())) {
            self.head = a;
            self.show((a - 0.2).max(0.0), b + 0.2);
        }
    }

    /// The clip at a time of a track.
    pub fn under(&self, t: f64, lane: usize) -> Option<&Clip> {
        let on = |c: &&Clip| c.lane == lane && t >= c.start() && t <= c.end();
        // The one drawn last is the one on top.
        self.clips.iter().rfind(on)
    }

    /// Chooses a clip without moving anything.
    pub fn choose(&mut self, clip: usize, piece: usize) {
        (self.cur, self.flagged) = (Some(clip), false);
        self.mark = self.project().and_then(|p| p.marker_of(clip));
        self.piece = piece;
        if let Some(lane) = self.clip().map(|c| c.lane) {
            self.track = lane;
        }
        self.arrange();
    }

    /// A track, and nothing that is on it or on another.
    pub fn choose_lane(&mut self, lane: usize) {
        (self.mark, self.cur, self.piece, self.track) = (None, None, 0, lane);
        self.flagged = false;
        self.arrange();
    }

    /// The marker at a time, when it is of the chosen track: one goes to a time
    /// and not to another track.
    fn marker_here(&self, t: f64) -> Option<usize> {
        let p = self.project()?;
        let track = |m: &Marker| p.track(&m.track).unwrap_or(0) == self.track;
        p.marker_at(t, track)
    }

    /// What there is under the playhead, on the chosen track.
    fn choose_here(&mut self) {
        let t = self.head;
        let under = self.under(t, self.track);
        if let Some((of, piece)) = under.map(|c| (c.of, c.edit.piece_at(c.within(t)))) {
            self.choose(of, piece.unwrap_or(0));
        } else if let Some(m) = self.marker_here(t) {
            self.choose_marker(m);
        } else {
            (self.mark, self.cur) = (None, None);
            self.arrange();
        }
    }

    /// The playhead; what is playing goes on from there. The track stays.
    /// Before the start it goes as far as one sees.
    pub fn seek(&mut self, t: f64) {
        let t = t.clamp((self.view.start / RATE).min(0.0), self.total);
        self.head = t;
        self.choose_here();
        let (around, frames) = (self.around(None), self.frames());
        if let (Some(p), Some(e)) = (&mut self.playing, &self.engine) {
            *p = Playing {
                back: t,
                part: None,
                before: (t < 0.0).then(Instant::now),
            };
            // After the loop it goes on to the end.
            let ahead = around.filter(|l| t < l.1);
            e.shared.set_loop(ahead.map(frames));
            e.seek((t * self.session.as_ref().map_or(RATE, rate)) as u64);
            match t < 0.0 {
                true => e.pause(),
                false => e.play(),
            }
        }
    }

    // ---- editing ---------------------------------------------------------------

    /// Changes how the chosen clip is cut. `whence` is the clip as it was, for
    /// something that is being pulled; its start goes with the cut.
    pub fn put_edit(&mut self, key: &str, whence: &Clip, edit: &Edit) -> Result<(), String> {
        if edit.pieces.is_empty() {
            return Err(text::NOTHING_LEFT.into());
        }
        let start = whence.at + (edit.start() - whence.edit.start()) * whence.times;
        let (of, pieces) = (whence.of, edit.pieces.clone());
        self.change(key, |s| {
            let c = &mut s.project.clips[of];
            c.start = start.max(0.0);
            c.chosen_mut().context(text::NO_RECORDING)?.pieces = pieces;
            Ok(())
        })
    }

    fn edit(&mut self, how: impl FnOnce(&mut Edit, &Clip)) -> Result<(), String> {
        let clip = self.clip().ok_or(text::NO_RECORDING)?.clone();
        let mut edit = clip.edit.clone();
        how(&mut edit, &clip);
        self.put_edit("", &clip, &edit)
    }

    /// Takes out the selection, or the chosen marker, or the clip or what is chosen
    /// of it.
    fn cut(&mut self, close: bool) -> Result<(), String> {
        if self.selection.is_none() && self.marker_chosen() {
            return self.remove_marker();
        }
        let (range, piece) = (self.selection, self.piece);
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let all = match range {
            Some((a, b)) => a <= clip.start() && b >= clip.end(),
            None => clip.edit.pieces.len() < 2,
        };
        if all {
            return self.remove();
        }
        self.edit(|e, c| match range {
            Some((a, b)) => e.cut(c.within(a), c.within(b), close),
            None => e.remove(piece, close),
        })?;
        if let Some((a, _)) = self.selection.take() {
            self.head = a;
        }
        Ok(())
    }

    fn copy(&mut self, cut: bool) -> Result<(), String> {
        if cut && self.selection.is_none() && self.marker_chosen() {
            return Err(text::NO_CLIP.into());
        }
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let range = match (self.selection, clip.edit.pieces.get(self.piece)) {
            (Some((a, b)), _) => Some((clip.within(a), clip.within(b))),
            (None, Some(p)) if clip.edit.pieces.len() > 1 => Some((p.at, p.at + p.secs())),
            _ => None,
        };
        let project = self.project().ok_or(text::NOTHING_OPEN)?;
        let new = project.copy(clip.of, range).map_err(said)?;
        let over = |(a, b): &(f64, f64)| *a < clip.end() && *b > clip.start();
        let between = self.selection.filter(over);
        let between = between.filter(|_| self.snaps().is_some());
        let between = between.zip(new.chosen()).map(|((a, b), take)| {
            let into = clip.place(take.edit().start()) - a;
            (into, b - a)
        });
        self.copied = Some(Copied { clip: new, between });
        if cut { self.cut(false) } else { Ok(()) }
    }

    pub fn has_copied(&self) -> bool {
        self.copied.is_some()
    }

    /// The playhead goes to its end, or to the line after it: once more, and it is
    /// there twice.
    fn paste(&mut self) -> Result<(), String> {
        let copied = self.copied.clone().ok_or(text::NOTHING_COPIED)?;
        let track = self.track_now().ok_or(text::NO_TRACK)?.name.clone();
        if self.is_playing() {
            self.stop();
        }
        let at = self.head.max(0.0);
        let (into, long) = copied.between.unzip();
        let start = at + into.unwrap_or(0.0);
        let new = self.change("", |s| Ok(s.project.paste(copied.clip, &track, start)))?;
        self.selection = None;
        self.choose(new, 0);
        if let Some(own) = self.clip().map(|c| c.end() - c.start()) {
            self.head = at + long.unwrap_or_else(|| self.repeat(own));
        }
        Ok(())
    }

    fn remove(&mut self) -> Result<(), String> {
        let cur = self.cur.ok_or(text::NO_CLIP)?;
        self.selection = None;
        self.cur = None;
        self.change("", |s| {
            s.project.remove_clip(cur);
            Ok(())
        })
    }

    fn remove_marker(&mut self) -> Result<(), String> {
        let mark = self.mark.ok_or(text::NO_MARKER)?;
        // The next Delete is not for what was under it.
        if self.marker_chosen() {
            self.cur = None;
        }
        (self.mark, self.flagged) = (None, false);
        self.change("", |s| {
            s.project.markers.remove(mark);
            Ok(())
        })
    }

    fn split(&mut self) -> Result<(), String> {
        let (t, cur) = (self.head, self.cur.ok_or(text::NO_CLIP)?);
        let at = self.clip().ok_or(text::NO_RECORDING)?.within(t);
        let new = self.change("", |s| s.project.split(cur, at))?;
        self.choose(new, 0);
        Ok(())
    }

    /// Shortens the pauses inside the voice.
    fn pauses(&mut self) -> Result<(), String> {
        let clip = self.clip().ok_or(text::NO_RECORDING)?;
        let floor = clip.sound.measure.noise_dbfs;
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

    fn show_take(&mut self, take: usize) -> Result<(), String> {
        let cur = self.cur.ok_or(text::NO_CLIP)?;
        self.change("take", |s| {
            let c = &mut s.project.clips[cur];
            if take == 0 || take > c.takes.len() {
                bail!("there are {} takes", c.takes.len());
            }
            c.take = Some(take);
            Ok(())
        })?;
        self.piece = 0;
        self.need_sounds();
        self.arrange();
        Ok(())
    }

    // ---- markers ------------------------------------------------------------------

    /// Around the selection, or the chosen clip, or a few seconds from the
    /// playhead on.
    fn add_marker(&mut self, name: Option<String>) -> Result<(), String> {
        let project = self.project().ok_or(text::NOTHING_OPEN)?;
        let clip = self.clip();
        let there = match (self.selection, clip) {
            (Some(range), _) => range,
            (None, Some(c)) => (c.start(), c.end()),
            (None, None) => (self.head.max(0.0), self.head.max(0.0) + 3.0),
        };
        let lane = clip.map_or(self.track, |c| c.lane);
        let track = project.tracks[lane].name.clone();
        let own = clip.and_then(|c| project.clips.get(c.of));
        let own = own.map(|c| c.name.clone());
        let name = name.map(|n| n.trim().replace(' ', "_")).or(own);
        let name = name.unwrap_or_else(|| project.free_name(text::MARKER));
        let new = self.change("", |s| s.project.add_marker(&name, &track, there))?;
        self.choose_marker(new);
        Ok(())
    }

    /// `carry`: what is under it goes along. `lane`: to this track.
    pub fn place_marker(
        &mut self,
        key: &str,
        marker: usize,
        (a, b): (f64, f64),
        carry: bool,
        lane: Option<usize>,
    ) -> Result<(), String> {
        let a = a.max(0.0);
        if b - a < SHORTEST {
            return Err(text::NOTHING_LEFT.into());
        }
        self.change(key, |s| {
            let track = lane.map(|l| s.project.tracks[l].name.clone());
            s.project
                .place_marker(marker, (a, b), carry, track.as_deref());
            Ok(())
        })?;
        self.track = lane.unwrap_or(self.track);
        Ok(())
    }

    // ---- tracks ----------------------------------------------------------------

    /// `None`: the master.
    fn whose(&self, track: Option<&str>) -> Result<Option<usize>, String> {
        let project = self.project().ok_or(text::NOTHING_OPEN)?;
        match track {
            None => Ok(Some(self.track)),
            Some(t) if t.eq_ignore_ascii_case(MASTER) => Ok(None),
            Some(t) => project
                .track(t)
                .or_else(|| t.parse::<usize>().ok()?.checked_sub(1))
                .filter(|i| *i < project.tracks.len())
                .map(Some)
                .ok_or_else(|| format!("no track is called “{t}”")),
        }
    }

    fn lane(&self, track: Option<&str>) -> Result<usize, String> {
        self.whose(track)?.ok_or_else(|| text::NOT_MASTER.into())
    }

    fn on_track(
        &mut self,
        what: &str,
        track: Option<&str>,
        how: impl FnOnce(&mut Track),
    ) -> Result<(), String> {
        let whose = self.whose(track)?;
        self.change(&format!("{what} {whose:?}"), |s| {
            how(match whose {
                Some(i) => &mut s.project.tracks[i],
                None => &mut s.project.master,
            });
            Ok(())
        })
    }

    /// With that setting, another track was chosen: it is soloed, and no other. On
    /// the master, all are heard. To choose is no change to undo. Until the next is
    /// chosen, solos can be pressed as always.
    fn solo_follows(&mut self) {
        if !self.prefs.solo_selected || !self.idle() {
            return;
        }
        let Some(t) = self.track_now() else { return };
        let now = match self.rack {
            Rack::Master => String::new(),
            _ => t.name.clone(),
        };
        if self.soloed.as_ref() != Some(&now) {
            self.solo_only(Some(&now).filter(|n| !n.is_empty()), None);
            self.soloed = Some(now);
        }
    }

    /// Solos a track, and lets go of the others; of `of` alone, when that is given.
    fn solo_only(&mut self, track: Option<&String>, of: Option<&str>) {
        let Some(s) = &mut self.session else { return };
        let mut new = false;
        let all = s.project.tracks.iter_mut().chain([&mut s.project.master]);
        for t in all.filter(|t| of.is_none_or(|of| of == t.name)) {
            let solo = track == Some(&t.name);
            new |= t.solo != solo;
            t.solo = solo;
        }
        if new {
            self.changed();
        }
    }

    /// Only a track records.
    fn not_master(&self, track: Option<&str>) -> Result<(), String> {
        self.lane(track).map(drop)
    }

    /// A command about effects, for the list at a place.
    fn effects(&mut self, command: &Command, at: &(Rack, usize)) -> Option<Result<(), String>> {
        let (of, i) = at;
        let key = match command {
            Command::Knob { number, key, .. } => format!("{at:?} {number} {key}"),
            _ => String::new(),
        };
        if !rack::about(command) {
            return None;
        }
        let done = self.change(&key, |s| {
            let chain = s.project.chain(of, *i).context(text::NO_CLIP)?;
            if let Some(Err(e)) = rack::change(command, chain) {
                bail!(e);
            }
            s.own_effect_files()
        });
        if done.is_ok()
            && let Some(whose) = self.named(at)
        {
            // Each window stays with its effect, wherever that is now.
            self.windows.retain_mut(|f| {
                if f.whose != whose {
                    return true;
                }
                f.number = match (command, f.number) {
                    (Command::MoveEffect { number, to }, n) if n == *number => *to,
                    (Command::MoveEffect { number, to }, n) if n > *number && n <= *to => n - 1,
                    (Command::MoveEffect { number, to }, n) if n < *number && n >= *to => n + 1,
                    (Command::RemoveEffect { number }, n) if n == *number => return false,
                    (Command::RemoveEffect { number }, n) if n > *number => n - 1,
                    (_, n) => n,
                };
                true
            });
        }
        Some(done)
    }

    // ---- the microphone ----------------------------------------------------------

    pub fn open_mic(&mut self) {
        self.open_mic_as(false);
    }

    /// `soon`: for what it hears to be heard at once.
    fn open_mic_as(&mut self, soon: bool) {
        // It heard the old one.
        self.monitor = None;
        self.rest.clear();
        self.unseen();
        // The old one is closed first: some cards open only once.
        self.mic = Err(String::new());
        if cfg!(test) {
            return;
        }
        self.mic = Input::open(self.prefs.mic.as_deref(), soon).map_err(said);
    }

    /// The Player is in front: nothing plays here, and the microphone's light
    /// goes off.
    pub fn rest(&mut self) {
        self.resting = true;
        self.run = None;
        self.stop();
        self.monitor = None;
        self.mic = Err(String::new());
    }

    /// In front again.
    pub fn wake(&mut self) {
        self.resting = false;
        if self.session.is_some() && self.mic.is_err() {
            self.open_mic();
        }
    }

    /// The track whose input is heard at once.
    pub fn monitored(&self) -> Option<&str> {
        self.monitor.as_ref().map(|m| m.0.as_str())
    }

    /// Lets what a track records from be heard at once, through its effects,
    /// or no longer. One track at a time. The microphone is opened anew for it,
    /// so not while it records.
    fn monitor(&mut self, on: bool, track: Option<&str>) -> Result<(), String> {
        let i = self.lane(track)?;
        let t = self.project().and_then(|p| p.tracks.get(i));
        let t = t.ok_or(text::NOTHING_OPEN)?.clone();
        if !on && self.monitored() != Some(t.name.as_str()) {
            return Ok(());
        }
        if !self.idle() {
            return Err(text::NOT_NOW.into());
        }
        if !on {
            self.open_mic();
            return Ok(());
        }
        if !t.holds() {
            return Err(nothing_on(&t));
        }
        // The old one lets go of the microphone first.
        self.monitor = None;
        if !self.mic.as_ref().is_ok_and(|m| m.soon) {
            self.open_mic_as(true);
        }
        let mic = self.mic.as_ref().map_err(Clone::clone)?;
        let from = t.inputs().or_else(|| self.usual_inputs(t.stereo));
        let from: Vec<usize> = from.map_or(vec![0], |all| all.iter().map(|n| n - 1).collect());
        let s = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
        let wire = Wire::new(Way::of(&s.project, s.folder(), i));
        let through = wire.through(mic.sample_rate);
        let out = Monitor::open(self.prefs.speakers.as_deref(), mic, &from, through);
        let out = out.map_err(said)?;
        out.set_gain(self.gain());
        self.monitor = Some((t.name, wire, out));
        self.told[1] = 0;
        Ok(())
    }

    /// How late what is played is heard, in milliseconds: the input, Auriscope, the
    /// output. Only while a track's input is heard at once.
    pub fn latency(&self) -> Option<[f64; 3]> {
        let ((.., out), mic) = (self.monitor.as_ref()?, self.mic.as_ref().ok()?);
        let l = out.latency(mic);
        Some([l.input, l.own, l.output].map(|s| s * 1000.0))
    }

    /// Of the mix as it plays, and of what is heard at once.
    pub fn loads(&self) -> [Option<&Load>; 2] {
        let live = self.monitor.as_ref().map(|m| &m.2.load);
        [self.desk.as_ref().map(|d| &d.load), live]
    }

    /// What each track takes of the time now, the heaviest first; the master too.
    pub fn heaviest(&self) -> Vec<(String, f64)> {
        let now = self.loads()[0].and_then(Load::now);
        let (Some(p), Some(now)) = (self.project(), now) else {
            return Vec::new();
        };
        let names = p.tracks.iter().map(|t| (t.name.clone(), !t.folder));
        let names: Vec<_> = names.chain([(MASTER.to_owned(), true)]).collect();
        // A track was just added, or is gone: in a moment they agree.
        if names.len() != now.parts.len() {
            return Vec::new();
        }
        let all = names.into_iter().zip(now.parts);
        let all = all.filter(|((_, sounds), _)| *sounds);
        let mut all: Vec<_> = all.map(|((name, _), load)| (name, load)).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all
    }

    /// Writes down where the sound broke. `true`: it did.
    fn watch_sound(&mut self) -> bool {
        let engine = self.engine.as_ref();
        let now = [
            engine.map(|e| e.shared.underruns.load(Ordering::Relaxed)),
            self.monitor.as_ref().map(|m| m.2.drops()),
        ];
        let mut broke = false;
        for (live, now) in [false, true].into_iter().zip(now) {
            let told = &mut self.told[usize::from(live)];
            let Some(now) = now.filter(|n| n > told) else {
                continue;
            };
            *told = now;
            // One hiccup is heard at more than one place.
            let last = &mut self.broke[usize::from(live)];
            if last.is_some_and(|t| t.elapsed() < HICCUP) {
                continue;
            }
            *last = Some(Instant::now());
            broke = true;
            let track = match live {
                true => self.monitored().map(str::to_owned),
                false => self.heaviest().into_iter().next().map(|t| t.0),
            };
            if self.dropouts.len() == DROPOUTS {
                self.dropouts.remove(0);
            }
            let at = self.head;
            self.dropouts.push(Dropout { at, live, track });
        }
        broke
    }

    fn load_report(&self) -> LoadReport {
        let percent = |v: f64| (v * 1000.0).round() / 10.0;
        let [playing, live] = self.loads().map(|l| {
            let now = l.and_then(Load::now)?;
            Some([now.mean, now.most].map(percent))
        });
        let tracks = self.heaviest().into_iter();
        LoadReport {
            playing,
            live,
            latency_ms: self
                .latency()
                .map(|l| l.map(|ms| (ms * 10.0).round() / 10.0)),
            tracks: tracks.map(|(name, v)| (name, percent(v))).collect(),
            dropouts: self.dropouts.clone(),
        }
    }

    /// The project changed: what is heard at once goes through it as it is now.
    fn rewire(&mut self) {
        let Some((name, wire, _)) = &self.monitor else {
            return;
        };
        let track = self.session.as_ref().and_then(|s| {
            let i = s.project.track(name)?;
            Some(Way::of(&s.project, s.folder(), i))
        });
        match track {
            Some(way) => wire.put(way),
            // The track is gone, or has another name.
            None if self.idle() => self.open_mic(),
            None => self.monitor = None,
        }
    }

    fn set_tempo(&mut self, how: impl FnOnce(&mut Project) -> Result<()>) -> Result<(), String> {
        self.change("tempo", |s| how(&mut s.project))?;
        self.tell_loop();
        Ok(())
    }

    fn new_rate(&mut self, hz: u32) -> Result<(), String> {
        // The same limits as in a project.
        Project::new().set_rate(hz).map_err(said)?;
        self.prefs.rate = hz;
        self.prefs.save();
        Ok(())
    }

    /// Takes in what the microphone heard since the last time.
    fn listen(&mut self) {
        let Ok(mic) = &mut self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let taking = matches!(self.phase, Phase::Recording { .. } | Phase::Testing(_));
        if !taking {
            self.buffer.clear();
        }
        let before = self.buffer.len();
        mic.drain(&mut self.buffer);
        let new = &self.buffer[before..];
        let peak = new.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        if taking {
            self.rest.extend_from_slice(new);
        }
        let step = ((f64::from(rate) * BIN_SECS) as usize * channels).max(1);
        let whole = self.rest.len() - self.rest.len() % step;
        self.live_of.resize(channels, Vec::new());
        for heard in self.rest[..whole].chunks(step) {
            self.live.push(edges(heard.iter()));
            for (c, of) in self.live_of.iter_mut().enumerate() {
                of.push(edges(heard.iter().skip(c).step_by(channels)));
            }
        }
        self.rest.drain(..whole);
        self.level = peak.max(self.level * 0.88);
        // While the others play: which moment of them the first sample was
        // said to. What is heard left the program a little before, and what
        // was said gets here a little after.
        if let (
            Phase::Recording {
                along: Some(first), ..
            },
            Some(e),
            Some(s),
        ) = (&mut self.phase, &self.engine, &self.session)
            && e.is_playing()
        {
            let taken = (self.buffer.len() / channels.max(1)) as f64 / f64::from(rate);
            let heard = e.playhead() as f64 / self::rate(s) - e.shared.late_secs() - self.lead;
            first.push(heard - mic.late_secs() - taken);
        }
        if mic.failed() {
            // What was said so far is kept.
            if self.recording() {
                self.finish();
            }
            self.phase = Phase::Idle;
            self.mic = Err(text::MIC_GONE.into());
        }
    }

    /// Where a recording asked for now goes.
    fn room_for(&self, again: bool) -> Option<Room> {
        let project = self.project()?;
        // One that waits for it under the playhead is meant, chosen or not.
        let waits = |m: &usize| project.clip_of(*m).is_none();
        let mark = self
            .mark
            .or_else(|| self.marker_here(self.head).filter(waits));
        if let Some((mark, m)) = mark.and_then(|i| Some((i, project.markers.get(i)?))) {
            let of = project.clip_of(mark);
            if of.is_none() || m.is_line() || again {
                return Some(Room {
                    marker: Some(mark),
                    of,
                    lane: project.track(&m.track).unwrap_or(0),
                    at: of.map_or(m.start, |c| project.clips[c].start),
                    long: m.end - m.start,
                });
            }
        }
        // At the playhead, on the armed tracks; over a clip of one, after it.
        let armed = self.armed();
        let mut at = self.head.max(0.0);
        // On the grid one begins where another ends.
        let ends = |at: f64, end: f64| match self.snaps() {
            Some(_) => at > end - 1e-3,
            None => at > end,
        };
        let there =
            |c: &&Clip, at: f64| armed.contains(&c.lane) && at >= c.start() && !ends(at, c.end());
        while let Some(c) = self.clips.iter().find(|c| there(c, at)) {
            at = match self.snaps() {
                Some(tempo) => tempo.after(c.end()).max(tempo.next(at)),
                None => c.end() + GAP,
            };
        }
        Some(Room {
            marker: None,
            of: None,
            lane: *armed.first()?,
            at,
            long: 2.0,
        })
    }

    /// The tracks that are armed.
    pub fn armed(&self) -> Vec<usize> {
        let tracks = self.project().map_or(&[][..], |p| &p.tracks);
        let armed = |(_, t): &(usize, &Track)| t.armed && t.holds();
        let all = tracks.iter().enumerate().filter(armed);
        all.map(|(i, _)| i).collect()
    }

    /// The tracks a recording there goes on: a marker's own, or the armed ones.
    fn lanes(&self, room: &Room) -> Vec<usize> {
        match room.marker {
            Some(_) => vec![room.lane],
            None => self.armed(),
        }
    }

    fn arm(&mut self, on: bool, track: Option<&str>) -> Result<(), String> {
        let lane = self.lane(track)?;
        let of = self.project().map(|p| &p.tracks[lane]);
        if let Some(t) = of.filter(|t| !t.holds()) {
            return Err(nothing_on(t));
        }
        self.on_track("arm", track, |t| t.armed = on)
    }

    /// Nothing of what is being said is shown.
    fn unseen(&mut self) {
        self.live.clear();
        self.live_of.clear();
    }

    fn record(&mut self, again: bool) -> Result<(), String> {
        match &self.phase {
            Phase::Recording { .. } => return Err(text::RECORDING_NOW.into()),
            Phase::Testing(_) => return Ok(()),
            Phase::Idle => {}
        }
        self.project().ok_or(text::NOTHING_OPEN)?;
        let room = self.room_for(again).ok_or(text::ARM_FIRST)?;
        let lanes = self.lanes(&room);
        let tracks = |s: &Self| -> Vec<Track> {
            let all = s.project().map_or(&[][..], |p| &p.tracks);
            lanes.iter().filter_map(|l| all.get(*l).cloned()).collect()
        };
        if let Some(t) = tracks(self).iter().find(|t| !t.holds()) {
            return Err(nothing_on(t));
        }
        if self.mic.is_err() {
            self.open_mic();
        }
        if let Err(e) = &self.mic {
            let e = format!("{}: {e}", text::NO_MIC);
            self.error = Some(e.clone());
            return Err(e);
        }
        let has = self.mic.as_ref().map_or(0, |m| m.channels);
        for t in tracks(self) {
            if let Some(all) = t.inputs().filter(|all| all.iter().any(|n| *n > has)) {
                return Err(text::no_such_input(&t.name, &all, has));
            }
        }
        self.stop();
        self.error = None;
        self.selection = None;
        self.room = Some(room);
        self.with = lanes.into_iter().filter(|l| *l != room.lane).collect();
        self.begin();
        Ok(())
    }

    fn begin(&mut self) {
        let along = self.others_play();
        self.listen();
        self.buffer.clear();
        self.unseen();
        self.rest.clear();
        let track = self.room.and_then(|r| self.project()?.tracks.get(r.lane));
        let session = self.session.as_ref();
        let name = track.and_then(|t| Some(session?.recording_name(&t.name)));
        self.phase = Phase::Recording {
            since: Instant::now(),
            name: name.unwrap_or_default(),
            along: along.then(Vec::new),
        };
        self.arrange();
        if let Some(r) = self.room {
            self.head = r.at;
            let before = 0.3f64.max(self.lead);
            self.show((r.at - before).max(0.0), r.at + r.long + 0.3);
        }
    }

    /// Plays the other clips while one is recorded, and the metronome, when there
    /// is something to hear. Not with a script: there the next line would be heard.
    fn others_play(&mut self) -> bool {
        if self.run.is_some() {
            return false;
        }
        let (Some(room), Some(project)) = (self.room, self.project()) else {
            return false;
        };
        let mut others = project.clone();
        if let Some(of) = room.of {
            others.clips[of].mute = true;
        }
        let on = audible(&others);
        let later =
            |c: &Clip| c.end() > room.at && !others.clips[c.of].mute && on.contains(&c.lane);
        let any = self.clips.iter().any(later);
        if !any || project.ripple || !self.prefs.hear_others {
            if !self.metronome {
                return false;
            }
            others.clips.iter_mut().for_each(|c| c.mute = true);
        }
        if self.metronome {
            self.lead = f64::from(self.prefs.count_in) * others.tempo.bar();
        }
        self.put(&others, room.at + LONGEST.as_secs_f64());
        if let Err(e) = self.ready_engine() {
            self.error = Some(said(e));
            self.lead = 0.0;
            return false;
        }
        let rate = self.session.as_ref().map_or(RATE, rate);
        if let Some(e) = &self.engine {
            e.shared.set_loop(None);
            // Everything is later by the count: there is where it begins.
            e.seek((room.at * rate) as u64);
            e.play();
        }
        true
    }

    /// What a track records from when nothing is chosen in it, from 1; none for the
    /// one the voice is in.
    pub fn usual_inputs(&self, stereo: bool) -> Option<Vec<usize>> {
        let channels = self.mic.as_ref().map_or(0, |m| m.channels);
        usual(self.prefs.channel, stereo, channels)
    }

    /// These inputs, or the one the voice is in.
    /// What the microphone heard, and its rate; nothing is left of it here.
    fn heard(&mut self) -> Option<(Inputs, u32)> {
        let mic = self.mic.as_ref().ok()?;
        let heard = Inputs {
            all: std::mem::take(&mut self.buffer),
            channels: mic.channels,
        };
        Some((heard, mic.sample_rate))
    }

    fn finish(&mut self) {
        let was = std::mem::replace(&mut self.phase, Phase::Idle);
        let Phase::Recording { along, .. } = was else {
            return;
        };
        if let Some(e) = &self.engine {
            e.pause();
        }
        // They are heard with this one again.
        self.stir = true;
        let first = along.and_then(|mut all| {
            // Each was reckoned between two blocks of sound: the middle one is
            // the nearest.
            all.sort_by(f64::total_cmp);
            all.get(all.len() / 2).copied()
        });
        let with = std::mem::take(&mut self.with);
        let lead = std::mem::take(&mut self.lead);
        let (Some(room), Some((heard, rate))) = (self.room.take(), self.heard()) else {
            return;
        };
        let long = heard.all.len() as f64 / (heard.channels.max(1) as f64 * f64::from(rate));
        if lead > 0.0 && first.is_some_and(|first| first + long <= room.at) {
            // It was still counting in.
            self.unseen();
            self.head = room.at;
            self.arrange();
            return;
        }
        let lanes = std::iter::once(room.lane).chain(with);
        let takes = lanes.filter_map(|lane| {
            let t = self.project()?.tracks.get(lane)?;
            let from = t.inputs().or_else(|| self.usual_inputs(t.stereo));
            Some((lane, heard.of(from)))
        });
        let takes = takes.collect();
        if let Err(e) = self.takes_in(room, takes, rate, first) {
            self.error = Some(e);
        }
    }

    /// New takes, all of them, one on each of the tracks: the first on the
    /// room's. `first`: where their first sample goes, when it was said to
    /// other tracks.
    fn takes_in(
        &mut self,
        room: Room,
        takes: Vec<(usize, Vec<Vec<f32>>)>,
        hz: u32,
        first: Option<f64>,
    ) -> Result<(), String> {
        self.unseen();
        let made = self.change("", |s| {
            let mut made = Vec::new();
            for (n, (lane, samples)) in takes.iter().enumerate() {
                let track = s.project.tracks[*lane].name.clone();
                let of = match room.of.filter(|_| n == 0) {
                    Some(of) => of,
                    None => s.record(&track, room.at),
                };
                s.add_take(of, samples, hz)?;
                let c = &mut s.project.clips[of];
                let take = c.chosen_mut().context(text::NO_RECORDING)?;
                let file = take.file.clone();
                if let Some(first) = first {
                    // What was heard before it was to begin is cut away.
                    let early = (room.at - first).max(0.0);
                    if early > 0.0 && early < take.secs {
                        take.pieces = Edit::span(early, take.secs, 0.0).pieces;
                    }
                    c.start = first + early;
                }
                let (name, p) = (c.name.clone(), &mut s.project);
                let there = p.span(of).unwrap_or_default();
                match room.marker.filter(|_| n == 0) {
                    Some(m) => p.fit_marker(m, of),
                    None => drop(p.add_marker(&name, &track, there)?),
                }
                made.push((of, file));
            }
            Ok(made)
        })?;
        let first = made.first().map(|m| m.0);
        for ((_, file), (_, samples)) in made.into_iter().zip(takes) {
            self.sounds.insert(file, Sound::new(sound(samples, hz)));
        }
        let Some(of) = first else { return Ok(()) };
        self.choose(of, 0);
        if let Some((a, b)) = self.clip().map(|c| (c.start(), c.end())) {
            self.head = if self.prefs.stop_returns { a } else { b };
            self.show((a - 0.2).max(0.0), b + 0.2);
        }
        Ok(())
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
        if let Some(e) = &self.engine {
            e.shared.set_gain(gain);
        }
        if let Some((.., out)) = &self.monitor {
            out.set_gain(gain);
        }
    }

    /// The playhead goes back to where it started, or stays.
    fn halt(&mut self) {
        if let Some(p) = self.playing.take()
            && self.prefs.stop_returns
        {
            self.head = p.back;
        }
    }

    /// Silence.
    pub fn stop(&mut self) {
        self.wanted = None;
        self.halt();
        if let Some(e) = &self.engine {
            e.pause();
        }
        self.test = None;
        // The others are heard again.
        self.stir |= self.alone.take().is_some();
    }

    /// Makes ready the clips that changed, and gives the mixer what there is.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.stir = false;
        self.rewire();
        let Some(s) = &self.session else { return };
        let dry = self.dry;
        // One of the references, by itself.
        let own = s.project.clips.len();
        let refers = self.alone.is_some_and(|a| a >= own);
        let mut project = match refers {
            true => s.project.with_references(),
            false => s.project.clone(),
        };
        let clips = &project.clips;
        self.made.retain(|k, _| clips.iter().any(|c| c.name == k.0));
        // They are large, and quickly played again.
        let voices: HashSet<_> = (0..clips.len())
            .filter_map(|i| Voice::of(&project, i))
            .collect();
        let failed = |v: &HashMap<_, Option<_>>| v.values().filter(|s| s.is_none()).count();
        let had = failed(&self.voices);
        self.voices.retain(|v, _| voices.contains(v));
        if failed(&self.voices) < had {
            self.error = None;
        }
        let mut missing = Vec::new();
        let mut mute = Vec::new();
        for (i, c) in clips.iter().enumerate() {
            let key = (c.name.clone(), dry);
            let Some(recipe) = Recipe::of(&project, s.folder(), i, dry) else {
                self.made.remove(&key);
                continue;
            };
            let there = self.made.get(&key).is_some_and(|m| m.0 == recipe);
            if there || self.making.contains(&key) {
                continue;
            }
            if let Some(voice) = &recipe.voice {
                match self.voices.get(voice) {
                    Some(Some(sound)) => missing.push((key, recipe, sound.audio.clone())),
                    Some(None) => drop(self.made.remove(&key)),
                    None => mute.push((voice.clone(), recipe.file.clone())),
                }
            } else if let Some(sound) = self.sounds.get(&recipe.file) {
                missing.push((key, recipe, sound.audio.clone()));
            }
        }
        let home = s.folder().to_path_buf();
        if !self.recording() {
            if let Some(alone) = self.alone {
                let track = project.clips.get(alone).map(|c| c.track.clone());
                for (i, c) in project.clips.iter_mut().enumerate() {
                    c.mute = i != alone;
                }
                for t in &mut project.tracks {
                    let other = t.holds() && Some(&t.name) != track.as_ref();
                    (t.solo, t.mute) = (false, other);
                }
                let m = &mut project.master;
                (m.solo, m.mute) = (false, false);
            }
            self.put(&project, self.total + LONGEST.as_secs_f64());
        }
        for (voice, file) in mute {
            let score = self.sounds.get(&file).and_then(|s| s.score.clone());
            self.voice(voice, home.clone(), score, cx);
        }
        let opened = self.opened;
        for (key, recipe, audio) in missing {
            self.making.insert(key.clone());
            let work = cx.background_spawn(async move {
                let made = recipe.make(&audio.channels, audio.sample_rate());
                (recipe, made)
            });
            cx.spawn(async move |this, cx| {
                let (recipe, made) = work.await;
                this.update(cx, |this, cx| {
                    this.making.remove(&key);
                    if this.opened != opened {
                        return;
                    }
                    // Silent, until it is changed: the message says why.
                    let made = made.unwrap_or_else(|e| {
                        this.error = Some(format!("{}: {e:#}", key.0));
                        Vec::new()
                    });
                    this.made.insert(key, (recipe, Arc::new(made)));
                    // It may have changed again meanwhile.
                    this.stir = true;
                    if this.making.is_empty() {
                        this.refresh(cx);
                        this.start_wanted();
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Has an instrument play some notes.
    fn voice(&mut self, voice: Voice, home: PathBuf, score: Option<Score>, cx: &mut Context<Self>) {
        if !self.voicing.insert(voice.clone()) {
            return;
        }
        let opened = self.opened;
        let work = cx.background_spawn(async move {
            let made = played(&voice, &home, score);
            (voice, made)
        });
        cx.spawn(async move |this, cx| {
            let (voice, made) = work.await;
            this.update(cx, |this, cx| {
                if this.opened != opened {
                    return;
                }
                this.voicing.remove(&voice);
                let made = made.map_err(|e| this.error = Some(said(e))).ok();
                this.voices.insert(voice, made);
                this.arrange();
                this.refresh(cx);
                this.start_wanted();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What is to be heard from now on; the metronome, until a time.
    fn put(&mut self, project: &Project, until: f64) {
        let clips = &project.clips;
        let ready = |i: usize| {
            let key = (clips[i].name.clone(), self.dry);
            self.made.get(&key).map(|m| m.1.clone())
        };
        let home = self.session.as_ref().map_or(Path::new(""), |s| s.folder());
        let mut program = Program::new(project, home, ready, &Heard::all(self.dry));
        if self.clicks() {
            program = program.with_click(&project.tempo, until).later(self.lead);
        }
        // What plays goes at one rate: with another it starts anew.
        let other = |d: &Desk| d.rate() != program.rate();
        if self.desk.as_ref().is_some_and(other) {
            self.halt();
            (self.desk, self.engine) = (None, None);
        }
        match &self.desk {
            Some(d) => d.put(program),
            None => self.desk = Some(Desk::new(program)),
        }
    }

    fn ready_engine(&mut self) -> Result<()> {
        if let (None, Some(desk)) = (&self.engine, &self.desk) {
            let desk = desk.clone();
            self.engine = Some(Engine::live(self.prefs.speakers.as_deref(), move || {
                desk.source()
            })?);
            self.told[0] = 0;
        }
        if let Some(e) = &self.engine {
            e.shared.set_gain(self.gain());
        }
        Ok(())
    }

    fn play(
        &mut self,
        from: f64,
        part: Option<(f64, f64)>,
        dry: bool,
        alone: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let nothing = alone.is_none() || self.references.is_empty();
        if self.clips.is_empty() && nothing && !self.metronome {
            return Err(text::NO_RECORDING.into());
        }
        self.stop();
        (self.dry, self.alone) = (dry, alone);
        self.refresh(cx);
        self.wanted = Some(Playing {
            back: from,
            part,
            before: None,
        });
        self.start_wanted();
        Ok(())
    }

    fn start_wanted(&mut self) {
        if !self.making.is_empty() || !self.voicing.is_empty() || !self.idle() {
            return;
        }
        let Some(mut p) = self.wanted.take() else {
            return;
        };
        if let Err(e) = self.ready_engine() {
            self.error = Some(said(e));
            return;
        }
        let rate = self.session.as_ref().map_or(RATE, rate);
        let frame = |t: f64| (t * rate).max(0.0) as u64;
        let around = self.around(p.part).map(self.frames());
        if let Some(e) = &self.engine {
            e.shared.set_loop(around);
            e.seek(frame(p.back));
            if p.back < 0.0 {
                p.before = Some(Instant::now());
            } else {
                e.play();
            }
        }
        self.head = p.back;
        self.levels.clear();
        self.playing = Some(p);
    }

    // ---- the loop ----------------------------------------------------------------------

    pub fn looping(&self) -> bool {
        self.loop_now().is_some_and(|l| l.on)
    }

    pub fn loop_now(&self) -> Option<Loop> {
        self.project()?.around
    }

    /// What is played again and again: the loop, or a clip when it is played by itself.
    /// A reference of the script recorder is heard once.
    fn around(&self, part: Option<(f64, f64)>) -> Option<(f64, f64)> {
        let on = self.loop_now().filter(|l| l.on && self.run.is_none())?;
        let own = part.filter(|_| self.alone.is_some());
        Some(own.unwrap_or((on.from, on.to)))
    }

    /// A part of the time, as the engine counts it.
    fn frames(&self) -> impl Fn((f64, f64)) -> (u64, u64) + use<> {
        let rate = self.session.as_ref().map_or(RATE, rate);
        move |(a, b)| ((a * rate) as u64, (b * rate) as u64)
    }

    /// Where the loop goes when it is asked for: the selection or the clip that was
    /// chosen, else it stays. The first time, around everything.
    fn loop_to(&self) -> Option<(f64, f64)> {
        let was = self.loop_now().map(|l| (l.from, l.to));
        let clip = || self.clip().map(|c| (c.start().max(0.0), c.end()));
        let part = || self.project()?.section(self.section?);
        let chosen = self.selection.or_else(part).or_else(clip);
        let chosen = chosen.filter(|_| self.picked || was.is_none());
        chosen.or(was).or_else(|| {
            let p = self.project()?;
            let end = match p.end() {
                end if end <= 0.0 => p.tempo.bar() * 4.0,
                end => self.bars().map_or(end, |tempo| tempo.whole_bars(end)),
            };
            Some((0.0, end))
        })
    }

    /// What its button does: on, off, or to something else that was chosen.
    pub fn loop_next(&self) -> bool {
        let now = self.loop_now().filter(|l| l.on);
        let same = |l: Loop| {
            let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
            self.loop_to()
                .is_none_or(|to| near(to.0, l.from) && near(to.1, l.to))
        };
        !now.is_some_and(same)
    }

    fn switch_loop(&mut self, on: bool) {
        let to = match on {
            true => self.loop_to(),
            false => self.loop_now().map(|l| (l.from, l.to)),
        };
        if let Some((from, to)) = to {
            self.set_loop(from, to, on);
        }
    }

    /// What is playing goes on, and around it from now on. Undo leaves it as it is.
    pub fn set_loop(&mut self, a: f64, b: f64, on: bool) {
        let (from, to) = (a.min(b).max(0.0), a.max(b));
        let Some(s) = &mut self.session else { return };
        if to - from <= SHORTEST {
            return;
        }
        s.project.around = Some(Loop { from, to, on });
        (self.dirty, self.picked) = (Some(Instant::now()), false);
        self.tell_loop();
    }

    fn tell_loop(&self) {
        if let (Some(p), Some(e)) = (&self.playing, &self.engine) {
            e.shared.set_loop(self.around(p.part).map(self.frames()));
        }
    }

    // ---- the script recorder ----------------------------------------------------------

    /// From the chosen line, or from the first that waits.
    fn start_run(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.recording() || self.run.is_some() {
            return Err(text::RECORDING_NOW.into());
        }
        let lines = self.lines();
        if self.mark.is_none_or(|m| !lines.contains(&m)) {
            let project = self.project().ok_or(text::NOTHING_OPEN)?;
            let waits = |i: &&usize| project.clip_of(**i).is_none();
            let first = lines.iter().find(waits).or(lines.first());
            let first = *first.ok_or(text::NO_LINE)?;
            self.go(first);
        }
        self.stop();
        self.error = None;
        self.hear_reference(cx);
        Ok(())
    }

    /// Ends it. What is being said is kept.
    fn leave_run(&mut self) {
        if self.run.take().is_none() {
            return;
        }
        if self.recording() {
            self.listen();
            self.finish();
            self.trim_line();
        }
        self.stop();
    }

    /// Without what comes before and after the voice. The file has it all.
    fn trim_line(&mut self) {
        if self.error.is_none() {
            self.edit(|e, c| *e = c.sound.measure.cut()).ok();
        }
    }

    fn hear_reference(&mut self, cx: &mut Context<Self>) {
        self.run = Some(Run::at(Step::Reference));
        let of = self.project().zip(self.mark);
        let of = of.and_then(|(p, m)| p.reference(m));
        let of = of.filter(|_| self.prefs.script.reference);
        // One that is not there is not waited for.
        let heard = of.is_some_and(|of| self.play_clip(Some(&of), false, cx).is_ok());
        if !heard {
            self.count_in();
        }
    }

    fn count_in(&mut self) {
        let Flow { count, beep, .. } = self.prefs.script;
        if count == 0 {
            return self.record_line();
        }
        let beeps = beep.then(|| -> Result<Engine> {
            let to = self.prefs.speakers.as_deref();
            let e = Engine::new(sound(vec![flow::count(count)], flow::HZ), to)?;
            e.shared.set_gain(self.gain());
            e.play();
            Ok(e)
        });
        match beeps.transpose() {
            Ok(beeps) => self.run = Some(Run::counting(count, beeps)),
            Err(e) => self.fail_run(said(e)),
        }
    }

    fn record_line(&mut self) {
        self.run = Some(Run::at(Step::Record));
        if let Err(e) = self.record(true) {
            self.fail_run(e);
        }
    }

    fn fail_run(&mut self, e: String) {
        self.error = Some(e);
        self.run = None;
    }

    /// The line is said: the next, or it is over.
    fn line_said(&mut self) {
        self.trim_line();
        let next = self.project().zip(self.mark).and_then(|(p, now)| {
            let has = |l| p.clip_of(l).is_some();
            flow::next(&self.lines(), now, has)
        });
        let on = self.error.is_none() && self.mic.is_ok() && self.prefs.script.next;
        self.run = None;
        if let Some(next) = next.filter(|_| on) {
            self.go(next);
            self.run = Some(Run::at(Step::Rest));
        }
    }

    /// What comes next, when it is time.
    fn run_on(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        match run.step {
            Step::Rest if run.since.elapsed() >= flow::REST => self.hear_reference(cx),
            Step::Reference if !self.is_playing() => self.count_in(),
            Step::Count if run.counted_down() => self.record_line(),
            Step::Record if !self.recording() => self.line_said(),
            Step::Record if self.prefs.script.silence && flow::has_said(&self.live, BIN_SECS) => {
                self.finish();
                self.line_said();
            }
            _ => {}
        }
    }

    /// The loop, the selection, or everything from the playhead on.
    fn play_on(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let end = match self.metronome {
            true => f64::INFINITY,
            false => self.project().map_or(0.0, Project::end),
        };
        let around = self.loop_now().filter(|l| l.on && self.run.is_none());
        let (from, part) = match (around, self.selection) {
            // From before it one gets into it.
            (Some(l), _) if self.head < l.to - 0.01 => (self.head, None),
            (Some(l), _) => (l.from, None),
            (None, Some((a, b))) => (a, Some((a, b))),
            (None, None) if self.head < end - 0.01 => (self.head, None),
            (None, None) => (0.0, None),
        };
        self.play(from, part, false, None, cx)
    }

    /// A clip by itself, whatever is muted; from the playhead when it is the
    /// chosen one and the playhead is on it.
    fn play_clip(
        &mut self,
        which: Option<&str>,
        dry: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let named = match which {
            Some(name) => {
                let of = self.project().and_then(|p| {
                    let refers = self.references.iter();
                    let mut refers = refers.map(|(m, c)| (p.reference(*m), c.of));
                    let is = |n: &Option<String>| {
                        n.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(name))
                    };
                    let own = p.clip(name);
                    own.or_else(|| refers.find(|r| is(&r.0)).map(|r| r.1))
                });
                Some(of.ok_or_else(|| format!("no clip is called “{name}”"))?)
            }
            None => None,
        };
        let of = named.or(self.cur);
        let refers = self.references.iter().map(|r| &r.1);
        let clip = self.clips.iter().chain(refers).find(|c| Some(c.of) == of);
        let clip = clip.ok_or(text::NO_RECORDING)?;
        let (a, b) = (clip.start(), clip.end());
        let on = named.is_none() && self.head >= a && self.head < b - 0.01;
        let from = if on { self.head } else { a };
        self.play(from, Some((a, b)), dry, of, cx)
    }

    /// The playhead follows what is heard, and goes back when it is over.
    fn follow(&mut self) {
        let (Some(e), Some(s)) = (&self.engine, &self.session) else {
            return;
        };
        let (l, r) = e.shared.take_out_peak();
        for (m, now) in self.meter.iter_mut().zip([l, r]) {
            *m = now.max(*m * 0.88);
        }
        // What is heard now, not what is mixed: that is ahead.
        let at = e.playhead();
        let heard = match (&self.desk, e.is_playing()) {
            (Some(d), true) => d.levels(at.saturating_sub(u64::from(d.rate()) / 30), at + 1),
            _ => Vec::new(),
        };
        self.levels
            .resize_with(s.project.tracks.len() + 1, Level::default);
        for (i, l) in self.levels.iter_mut().enumerate() {
            l.raise(heard.get(i).copied().unwrap_or_default());
        }
        let Some(p) = &mut self.playing else { return };
        if let Some(since) = p.before {
            let t = p.back + since.elapsed().as_secs_f64();
            if t < 0.0 {
                self.head = t;
                return;
            }
            p.before = None;
            e.play();
        }
        let t = e.playhead() as f64 / rate(s);
        let looping = s.project.around.is_some_and(|l| l.on) && self.run.is_none();
        let over = p.part.is_some_and(|(_, b)| t >= b) && !looping;
        if !e.is_playing() || over {
            self.stop();
        } else {
            self.head = t;
            if t > self.total - 0.5 {
                self.arrange();
            }
            let (a, b) = (self.view.start / RATE, self.view.end / RATE);
            if t > b || t < a {
                self.along((t - a) * RATE);
            }
        }
    }

    // ---- time ------------------------------------------------------------------------

    /// Something is heard or recorded: every frame counts.
    pub fn moving(&self) -> bool {
        !self.idle()
            || self.run.is_some()
            || self.is_playing()
            || self.meter.iter().any(|m| *m > 0.001)
            || self.levels.iter().any(Level::moves)
    }

    /// How loud a track is; none, the master, the last of them.
    pub fn level_of(&self, track: Option<usize>) -> Level {
        let of = track.or_else(|| Some(self.project()?.tracks.len()));
        let level = of.and_then(|i| self.levels.get(i));
        level.copied().unwrap_or_default()
    }

    /// How loud what is in the rack is; what goes in while it is recorded.
    pub fn loud(&self) -> Level {
        let mut l = self.level_of(match self.rack {
            Rack::Master => None,
            _ => Some(self.track),
        });
        if !self.idle() && self.rack == Rack::Track {
            l.raise([self.level; 2]);
        }
        l
    }

    /// What goes on by itself. `true`: something moves, and wants to be drawn.
    pub fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        if self.session.is_none() {
            return false;
        }
        let level = self.level;
        self.settle_windows();
        if self.settle_fronts() {
            cx.notify();
        }
        self.listen();
        match &self.phase {
            Phase::Recording { since, .. } => {
                if since.elapsed() > LONGEST {
                    self.finish();
                } else {
                    self.arrange();
                    if let Some(r) = self.room {
                        self.head = r.at + self.live_secs();
                        if self.head * RATE > self.view.end - self.view.len() * 0.05 {
                            let by = self.view.len() * 0.3;
                            self.along(by);
                        }
                    }
                }
            }
            Phase::Testing(since) if since.elapsed() > TEST => {
                self.phase = Phase::Idle;
                self.unseen();
                self.rest.clear();
                let from = self.usual_inputs(false);
                if let Some((samples, rate)) = self
                    .heard()
                    .map(|(h, rate)| (h.of(from), rate))
                    .filter(|h| !h.0[0].is_empty())
                {
                    let made = Engine::new(sound(samples, rate), self.prefs.speakers.as_deref());
                    if let Ok(e) = made.map_err(|e| self.error = Some(said(e))) {
                        e.shared.set_gain(self.gain());
                        e.play();
                        self.test = Some(e);
                    }
                }
            }
            _ => {}
        }
        self.solo_follows();
        self.follow();
        let broke = self.watch_sound();
        self.run_on(cx);
        if self.stir {
            self.refresh(cx);
        }
        self.write_down(cx);
        self.watch(cx);
        let old = self.said.as_ref().is_some_and(|s| s.1.elapsed() > SAID);
        if old {
            self.said = None;
        }
        let exporting = self.exporting.as_ref().is_some_and(|e| e.made.is_none());
        // The numbers go on while something is heard at once.
        let shown = self.monitor.is_some() && self.counted.elapsed() > COUNT;
        if shown {
            self.counted = Instant::now();
        }
        old || broke || shown || exporting || self.moving() || (level - self.level).abs() > 0.002
    }

    /// A moment after the last change, it is on disk.
    fn write_down(&mut self, cx: &mut Context<Self>) {
        if self.recording() || self.dirty.is_none_or(|t| t.elapsed() < SETTLED) {
            return;
        }
        match self.save() {
            Ok(()) if self.backed.elapsed() > BACKUP => self.back_up(text::WHILE_WORKING),
            Ok(()) => {}
            // Theirs is taken, and ours is one Undo away.
            Err(e) if e.is::<Changed>() && self.trouble.is_none() => {
                self.dirty = None;
                self.reload(cx);
            }
            // Theirs does not work: ours waits until it does.
            Err(e) if e.is::<Changed>() => self.dirty = Some(Instant::now()),
            Err(e) => {
                self.dirty = Some(Instant::now());
                self.error = Some(said(e));
            }
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(file) = self.session.as_ref().map(|s| s.file.clone()) {
            self.load(file, false, cx);
        }
    }

    /// The spreadsheet, or the project, was saved by somebody: it is read
    /// again.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watched.elapsed() < WATCH || !self.idle() || self.dirty.is_some() {
            return;
        }
        self.watched = Instant::now();
        let Some(now) = self.session.as_ref().and_then(stamp) else {
            return;
        };
        if self.stamp.as_ref() != Some(&now) {
            self.stamp = Some(now);
            self.reload(cx);
        }
    }

    // ---- how wide the window is ----------------------------------------------------------

    /// Going from wide to narrow, or back, the inspector is as is usual there.
    pub fn fit_in(&mut self, wide: f32) {
        let tight = wide < TIGHT;
        if tight != self.tight {
            (self.tight, self.inspector) = (tight, None);
        }
    }

    pub fn tight(&self) -> bool {
        self.tight
    }

    pub fn inspects(&self) -> bool {
        self.inspector.unwrap_or(!self.tight)
    }

    // ---- a track is carried to another place -------------------------------------------

    pub fn sliding(&self) -> bool {
        self.slide.as_ref().is_some_and(|s| s.done().is_some())
    }

    /// From where they are seen now the lanes go to where they are to be.
    fn slide_on(&mut self, over: Option<String>) {
        let lanes = lanes(self, self.space.get());
        let Some(p) = self.project() else { return };
        let names = p.tracks.iter().map(|t| &*t.name).chain([MASTER]);
        let from = names.enumerate().map(|(i, n)| (n.to_owned(), lanes.top(i)));
        self.slide = Some(Slide {
            from: from.collect(),
            over,
            since: Instant::now(),
        });
    }

    /// `down`: where the pointer is, from the top of what is seen of the lanes.
    pub fn carry(&mut self, lane: usize, down: f32) {
        let all = resting(self, self.space.get());
        if lane > all.len() {
            return;
        }
        let low = (all.end() - all.high(lane)).max(0.0);
        let top = (down - self.grab + self.scroll).clamp(0.0, low);
        let to = all.goes(lane, top);
        let was = self.carrying.map_or(all.listed(lane), |c| c.to);
        if to != was {
            self.slide_on(None);
        }
        self.carrying = Some(Carrying { lane, to, top });
    }

    /// It goes to its place from where it is held; what was carried.
    pub fn let_go(&mut self) -> Option<Carrying> {
        let c = self.carrying?;
        let name = self.project()?.tracks.get(c.lane);
        let name = name.map_or(MASTER, |t| &t.name).to_owned();
        self.slide_on(Some(name));
        self.carrying.take()
    }

    // ---- how tall the tracks are -------------------------------------------------------

    /// What is in the rack is done as it plays: nothing there has the whole sound.
    pub fn flows(&self) -> bool {
        match self.rack {
            Rack::Master => true,
            Rack::Track => self.track_now().is_some_and(|t| t.group),
            Rack::Clip => false,
        }
    }

    /// Another track is chosen: it is the one whose effects are seen.
    pub fn off_master(&mut self) {
        if self.rack == Rack::Master {
            self.rack = Rack::Track;
        }
    }

    /// Asks for each track, and for the master after the last, with how tall it is now, what it is to be: `None`
    /// leaves it, `Some(None)` is as at first. Not a change of the sound: Undo
    /// leaves it as it is.
    pub fn set_heights(&mut self, how: impl Fn(usize, f32) -> Option<Option<f32>>) {
        let space = self.space.get();
        let was = lanes(self, space);
        let Some(s) = &mut self.session else { return };
        let all = s.project.tracks.iter_mut().chain([&mut s.project.master]);
        for (i, t) in all.enumerate() {
            // One in a folder that is closed is not tall at all.
            let seen = was.high(i) > 0.0;
            if let Some(to) = how(i, was.high(i)).filter(|_| seen) {
                t.height = to.map(|h| h.round().clamp(HEIGHT.0, HEIGHT.1));
            }
        }
        self.dirty = Some(Instant::now());
        self.scroll = self.scroll.clamp(0.0, lanes(self, space).over());
    }

    /// The chosen track takes the room, and the others are low; once more, and
    /// all are as at first.
    fn track_alone(&mut self) {
        let track = self.track;
        let low = |s: &Self| {
            let all = s.project().into_iter();
            let all = all.flat_map(|p| p.tracks.iter().chain([&p.master]));
            let others = all.enumerate().filter(|(i, _)| *i != track);
            others.map(|(_, t)| t.height).all(|h| h == Some(LOW))
        };
        if low(self) && self.track_now().is_some_and(|t| t.height.is_some()) {
            return self.set_heights(|_, _| Some(None));
        }
        let lanes = lanes(self, self.space.get());
        let tall = lanes.rest(LOW * lanes.len() as f32);
        self.set_heights(|i, _| Some(Some(if i == track { tall } else { LOW })));
    }

    // ---- export ------------------------------------------------------------------------

    fn export_options(&mut self, words: &[String]) -> Result<(), String> {
        // Not a change of the sound: Undo leaves it as it is.
        let s = self.session.as_mut().ok_or(text::NOTHING_OPEN)?;
        let with = s.project.export.clone().with(words, &s.project);
        s.project.export = with.map_err(said)?;
        self.dirty = Some(Instant::now());
        Ok(())
    }

    fn export(&mut self, words: &[String], cx: &mut Context<Self>) -> Result<(), String> {
        if self.exporting.as_ref().is_some_and(|e| e.made.is_none()) {
            return Err(text::EXPORTING_NOW.into());
        }
        self.export_options(words)?;
        let s = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
        let (folder, name) = (s.folder().to_path_buf(), s.name());
        let (project, opened) = (s.project.clone(), self.opened);
        let progress = Arc::new(Progress::default());
        self.exporting = Some(Exporting {
            progress: progress.clone(),
            made: None,
        });
        let work = cx.background_spawn(async move {
            export::run(&folder, &name, &project, &project.export, &progress)
        });
        cx.spawn(async move |this, cx| {
            let made = work.await.map_err(said);
            this.update(cx, |this, cx| {
                if this.opened != opened {
                    return;
                }
                match &made {
                    Ok(files) => this.say(text::exported(files.len())),
                    Err(e) if !this.export_open => this.error = Some(e.clone()),
                    Err(_) => {}
                }
                if let Some(e) = &mut this.exporting {
                    e.made = Some(made);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        Ok(())
    }

    /// Where the exported files go.
    pub fn export_folder(&self) -> Option<PathBuf> {
        let s = self.session.as_ref()?;
        Some(s.folder().join(&s.project.export.folder))
    }

    pub fn export_state(&self) -> Option<ExportState> {
        let e = self.exporting.as_ref()?;
        let made = e.made.as_ref();
        Some(ExportState {
            running: made.is_none(),
            done: e.progress.done.load(Ordering::Relaxed),
            of: e.progress.of.load(Ordering::Relaxed),
            files: made
                .and_then(|m| m.as_ref().ok())
                .cloned()
                .unwrap_or_default(),
            error: made.and_then(|m| m.as_ref().err()).cloned(),
        })
    }

    // ---- commands ----------------------------------------------------------------------

    pub fn run(&mut self, command: Command, cx: &mut Context<Self>) -> Result<(), String> {
        let done = self.do_it(command, cx);
        self.solo_follows();
        self.settle_windows();
        if self.stir {
            self.refresh(cx);
        }
        cx.notify();
        done
    }

    fn do_it(&mut self, command: Command, cx: &mut Context<Self>) -> Result<(), String> {
        use Command::*;
        let free = matches!(
            command,
            Open { .. }
                | NewProject { .. }
                | SampleRate { .. }
                | Close
                | State
                | self::Command::Gain { .. }
                | Mic { .. }
                | MicChannel { .. }
                | HearOthers { .. }
                | SoloSelected { .. }
                | CountIn { .. }
                | Speakers { .. }
                | SpeakersTest
                | ProjectsFolder { .. }
                | InstrumentsFolder { .. }
                | NewRate { .. }
                | LookForNewer { .. }
                | ScriptOption { .. }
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
                | self::Command::Gain { .. }
                | self::Command::View { .. }
                | Zoom { .. }
                | Fit
                | TrackHeight { .. }
                | TracksTaller { .. }
                | TrackAlone
                | self::Command::Inspector { .. }
        );
        if matches!(command, ScriptPanel { on: false }) {
            self.leave_run();
        }
        let flows = matches!(command, ScriptRecord { .. } | ScriptOption { .. });
        if self.recording() && !calm && !flows {
            return Err(text::RECORDING_NOW.into());
        }
        // Whoever does something else has stopped it.
        let ends = matches!(command, Toggle | Pause | Record { .. } | Escape);
        if self.run.is_some() && !self.recording() && !flows && (ends || !calm) {
            self.leave_run();
            if ends {
                return Ok(());
            }
        }
        let (command, at) = match command {
            Of { whose, command } => {
                let at = self.place(&whose).ok_or(text::NO_CLIP)?;
                (*command, at)
            }
            command => (command, self.here()),
        };
        if let Some(done) = self.effects(&command, &at) {
            return done;
        }
        let cur = self.cur;
        match command {
            Open { path } if !path.is_file() => {
                return Err(format!("{} is not there", path.display()));
            }
            Open { path } => self.open(path, cx),
            NewProject { name, rate } => self.new_project(name, rate, cx)?,
            SampleRate { hz } if self.session.is_none() => self.new_rate(hz)?,
            NewRate { hz } => self.new_rate(hz)?,
            ProjectsFolder { path } => {
                self.prefs.folder = path;
                self.prefs.save();
            }
            LookForNewer { on } => {
                self.prefs.look_for_newer = on;
                self.prefs.save();
            }
            Speakers { name } => {
                self.stop();
                self.prefs.speakers = name.filter(|n| !n.is_empty());
                self.prefs.save();
                (self.engine, self.error) = (None, None);
                self.ready_engine().map_err(said)?;
            }
            SpeakersTest => {
                self.stop();
                let to = self.prefs.speakers.as_deref();
                let e = Engine::new(sound(beeps(), flow::HZ), to).map_err(said)?;
                e.play();
                self.test = Some(e);
            }
            SampleRate { hz } => {
                self.stop();
                self.change("", |s| s.project.set_rate(hz))?;
            }
            Close => self.close(),
            Save => self.save().map_err(said)?,
            TakeLines { yes: true } => self.take_lines()?,
            TakeLines { yes: false } => self.incoming = None,
            ExportScript { to } => {
                let session = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
                let to = session.write_script(to.as_deref()).map_err(said)?;
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                self.say(text::script_written(&name));
                self.written = Some(to);
            }
            Import { path, track, at } => self.import(&path, track.as_deref(), at)?,

            self::Command::Track { which } => match self.whose(Some(&which))? {
                None => self.rack = self::Rack::Master,
                Some(i) => {
                    if i != self.track {
                        // What is chosen of another is not of this one.
                        self.track = i;
                        self.choose_here();
                    }
                    self.off_master();
                }
            },
            AddTrack { name, stereo } => {
                let now = self.track;
                self.track = self.change("", |s| {
                    let name = name.unwrap_or_else(|| s.project.free_track_name(text::TRACK));
                    let new = s.project.add_track(&name)?;
                    s.project.tracks[new].stereo = stereo;
                    // Where the chosen one is.
                    let p = &mut s.project;
                    let folder = p.tracks.get(now).is_some_and(|t| t.folder);
                    let folder = if folder { Some(now) } else { p.folder_of(now) };
                    p.put_in(new, folder)
                })?;
                self.rack = self::Rack::Track;
            }
            AddGroup { name, of } => {
                let of = of.map(|t| self.lane(Some(&t))).transpose()?;
                let new = self.change("", |s| {
                    let p = &mut s.project;
                    let name = name.unwrap_or_else(|| p.free_track_name(text::GROUP));
                    let new = p.add_group(&name)?;
                    if let Some(t) = of {
                        // Between it and where it went.
                        let was = p.tracks[t].output.clone();
                        p.tracks[new].output = was;
                        p.route(t, &name)?;
                    }
                    Ok(new)
                })?;
                if of.is_none() {
                    self.track = new;
                    self.rack = self::Rack::Track;
                    self.choose_here();
                }
            }
            AddFolder { name, of } => {
                let of = of.map(|t| self.lane(Some(&t))).transpose()?;
                self.slide_on(None);
                self.track = self.change("", |s| {
                    let p = &mut s.project;
                    let name = name.unwrap_or_else(|| p.free_track_name(text::FOLDER));
                    let new = p.add_folder(&name)?;
                    if let Some(of) = of {
                        // Where that one was.
                        let own = p.tracks[of].name.clone();
                        let place = p.listed().iter().position(|i| *i == of);
                        let around = p.folder_of(of).map(|f| p.tracks[f].name.clone());
                        let new = p.move_track(new, place.unwrap_or(0))?;
                        p.tracks[new].inside = around.unwrap_or_default();
                        if let Some(of) = p.track(&own) {
                            p.put_in(of, Some(new))?;
                        }
                    }
                    p.track(&name).context(text::NOTHING_OPEN)
                })?;
                self.rack = self::Rack::Track;
                self.arrange();
            }
            ToFolder { folder, track } => {
                let of = self.lane(track.as_deref())?;
                let to = folder.map(|f| self.lane(Some(&f))).transpose()?;
                let own = self.track_now().map(|t| t.name.clone());
                self.slide_on(None);
                self.change("", |s| s.project.put_in(of, to))?;
                let now = own.and_then(|name| self.project()?.track(&name));
                self.track = now.unwrap_or(self.track);
                self.arrange();
            }
            Fold { on, track } => {
                let of = self.lane(track.as_deref())?;
                self.slide_on(None);
                // As with the height: Undo leaves it as it is.
                if let Some(s) = &mut self.session {
                    s.project.tracks[of].closed = on && s.project.tracks[of].folder;
                }
                self.dirty = Some(Instant::now());
                self.scroll = self.scroll.clamp(0.0, lanes(self, self.space.get()).over());
            }
            Output { to, track } => {
                let of = self.lane(track.as_deref())?;
                self.change("", |s| s.project.route(of, &to))?;
            }
            Instrument {
                name,
                track,
                preset,
            } => {
                let of = self.lane(track.as_deref())?;
                let folder = self.prefs.instruments();
                let new = name.map(|n| instrument::find(&folder, &n));
                let new = new.transpose().map_err(said)?;
                let preset = new.as_ref().zip(preset);
                let preset = preset.map(|(i, name)| instrument::preset(&folder, &i.plugin, &name));
                let preset = preset.transpose().map_err(said)?;
                // One that could not play is asked again.
                self.voices.retain(|_, v| v.is_some());
                self.change("", |s| {
                    let p = &mut s.project;
                    if !p.tracks[of].holds() {
                        bail!("{}", nothing_on(&p.tracks[of]));
                    }
                    let own = |c: &Sheet| c.track == p.tracks[of].name && !c.is_midi();
                    // Instruments have two channels, unless there are recordings here.
                    p.tracks[of].stereo |= new.is_some() && !p.clips.iter().any(own);
                    p.tracks[of].instrument = new;
                    match &preset {
                        Some((name, file)) => s.set_instrument(of, file, Some(name)),
                        None => Ok(()),
                    }
                })?;
            }
            InstrumentOn { on, track } => self.instrument_on(on, track.as_deref())?,
            InstrumentPreset { name, track } => {
                let of = self.lane(track.as_deref())?;
                let t = &self.project().ok_or(text::NOTHING_OPEN)?.tracks[of];
                let plugin = t.instrument.as_ref().ok_or(text::NO_INSTRUMENT)?;
                let track = t.name.clone();
                let path = PathBuf::from(&name);
                let (name, file) = match path.is_absolute() {
                    true => {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        (name.into_owned(), path)
                    }
                    false => instrument::preset(&self.prefs.instruments(), &plugin.plugin, &name)
                        .map_err(said)?,
                };
                self.last = None;
                self.set_instrument(&track, &file, Some(&name))?;
            }
            ShowInstrument { on, track } => {
                let of = self.lane(track.as_deref())?;
                let s = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
                let track = s.project.tracks[of].name.clone();
                match on {
                    true => {
                        let fronts = &mut self.fronts;
                        fronts
                            .show(&s.project, s.folder(), &self.prefs, &track)
                            .map_err(said)?;
                    }
                    false => self.fronts.hide(&track),
                }
            }
            InstrumentsFolder { path } => {
                self.prefs.instruments = path;
                self.prefs.save();
            }
            WriteNotes { notes, long, new } => {
                let p = self.project().ok_or(text::NOTHING_OPEN)?;
                let bar = p.tempo.bar_quarters();
                let score = Score::parse(&notes, long, bar).map_err(said)?;
                let clip = match new {
                    true => None,
                    false => Some(self.clip().ok_or(text::NO_CLIP)?.of),
                };
                if clip.is_some_and(|c| !p.clips[c].is_midi()) {
                    return Err(text::NO_NOTES.into());
                }
                let track = self.track_now().ok_or(text::NO_TRACK)?.name.clone();
                let at = self.head.max(0.0);
                let of = self.change("", |s| s.write_notes(clip, &track, at, &score))?;
                self.need_sounds();
                self.arrange();
                self.choose(of, 0);
            }
            RenameTrack { name } => {
                let at = (self::Rack::Track, self.track);
                let was = self.named(&at);
                self.change("", |s| s.project.rename_track(at.1, &name))?;
                if let (Some(was), Some(now)) = (was, self.named(&at)) {
                    self.windows_go(&was, &now);
                    if let (Whose::Track(was), Whose::Track(now)) = (&was, &now) {
                        self.fronts.rename(was, now);
                    }
                }
            }
            TrackInput { number, track } => {
                self.not_master(track.as_deref())?;
                let t = &self.project().ok_or(text::NOTHING_OPEN)?.tracks;
                let t = &t[self.lane(track.as_deref())?];
                if !t.holds() {
                    return Err(nothing_on(t));
                }
                if number == Some(0) {
                    return Err(text::INPUTS_FROM_ONE.into());
                }
                self.on_track("input", track.as_deref(), |t| t.input = number)?;
            }
            TrackStereo { on, track } => {
                self.on_track("stereo", track.as_deref(), |t| t.stereo = on)?;
            }
            ShowReferences { on, track } => {
                let of = self.lane(track.as_deref())?;
                // As with the height: Undo leaves it as it is.
                if let Some(s) = &mut self.session {
                    s.project.tracks[of].references_folded = !on;
                }
                self.dirty = Some(Instant::now());
            }
            RemoveTrack => {
                let track = self.track;
                self.back_up(text::BEFORE_REMOVING);
                self.change("", |s| s.project.remove_track(track))?;
            }
            MoveTrack { to } => {
                let master = self.rack == self::Rack::Master;
                let many = self.project().map_or(0, |p| p.tracks.len());
                let track = if master { many } else { self.track };
                let own = self.track_now().map(|t| t.name.clone());
                // By the menu it is seen to go there too.
                if !self.sliding() {
                    self.slide_on(None);
                }
                self.change("", |s| {
                    let to = to.checked_sub(1).context(text::PLACES_FROM_ONE)?;
                    s.project.move_track(track, to)
                })?;
                // The chosen one is still the same, wherever it is now.
                let now = own.and_then(|name| self.project()?.track(&name));
                self.track = now.unwrap_or(self.track);
                self.arrange();
            }
            Fader { db, track } => {
                let db = db.clamp(VOLUME.0, VOLUME.1);
                self.on_track("fader", track.as_deref(), |t| t.volume_db = db)?;
            }
            self::Command::Pan { to, track } => {
                let to = to.clamp(-1.0, 1.0);
                self.on_track("pan", track.as_deref(), |t| t.pan = to)?;
            }
            MuteTrack { on, track } => {
                self.on_track("mute", track.as_deref(), |t| t.mute = on)?;
            }
            Solo { on, track } => {
                self.on_track("solo", track.as_deref(), |t| t.solo = on)?;
            }
            TrackEffects { on, track } => {
                self.on_track("effects", track.as_deref(), |t| t.effects_on = on)?;
            }
            self::Command::Monitor { on, track } => self.monitor(on, track.as_deref())?,
            Arm { on, track } => self.arm(on, track.as_deref())?,
            TrackHeight { to, track, all } => {
                let which = self.whose(track.as_deref().filter(|_| !all))?;
                let master = self.project().map_or(0, |p| p.tracks.len());
                let which = which.unwrap_or(master);
                self.set_heights(|i, _| (all || i == which).then_some(to));
            }

            TracksTaller { by } => self.set_heights(|_, h| Some(Some(h * by.max(0.01)))),
            TrackAlone => self.track_alone(),
            TrackColour { colour, track } => {
                self.on_track("colour", track.as_deref(), |t| t.colour = hex(colour))?;
            }
            self::Command::Rack { of } => self.rack = of,
            ShowEffect { number: None } => self.windows.iter_mut().for_each(|f| f.shown = false),
            ShowEffect {
                number: Some(number),
            } => {
                let whose = self.named(&at).ok_or(text::NO_CLIP)?;
                self.show_window(whose, number)?;
            }
            HideEffect { number } => {
                let whose = self.named(&at);
                let mut all = self.windows.iter_mut();
                let is = |f: &&mut Floating| f.number == number && Some(&f.whose) == whose.as_ref();
                if let Some(f) = all.find(is) {
                    f.shown = false;
                }
            }
            ImportPreset { path } => {
                let name = effects::bring(&path).map_err(said)?;
                self.say(text::preset_added(&name));
            }
            SavePreset { name } => {
                // The project names its files from its folder; the preset takes them with it.
                let home = self.session.as_ref().map(|s| s.folder().to_path_buf());
                let home = home.unwrap_or_default();
                let effects = self.racked().map_or(&[][..], |r| r.1);
                let effects = effects.iter().map(|e| e.at_home(&home)).collect();
                let (name, again) = effects::keep(&name, effects).map_err(said)?;
                self.say(text::preset_saved(&name, again));
            }

            ScriptRecord { on: true } => {
                self.start_run(cx)?;
                self.script_open = true;
            }
            ScriptRecord { on: false } => self.leave_run(),
            ScriptOption { what } => {
                use crate::control::ScriptOption::*;
                let f = &mut self.prefs.script;
                match what {
                    Reference(on) => f.reference = on,
                    Count(n) => f.count = n.min(flow::COUNTS[flow::COUNTS.len() - 1]),
                    Beep(on) => f.beep = on,
                    Silence(on) => f.silence = on,
                    Next(on) => f.next = on,
                }
                self.prefs.save();
            }
            Escape if self.run.is_some() => self.leave_run(),
            Record { again } => self.record(again)?,
            Toggle | Pause if self.recording() => {
                self.listen();
                self.finish();
            }
            Toggle | PlayClip { which: None } | PlayDry if self.is_playing() => self.stop(),
            Pause => self.stop(),
            Toggle | Play => self.play_on(cx)?,
            PlayClip { which } => self.play_clip(which.as_deref(), false, cx)?,
            PlayDry => self.play_clip(None, true, cx)?,
            Escape if self.incoming.is_some() => self.incoming = None,
            Escape if self.load_open => self.load_open = false,
            Escape if self.history_open => self.history_open = false,
            Escape if self.export_open => self.export_open = false,
            Escape => {
                self.selection = None;
                if !self.recording() {
                    self.stop();
                    self.arrange();
                }
            }
            CountIn { bars } => {
                self.prefs.count_in = bars;
                self.prefs.save();
            }
            Metronome { on } => {
                self.metronome = on;
                self.stir = true;
            }
            Bpm { bpm } => self.set_tempo(|p| p.set_bpm(bpm))?,
            Signature { of } => self.set_tempo(|p| {
                p.tempo.signature = of;
                Ok(())
            })?,
            Ruler { to } => {
                if let Some(s) = &mut self.session {
                    s.project.tempo.ruler = to;
                }
                self.dirty = Some(Instant::now());
            }
            Grid { to } => {
                // As with the height of a track: Undo leaves it as it is.
                if let Some(s) = &mut self.session {
                    s.project.tempo.grid = to;
                }
                self.dirty = Some(Instant::now());
                self.arrange();
            }
            SoloSelected { on } => {
                self.prefs.solo_selected = on;
                self.prefs.save();
                if let Some(was) = self.soloed.take().filter(|_| !on) {
                    self.solo_only(None, Some(&was));
                }
            }
            HearOthers { on } => {
                self.prefs.hear_others = on;
                self.prefs.save();
            }
            self::Command::Clip { which } => {
                let project = self.project().ok_or(text::NOTHING_OPEN)?;
                let of = project.clips.len();
                let clip = match which.as_str() {
                    "next" => cur.map_or(0, |c| (c + 1).min(of.saturating_sub(1))),
                    "previous" => cur.map_or(0, |c| c.saturating_sub(1)),
                    name => project
                        .clip(name)
                        .or_else(|| name.parse::<usize>().ok()?.checked_sub(1))
                        .filter(|i| *i < of)
                        .ok_or_else(|| format!("no clip is called “{name}”"))?,
                };
                self.go_clip(clip);
            }
            self::Command::Marker { which } => {
                let lines = self.lines();
                let project = self.project().ok_or(text::NOTHING_OPEN)?;
                let last = project.markers.len().checked_sub(1);
                let last = last.ok_or(text::NO_MARKER)?;
                let marker = match which.as_str() {
                    "next" => {
                        let after = |i: &&usize| self.mark.is_none_or(|m| **i > m);
                        let next = lines.iter().find(after).or(lines.last());
                        *next.ok_or(text::NO_MARKER)?
                    }
                    "previous" => {
                        let before = |i: &&usize| self.mark.is_some_and(|m| **i < m);
                        let next = lines.iter().rev().find(before).or(lines.first());
                        *next.ok_or(text::NO_MARKER)?
                    }
                    // Of the chosen track, before those of the others.
                    name => project
                        .marker_on(&project.tracks[self.track].name, name)
                        .or_else(|| project.marker(name))
                        .or_else(|| name.parse::<usize>().ok()?.checked_sub(1))
                        .filter(|i| *i <= last)
                        .ok_or_else(|| format!("no marker is called “{name}”"))?,
                };
                self.go(marker);
            }
            self::Command::Section { which } => {
                let p = self.project().ok_or(text::NOTHING_OPEN)?;
                // The one the playhead is in.
                let here = p.sections.partition_point(|s| s.start <= self.head + 1e-3);
                let of = match which.as_str() {
                    "next" => Some(here),
                    "previous" => here.checked_sub(2).or((here > 0).then_some(0)),
                    name => p
                        .section_called(name)
                        .or_else(|| name.parse::<usize>().ok()?.checked_sub(1)),
                };
                if let Some(of) = of.filter(|i| *i < p.sections.len()) {
                    self.go_section(of);
                } else if !matches!(which.as_str(), "next" | "previous") {
                    return Err(format!("no section is called “{which}”"));
                }
            }
            AddSection { name, at } => {
                let here = self.selection.map_or(self.on_line(self.head), |s| s.0);
                let at = at.unwrap_or(here);
                let new = self.change("", |s| s.project.add_section(name.as_deref(), at))?;
                self.section = Some(new);
            }
            RenameSection { name } => self
                .change_section(|p, i| p.rename_section(i, &name))?
                .map_err(said)?,
            MoveSection { to } => self.change_section(|p, i| p.move_section(i, to))?,
            RemoveSection => {
                self.change_section(|p, i| drop(p.sections.remove(i)))?;
                self.section = None;
            }
            AddMarker { name } => self.add_marker(name)?,
            RenameMarker { name } => {
                let mark = self.mark.ok_or(text::NO_MARKER)?;
                let name = name.trim().replace(' ', "_");
                self.change("", |s| s.project.rename_marker(mark, &name))?;
            }
            PlaceMarker { from, to, carry } => {
                let mark = self.mark.ok_or(text::NO_MARKER)?;
                self.place_marker("", mark, (from, to), carry, None)?;
            }
            MoveMarker { track } => {
                let mark = self.mark.ok_or(text::NO_MARKER)?;
                let to = self.lane(Some(&track))?;
                let m = self.marker().ok_or(text::NO_MARKER)?;
                let there = (m.start, m.end);
                self.place_marker("", mark, there, true, Some(to))?;
            }
            Line { line, what } => {
                let named = line.map(|l| {
                    let found = self.project().and_then(|p| p.marker(&l));
                    found.ok_or_else(|| format!("no marker is called “{l}”"))
                });
                let of = named.transpose()?.or(self.mark).ok_or(text::NO_MARKER)?;
                self.change("", |s| {
                    let m = &mut s.project.markers[of];
                    match what {
                        Said::Text(t) => m.text = t,
                        Said::Direction(d) => m.direction = d,
                        Said::Seconds(a, b) => (m.min_secs, m.max_secs) = (a, b),
                    }
                    Ok(())
                })?;
            }
            RemoveMarker => {
                self.remove_marker()?;
            }
            self::Command::Take { number } => {
                if self.sheet().is_none() {
                    return Err(text::NO_CLIP.into());
                }
                self.show_take(number)?;
            }
            Mic { name } => {
                self.prefs.mic = name.filter(|n| !n.is_empty());
                self.prefs.save();
                self.open_mic();
                if let Err(e) = &self.mic {
                    return Err(e.clone());
                }
                // Heard only while something is open to record into.
                if self.session.is_none() || self.resting {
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
            self::Command::Tool { name } => self.tool = name,
            Snap { on } => self.snap = on,
            Ripple { on } => self.change("ripple", |s| {
                s.project.ripple = on;
                Ok(())
            })?,
            ScriptOf { track } => {
                let project = self.project().ok_or(text::NOTHING_OPEN)?;
                let of = match track {
                    Some(name) => {
                        let i = project.track(&name).ok_or(text::NO_TRACK)?;
                        Some(project.tracks[i].name.clone())
                    }
                    None => None,
                };
                self.script_of = of;
                // What is said next is one of them: the first that waits.
                let lines = self.lines();
                if self.mark.is_none_or(|m| !lines.contains(&m)) {
                    let project = self.project().ok_or(text::NOTHING_OPEN)?;
                    let waits = |i: &&usize| project.clip_of(**i).is_none();
                    let first = lines.iter().find(waits).or(lines.first()).copied();
                    if let Some(first) = first {
                        self.go(first);
                    }
                }
            }
            self::Command::Inspector { on } => self.inspector = Some(on),
            ScriptPanel { on } => {
                self.script_open = on;
                self.raise = on.then_some(Beside::Script);
            }
            Undo => self.step(true)?,
            Redo => self.step(false)?,
            Split => self.split()?,
            Join => {
                let piece = self.piece;
                self.edit(|e, _| e.join(piece))?;
            }
            Cut => self.cut(true)?,
            Silence => self.cut(false)?,
            Crop => {
                let (a, b) = self.selection.ok_or(text::NO_SELECTION)?;
                self.edit(|e, c| e.keep(c.within(a), c.within(b)))?;
                self.selection = None;
            }
            Pauses => self.pauses()?,
            Trim => self.edit(|e, c| *e = c.sound.measure.cut())?,
            Whole => self.edit(|e, c| {
                *e = Edit::span(0.0, c.sound.audio.info.duration_secs(), 0.0);
            })?,
            Volume { db } => {
                let piece = self.piece;
                let clip = self.clip().ok_or(text::NO_RECORDING)?.clone();
                let mut edit = clip.edit.clone();
                if let Some(p) = edit.pieces.get_mut(piece) {
                    p.gain_db = db.clamp(MIN_GAIN, MAX_GAIN);
                }
                self.put_edit(&format!("volume {} {piece}", clip.of), &clip, &edit)?;
            }
            MoveClip { at, track } => {
                let lane = match track {
                    None => None,
                    Some(t) => Some(self.lane(Some(&t))?),
                };
                self.move_clip("", cur.ok_or(text::NO_CLIP)?, at, lane)?;
            }
            MuteClip { on } => self.on_clip(|c| c.mute = on)?,
            Copy { cut } => self.copy(cut)?,
            Paste => self.paste()?,
            Duplicate => {
                let clip = self.clip().ok_or(text::NO_RECORDING)?;
                let (cur, after) = (clip.of, self.repeat(clip.end() - clip.start()));
                let new = self.change("", |s| Ok(s.project.duplicate(cur, after)))?;
                self.choose(new, 0);
            }
            Arrange => self.change("", |s| {
                s.project.arrange();
                Ok(())
            })?,
            Rename { name } => {
                let cur = cur.ok_or(text::NO_CLIP)?;
                let name = name.trim().replace(' ', "_");
                let was = self.named(&(self::Rack::Clip, cur));
                self.change("", |s| s.project.rename_clip(cur, &name))?;
                if let Some(was) = was {
                    self.windows_go(&was, &Whose::Clip(name));
                }
            }
            RemoveClip => self.remove()?,
            ExportPanel { on } => self.export_open = on,
            LoadPanel { on } => self.load_open = on && self.session.is_some(),
            ClearDropouts => self.dropouts.clear(),
            HistoryPanel { on } => self.history_open = on && self.session.is_some(),
            SaveVersion { note } => self.save_version(&note)?,
            GoBack { name } => self.go_back(&name)?,
            ExportOptions { words } => self.export_options(&words)?,
            Export { words } => self.export(&words, cx)?,
            StopExport => {
                if let Some(e) = &self.exporting {
                    e.progress.stop.store(true, Ordering::Relaxed);
                }
            }

            Seek { at } => self.seek(at),
            Nudge { by } => self.seek(self.head + by),
            Select { from, to } => self.select(from, to),
            Unselect => self.selection = None,
            self::Command::Loop { on } => self.switch_loop(on),
            LoopRange { from, to } => {
                if to - from.max(0.0) <= SHORTEST {
                    return Err("the end is before the start".into());
                }
                self.set_loop(from, to, true);
            }
            self::Command::View { from, to } => {
                if to <= from {
                    return Err("the end is before the start".into());
                }
                self.look(from * RATE, (to - from) * RATE);
            }
            Zoom { by } => {
                let at = (self.head * RATE - self.view.start) / self.view.len();
                let at = if (0.0..=1.0).contains(&at) { at } else { 0.5 };
                self.zoom(by.max(0.001), at);
            }
            Fit => self.fit(),
            self::Command::Gain { db } => self.set_gain(db),
            State => {}
            _ => return Err(text::ONLY_PLAYER.into()),
        }
        Ok(())
    }

    fn on_clip(&mut self, how: impl FnOnce(&mut Sheet)) -> Result<(), String> {
        let cur = self.cur.ok_or(text::NO_CLIP)?;
        self.change("", |s| {
            how(s.project.clips.get_mut(cur).context(text::NO_CLIP)?);
            Ok(())
        })
    }

    /// Along the timeline, and to another track.
    pub fn move_clip(
        &mut self,
        key: &str,
        clip: usize,
        at: f64,
        lane: Option<usize>,
    ) -> Result<(), String> {
        self.change(key, |s| {
            let track = lane.map(|l| s.project.tracks[l].name.clone());
            let c = s.project.clips.get_mut(clip).context(text::NO_CLIP)?;
            if c.chosen().is_none() {
                bail!(text::NO_RECORDING);
            }
            c.start = at.max(0.0);
            c.track = track.unwrap_or(std::mem::take(&mut c.track));
            Ok(())
        })?;
        self.track = lane.unwrap_or(self.track);
        Ok(())
    }

    fn import(&mut self, path: &Path, track: Option<&str>, at: Option<f64>) -> Result<(), String> {
        if sheet::is_sheet(path) {
            let session = self.session.as_ref().ok_or(text::NOTHING_OPEN)?;
            self.incoming = Some(session.read_script(path).map_err(said)?);
            // Lines that are there are not changed without a word.
            let asks = self.incoming.iter().any(|i| !i.outcome.changed.is_empty());
            return if asks { Ok(()) } else { self.take_lines() };
        }
        let lane = self.lane(track)?;
        let at = at.unwrap_or(self.head).max(0.0);
        let new = self.change("", |s| {
            let track = s.project.tracks[lane].name.clone();
            s.import(path, &track, at)
        })?;
        self.need_sounds();
        self.arrange();
        self.choose(new, 0);
        let mono = self.track_now().filter(|t| !t.stereo);
        let two = self
            .clip()
            .is_some_and(|c| c.sound.audio.channels.len() > 1);
        if let Some(name) = mono.filter(|_| two).map(|t| t.name.clone()) {
            self.say(text::heard_as_one(&name));
        }
        Ok(())
    }

    fn take_lines(&mut self) -> Result<(), String> {
        let of = self.incoming.take().ok_or(text::NOTHING_TO_TAKE)?;
        self.back_up(text::BEFORE_LINES);
        let out = self.change("", |s| s.take_script(&of))?;
        self.need_sounds();
        self.arrange();
        self.say(text::lines_taken(&out));
        Ok(())
    }

    pub fn select(&mut self, a: f64, b: f64) {
        let (a, b) = (a.min(b).max(0.0), a.max(b).min(self.total));
        self.selection = (b - a > SHORTEST).then_some((a, b));
        (self.picked, self.section) = (true, None);
    }

    /// An instrument is playing: what is changed is heard when it is done. Or its window
    /// is not there yet.
    pub fn waits(&self) -> Option<&'static str> {
        if self.fronts.opens() {
            return Some(text::OPENING_INSTRUMENT);
        }
        (!self.voicing.is_empty()).then_some(text::PLAYING_NOTES)
    }

    pub fn state(&self) -> Option<StudioState> {
        let s = self.session.as_ref()?;
        let p = &s.project;
        let (markers, clips) = p.report();
        Some(StudioState {
            project: s.file.clone(),
            scripts: s.sheets(),
            incoming: self.incoming.as_ref().map(|i| i.outcome.clone()),
            script_written: self.written.clone(),
            history: self.kept.to_vec(),
            saved: self.dirty.is_none(),
            marker: self
                .mark
                .filter(|m| *m < p.markers.len())
                .map(|m| p.called(m)),
            marker_selected: self.marker_chosen(),
            clip: self.sheet().map(|c| c.name.clone()),
            track: self.track_now().map_or(String::new(), |t| t.name.clone()),
            rack: self.rack.clone(),
            script_window: self.script_open,
            inspector: self.inspects(),
            script_step: self.run.as_ref().map(|r| r.step.name()),
            script_options: self.prefs.script,
            script_of: self.whose_lines().map(str::to_owned),
            monitor: self.monitored().map(str::to_owned),
            load: self.load_report(),
            effect_windows: self
                .floating()
                .map(|f| Shown {
                    of: f.whose.clone(),
                    number: f.number,
                    kind: f.kind,
                })
                .collect(),
            phase: match self.phase {
                Phase::Idle if self.is_playing() => "playing",
                Phase::Idle => "idle",
                Phase::Recording { .. } => "recording",
                Phase::Testing(_) => "testing",
            },
            at: self.head,
            end: p.end(),
            selection: self.selection,
            view: (self.view.start / RATE, self.view.end / RATE),
            looping: self.looping(),
            loop_range: self.loop_now().map(|l| (l.from, l.to)),
            section: self.section.map(|i| p.sections[i].name.clone()),
            sections: (0..p.sections.len())
                .filter_map(|i| Some((p.sections[i].name.clone(), p.section(i)?)))
                .map(|(name, (a, b))| (name, a, b))
                .collect(),
            ripple: p.ripple,
            tempo: p.tempo,
            metronome: self.metronome,
            count_in: self.prefs.count_in,
            snap: self.snap,
            hear_others: self.prefs.hear_others,
            solo_selected: self.prefs.solo_selected,
            stop_returns: self.prefs.stop_returns,
            speakers: self.prefs.speakers.clone(),
            microphone: self.mic.as_ref().ok().map(|m| m.device_name.clone()),
            busy: self.busy.or(self.waits()).map(Into::into),
            instrument_windows: self.fronts.open(),
            notes: self.cur.and_then(|c| s.notes(c)).map(|n| n.to_string()),
            error: self.error.clone().or(self.trouble.clone()),
            master: p.master.clone(),
            master_at: p.master_at.unwrap_or(p.tracks.len()).min(p.tracks.len()),
            tracks: p.tracks.clone(),
            markers,
            clips,
            sample_rate: p.sample_rate,
            export_options: p.export.clone(),
            export: self.export_state(),
        })
    }
}

/// Frames in a second of what is heard.
fn rate(s: &Session) -> f64 {
    f64::from(s.project.sample_rate)
}

fn edges<'a>(c: impl Iterator<Item = &'a f32>) -> (f32, f32) {
    c.fold((0.0f32, 0.0f32), |(a, b), s| (a.min(*s), b.max(*s)))
}

/// When the project was saved.
fn stamp(session: &Session) -> Option<SystemTime> {
    std::fs::metadata(&session.file).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_records_from_the_usual_inputs() {
        // None: where the voice is.
        assert_eq!(usual(None, false, 2), None);
        assert_eq!(usual(Some(1), false, 2), Some(vec![2]));
        assert_eq!(usual(None, true, 2), Some(vec![1, 2]));
        assert_eq!(usual(Some(3), true, 4), Some(vec![3, 4]));
        // Another microphone, with fewer of them.
        assert_eq!(usual(Some(3), false, 2), None);
        assert_eq!(usual(None, true, 1), None);
        let track = Track {
            input: Some(2),
            stereo: true,
            ..Project::new().master
        };
        assert_eq!(track.inputs(), Some(vec![1, 2]));
    }

    const HZ: u32 = 48_000;

    impl Studio {
        /// One take, where a recording asked for now goes.
        fn take_in(
            &mut self,
            samples: Vec<Vec<f32>>,
            hz: u32,
            first: Option<f64>,
        ) -> Result<(), String> {
            let room = self.room.take().or_else(|| self.room_for(false)).unwrap();
            self.takes_in(room, vec![(room.lane, samples)], hz, first)
        }
    }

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
        let (session, sounds) = if sheet.is_empty() {
            let made = project::create(&dir, "Free", Start::Empty, None).unwrap();
            load(&made, &dir, 48_000).unwrap()
        } else {
            std::fs::write(&path, sheet).unwrap();
            load(&path, &dir, 48_000).unwrap()
        };
        (s.session, s.sounds) = (Some(session), sounds);
        s.arrange();
        if s.project().is_some_and(|p| !p.scripts.is_empty()) {
            s.go(0);
        }
        (dir, s)
    }

    #[test]
    fn lines_are_recorded_where_their_markers_are() {
        let (dir, mut s) = studio(
            "track",
            "File,Text,Min seconds,Max seconds\na,One,0.5,2\nb,Two,,\nc,Three,,\n",
        );
        assert!(s.clips.is_empty());
        assert_eq!(s.room.unwrap().long, 2.0, "room for the longest");
        s.take_in(vec![voice(3.0)], HZ, None).unwrap();
        let long = |s: &Studio, i: usize| s.clips[i].end() - s.clips[i].start();
        // All of it, as it came.
        assert!((long(&s, 0) - 3.0).abs() < 1e-6);
        assert_eq!(s.clips[0].start(), 0.0);
        assert_eq!(s.mark, Some(0), "and nothing goes on by itself");
        s.go(1);
        s.take_in(vec![voice(2.0)], HZ, None).unwrap();
        assert!((s.clips[1].start() - s.clips[0].end() - GAP).abs() < 1e-6);

        // Doing the first again, longer, moves the second along.
        s.go(0);
        s.take_in(vec![voice(5.0)], HZ, None).unwrap();
        assert!((s.clips[1].start() - s.clips[0].end() - GAP).abs() < 1e-6);
        assert_eq!(s.sheet().unwrap().take, Some(2));

        // An edge that is pulled, back and forth, is one change.
        let (was, before) = (s.clip().unwrap().clone(), long(&s, 0));
        for by in [2.0, 0.5, 1.0] {
            let mut e = was.edit.clone();
            e.pieces[0].to -= by;
            s.put_edit("pull 1", &was, &e).unwrap();
            assert!((long(&s, 0) - before + by).abs() < 1e-6);
        }
        s.step(true).unwrap();
        assert!((long(&s, 0) - before).abs() < 1e-6);
        s.step(false).unwrap();
        assert!((long(&s, 0) - before + 1.0).abs() < 1e-6);
        assert!(s.step(false).is_err());
        // Before the second take there was the first.
        s.step(true).unwrap();
        s.step(true).unwrap();
        assert!((long(&s, 0) - 3.0).abs() < 1e-6);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn loops_are_made_on_the_grid() {
        let (dir, mut s) = studio("tempo", "");
        s.set_tempo(|p| p.set_bpm(100.0)).unwrap();
        assert!(s.set_tempo(|p| p.set_bpm(0.0)).is_err());
        // A beat is 0.6 seconds, a bar 2.4.
        s.take_in(vec![voice(2.35)], HZ, None).unwrap();
        let starts = |s: &Studio| s.clips.iter().map(|c| c.start()).collect::<Vec<_>>();
        let are = |s: &Studio, all: &[f64]| {
            let there = starts(s);
            let same = there.iter().zip(all).all(|(a, b)| (a - b).abs() < 1e-6);
            assert!(
                same && there.len() == all.len(),
                "{there:?} are not {all:?}"
            );
        };
        s.copy(false).unwrap();
        // By the time, one is right after the other.
        s.head = 2.35;
        s.paste().unwrap();
        assert!((s.head - 4.7).abs() < 1e-6);
        s.step(true).unwrap();

        s.session.as_mut().unwrap().project.tempo.grid = Some(auriscope::tempo::Grid::Quarter);
        s.arrange();
        assert!((s.on_line(1.0) - 1.2).abs() < 1e-6);
        s.head = 2.4;
        s.paste().unwrap();
        s.paste().unwrap();
        are(&s, &[0.0, 2.4, 4.8]);
        assert!((s.head - 7.2).abs() < 1e-6);
        s.step(true).unwrap();
        s.step(true).unwrap();
        // Two beats, with the silence before the sound in them.
        s.choose(0, 0);
        s.move_clip("", 0, 0.7, None).unwrap();
        s.selection = Some((0.6, 1.8));
        s.copy(false).unwrap();
        s.head = 6.0;
        s.paste().unwrap();
        s.paste().unwrap();
        are(&s, &[0.7, 6.1, 7.3]);
        assert!((s.clips[1].end() - 7.2).abs() < 1e-6);
        assert!((s.head - 8.4).abs() < 1e-6);
        // Over a clip, a recording begins at the line after it.
        s.head = 6.2;
        let at = s.room_for(false).unwrap().at;
        assert!((at - 7.2).abs() < 1e-6, "{at}");
        s.snap = false;
        assert!((s.on_line(1.0) - 1.0).abs() < 1e-6);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_loop_goes_around_what_was_chosen() {
        let (dir, mut s) = studio("around", "");
        s.take_in(vec![voice(2.0)], HZ, None).unwrap();
        s.head = 5.0;
        s.take_in(vec![voice(1.0)], HZ, None).unwrap();
        let is = |s: &Studio, from: f64, to: f64, on: bool| {
            let l = s.loop_now().unwrap();
            let near = (l.from - from).abs() < 1e-6 && (l.to - to).abs() < 1e-6;
            assert!(near && l.on == on, "{l:?} is not {from} {to} {on}");
        };
        let span = |s: &Studio, i: usize| (s.clips[i].start(), s.clips[i].end());
        let press = |s: &mut Studio| s.switch_loop(s.loop_next());
        let (one, two) = (span(&s, 0), span(&s, 1));
        s.choose(0, 0);
        press(&mut s);
        is(&s, one.0, one.1, true);
        // The playhead chooses clips too: that is not asking for them.
        s.choose(1, 0);
        press(&mut s);
        is(&s, one.0, one.1, false);
        press(&mut s);
        is(&s, one.0, one.1, true);
        // Another that is chosen by hand: it goes there, and stays on.
        s.picked = true;
        press(&mut s);
        is(&s, two.0, two.1, true);
        s.select(0.5, 1.5);
        press(&mut s);
        is(&s, 0.5, 1.5, true);
        press(&mut s);
        is(&s, 0.5, 1.5, false);
        // Undo is about the sound, and it keeps its bars.
        s.on_track("pan", None, |t| t.pan = 1.0).unwrap();
        s.set_loop(4.0, 2.0, true);
        s.step(true).unwrap();
        is(&s, 2.0, 4.0, true);
        let was = s.project().unwrap().tempo.bpm;
        s.set_tempo(|p| p.set_bpm(was * 2.0)).unwrap();
        is(&s, 1.0, 2.0, true);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_line_is_written_without_a_script() {
        let (dir, mut s) = studio("written", "");
        s.take_in(vec![voice(4.0)], HZ, None).unwrap();
        assert!(!s.has_script(), "what was recorded is no line");
        let end = s.clips[0].end();
        s.new_line().unwrap();
        assert_eq!(s.project().unwrap().markers.len(), 2);
        assert!(s.marker().unwrap().start > end && s.recorded().is_none());
        // Left empty, the same is there the next time.
        s.new_line().unwrap();
        assert_eq!(s.project().unwrap().markers.len(), 2);
        let mark = s.mark.unwrap();
        s.change("", |s| {
            s.project.markers[mark].text = "Halt!".into();
            Ok(())
        })
        .unwrap();
        assert!(s.has_script());
        s.new_line().unwrap();
        assert_eq!(s.project().unwrap().markers.len(), 3);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_marker_and_its_clip_are_deleted_each_by_itself() {
        let (dir, mut s) = studio("apart", "");
        s.take_in(vec![voice(4.0)], HZ, None).unwrap();
        let has = |s: &Studio| (s.project().unwrap().markers.len(), s.clips.len());
        // The marker goes, and the next Delete finds nothing.
        s.choose_marker(0);
        assert!(s.marker_chosen() && !s.clip_chosen(0));
        assert_eq!(s.copy(true), Err(text::NO_CLIP.into()));
        s.cut(false).unwrap();
        assert_eq!(has(&s), (0, 1));
        assert!(s.cut(false).is_err());
        s.step(true).unwrap();
        // The clip goes, and its marker stays.
        s.choose(0, 0);
        assert!(s.clip_chosen(0) && !s.marker_chosen());
        s.cut(false).unwrap();
        assert_eq!(has(&s), (1, 0));
        assert!(s.cut(false).is_err());
        // What is selected under it is what is meant.
        s.step(true).unwrap();
        s.choose_marker(0);
        s.select(1.0, 2.0);
        s.cut(false).unwrap();
        assert_eq!((has(&s), s.clips[0].edit.pieces.len()), ((1, 1), 2));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn without_a_script_clips_are_free() {
        let (dir, mut s) = studio("free", "");
        s.take_in(vec![voice(4.0)], HZ, None).unwrap();
        let mine = s.marker().unwrap();
        assert_eq!(mine.file, "Track_1_0001.wav");
        s.head = 1.0;
        s.split().unwrap();
        assert_eq!((s.clips.len(), s.cur), (2, Some(1)));
        assert!((s.clips[0].end() - 1.0).abs() < 1e-6);
        assert!((s.clips[1].start() - 1.0).abs() < 1e-6);
        // Over a clip, a recording goes after it; to others, where it was said.
        s.head = 0.5;
        assert!(s.room_for(false).unwrap().at > s.clips[1].end());
        s.change("", |s| s.project.add_track("Two")).unwrap();
        // On the armed one, whichever is chosen.
        s.arm(false, Some("Track 1")).unwrap();
        s.arm(true, Some("Two")).unwrap();
        assert_eq!((s.track, s.armed()), (0, vec![1]));
        s.take_in(vec![voice(3.0)], HZ, Some(2.0)).unwrap();
        let c = s.clip().unwrap();
        assert!((c.start() - 2.0).abs() < 1e-6 && c.lane == 1);
        // What came before the place it was asked at is cut away.
        s.head = 9.0;
        s.take_in(vec![voice(2.0)], HZ, Some(8.9)).unwrap();
        let c = s.clip().unwrap();
        assert!((c.start() - 9.0).abs() < 1e-6 && (c.end() - 10.9).abs() < 1e-6);
        s.step(true).unwrap();
        s.choose(2, 0);
        s.move_clip("", s.cur.unwrap(), 0.0, Some(0)).unwrap();
        assert_eq!(s.marker().unwrap().start, 0.0, "its marker goes along");
        assert_eq!(s.clip().unwrap().lane, 0);
        // The one chosen goes, and nothing else.
        s.cut(true).unwrap();
        assert_eq!(s.clips.len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn what_is_said_goes_on_the_armed_tracks() {
        let (dir, mut s) = studio("armed", "");
        s.change("", |s| s.project.add_track("Two")).unwrap();
        s.change("", |s| s.project.add_group("Both")).unwrap();
        // The one a project begins with is armed; a group never is.
        assert_eq!(s.armed(), [0]);
        let e = s.arm(true, Some("Both")).unwrap_err();
        assert!(e.contains("is a group"), "{e}");
        s.arm(false, None).unwrap();
        assert!(s.room_for(false).is_none(), "none is armed: nowhere");
        assert_eq!(s.record(false).unwrap_err(), text::ARM_FIRST);

        // Two of them, each from its own input: two clips at one time.
        s.arm(true, None).unwrap();
        s.arm(true, Some("Two")).unwrap();
        s.change("", |s| {
            (s.project.tracks[0].input, s.project.tracks[1].input) = (Some(1), Some(2));
            Ok(())
        })
        .unwrap();
        s.head = 3.0;
        let room = s.room_for(false).unwrap();
        let said = Inputs {
            all: voice(2.0).into_iter().flat_map(|v| [v, -v * 0.5]).collect(),
            channels: 2,
        };
        let takes = s.lanes(&room).into_iter().map(|lane| {
            let from = s.project().unwrap().tracks[lane].inputs();
            (lane, said.of(from))
        });
        let (takes, before) = (takes.collect(), s.past.len());
        s.takes_in(room, takes, HZ, None).unwrap();
        let on: Vec<_> = s.clips.iter().map(|c| (c.lane, c.start())).collect();
        assert_eq!(on, [(0, 3.0), (1, 3.0)]);
        let loud = |p: f32, v: &f32| p.max(v.abs());
        let peak = |c: &Clip| c.sound.audio.channels.iter().flatten().fold(0.0f32, loud);
        assert!((peak(&s.clips[0]) - 0.5).abs() < 0.01 && (peak(&s.clips[1]) - 0.25).abs() < 0.01);
        // Over a clip of either, the next goes after both.
        s.head = 3.5;
        assert!(s.room_for(false).unwrap().at > s.clips[1].end());
        // One recording is one change.
        assert_eq!(s.past.len(), before + 1);
        s.step(true).unwrap();
        assert!(s.clips.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn effects_go_where_they_are_asked_and_a_knob_is_one_change() {
        let (dir, mut s) = studio("rack", "File,Text\nORC/a,One\n");
        let mut run = |c: Command| s.effects(&c, &(Rack::Track, 0)).unwrap();
        let add = |kind: &str| Command::AddEffect { kind: kind.into() };
        run(add("reverb")).unwrap();
        for value in [1.0, 2.0, 3.0] {
            let key = "tail_secs".into();
            run(Command::Knob {
                number: 1,
                key,
                value,
            })
            .unwrap();
        }
        let tail = |s: &Studio| s.project().unwrap().tracks[0].effects[0].get("tail_secs");
        assert_eq!(tail(&s), 3.0);
        assert_eq!(s.past.len(), 2);
        s.step(true).unwrap();
        assert!(tail(&s) != 3.0);
        let master = (Rack::Master, 0);
        assert!(s.effects(&add("normalize"), &master).unwrap().is_err());
        assert!(s.project().unwrap().master.effects.is_empty());
        s.effects(&add("eq"), &master).unwrap().unwrap();
        assert!(s.effects(&Command::Play, &master).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_window_stays_with_its_effect() {
        let (dir, mut s) = studio("windows", "File,Text\nORC/a,One\n");
        let orc = (Rack::Track, 0);
        for kind in ["reverb", "eq", "pitch"] {
            let kind = kind.into();
            s.effects(&Command::AddEffect { kind }, &orc)
                .unwrap()
                .unwrap();
        }
        let whose = Whose::Track("ORC".into());
        for n in [2, 3, 2] {
            s.show_window(whose.clone(), n).unwrap();
        }
        assert!(s.show_window(whose.clone(), 4).is_err());
        let open = |s: &Studio| s.floating().map(|f| (f.number, f.kind)).collect::<Vec<_>>();
        assert_eq!(open(&s), [(3, "pitch"), (2, "eq")]);
        s.effects(&Command::MoveEffect { number: 2, to: 1 }, &orc);
        assert_eq!(open(&s), [(3, "pitch"), (1, "eq")]);
        s.effects(&Command::RemoveEffect { number: 2 }, &orc);
        s.settle_windows();
        assert_eq!(open(&s), [(2, "pitch"), (1, "eq")]);
        // Whatever is chosen, it is still the track's.
        s.rack = Rack::Master;
        assert_eq!(s.effect_of(&whose, 1).unwrap().kind.key, "eq");
        // Another list in its place: the window of what is not in it goes.
        s.effects(&Command::RemoveEffect { number: 1 }, &orc);
        s.settle_windows();
        assert_eq!(open(&s), [(1, "pitch")]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn what_is_copied_goes_where_the_playhead_is() {
        let (dir, mut s) = studio("copies", "File,Text\nORC/a,One\n");
        assert_eq!(s.copy(false), Err(text::NO_RECORDING.into()));
        assert_eq!(s.paste(), Err(text::NOTHING_COPIED.into()));
        s.take_in(vec![voice(2.0)], 48_000, None).unwrap();
        let (a, b) = s.clip().map(|c| (c.start(), c.end())).unwrap();
        // Half of it, and silence in its place.
        s.selection = Some((a, a + (b - a) / 2.0));
        s.copy(true).unwrap();
        assert!(s.clip().unwrap().start() > a + 0.1);
        s.head = 10.0;
        s.paste().unwrap();
        s.paste().unwrap();
        let clips = &s.project().unwrap().clips;
        let at: Vec<_> = clips[1..].iter().map(|c| c.start).collect();
        let half = (b - a) / 2.0;
        assert!((at[0] - 10.0).abs() < 1e-6 && (at[1] - 10.0 - half).abs() < 1e-3);
        assert!((s.head - 10.0 - 2.0 * half).abs() < 1e-3);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_playhead_does_not_change_track() {
        let (dir, mut s) = studio("lanes", "File,Text\nORC/a,One\nELF/b,Two\n");
        // Each track starts from the left: the second one later, here.
        s.place_marker("", 1, (20.0, 22.0), true, None).unwrap();
        let of = |s: &Studio, m: usize| s.project().unwrap().markers[m].start + 0.1;
        let (orc, elf) = (of(&s, 0), of(&s, 1));
        assert_eq!((s.track, s.mark), (0, Some(0)));
        s.track = 1;
        s.seek(orc);
        assert_eq!((s.track, s.mark), (1, None));
        s.seek(elf);
        assert_eq!((s.track, s.mark), (1, Some(1)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn undo_leaves_the_tracks_as_tall_as_they_are() {
        let (dir, mut s) = studio("tall", "File,Text\nORC/a,One\nELF/b,Two\n");
        s.space.set(700.0);
        let tall = |s: &Studio| {
            let tracks = &s.project().unwrap().tracks;
            tracks.iter().map(|t| t.height).collect::<Vec<_>>()
        };
        s.on_track("pan", None, |t| t.pan = 1.0).unwrap();
        s.track_alone();
        assert_eq!(tall(&s)[1], Some(LOW));
        assert!(tall(&s)[0] > Some(LOW));
        s.step(true).unwrap();
        assert_eq!(s.project().unwrap().tracks[0].pan, 0.0);
        assert_eq!(tall(&s)[1], Some(LOW));
        s.track_alone();
        assert_eq!(tall(&s), [None, None]);
        s.set_heights(|i, _| (i == 1).then_some(Some(5.0)));
        assert_eq!(tall(&s), [None, Some(HEIGHT.0)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_chosen_track_is_alone() {
        let (dir, mut s) = studio("alone", "File,Text\nORC/a,One\nELF/b,Two\n");
        let solos = |s: &Studio| {
            let tracks = &s.project().unwrap().tracks;
            tracks.iter().map(|t| t.solo).collect::<Vec<_>>()
        };
        s.choose_lane(0);
        s.solo_follows();
        assert_eq!(solos(&s), [false, false]);
        s.prefs.solo_selected = true;
        s.solo_follows();
        assert_eq!(solos(&s), [true, false]);
        s.on_track("pan", None, |t| t.pan = 1.0).unwrap();
        s.choose_lane(1);
        s.solo_follows();
        assert_eq!(solos(&s), [false, true]);
        // Undo is of the pan, and the chosen one is alone as before.
        s.step(true).unwrap();
        s.solo_follows();
        assert_eq!(s.project().unwrap().tracks[0].pan, 0.0);
        assert_eq!(solos(&s), [false, true]);
        // Another can be added by hand, until the next is chosen.
        s.on_track("solo", Some("ORC"), |t| t.solo = true).unwrap();
        s.solo_follows();
        assert_eq!(solos(&s), [true, true]);
        s.rack = Rack::Master;
        s.solo_follows();
        assert_eq!(solos(&s), [false, false]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn on_stop_it_goes_back_or_stays() {
        let (dir, mut s) = studio("stops", "File,Text\nORC/a,One\n");
        for (returns, at) in [(true, 1.0), (false, 3.0)] {
            s.prefs.stop_returns = returns;
            s.playing = Some(Playing {
                back: 1.0,
                part: None,
                before: None,
            });
            s.head = 3.0;
            s.stop();
            assert_eq!(s.head, at);
        }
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
}
