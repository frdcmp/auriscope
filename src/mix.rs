//! Many tracks into two channels.
//!
//! Each clip is made ready ahead: cut, brought to the project's rate, with its
//! own effects and those of its track that need a whole sound. The rest is
//! done as it plays: the other effects of the track, its volume and pan, the
//! groups it goes through, the master. An exported mix comes from the same [`Mixer`], so it is what was
//! heard.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::Result;

use crate::analysis::db_to_amp;
use crate::audio::load::Load;
use crate::audio::{Source, at_rate};
use crate::edit::Edit;
use crate::effects::{self, Effect, Live};
use crate::instrument::{self, Instrument};
use crate::project::{Project, Track, VOLUME};
use crate::tempo::{Click, Tempo};

/// The channels of a sound that is ready.
pub type Ready = Arc<Vec<Vec<f32>>>;

const BLOCK: usize = 256;

/// The effects done ahead on each clip, and the ones that are left for when it
/// plays.
fn halves(chain: &[Effect]) -> (&[Effect], &[Effect]) {
    let whole = |e: &Effect| e.on && e.whole();
    chain.split_at(chain.iter().rposition(whole).map_or(0, |i| i + 1))
}

/// What plays the notes of a clip, and how: two that are equal sound the same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Voice {
    file: PathBuf,
    instrument: Instrument,
    /// The bits of the tempo: it has no `Eq` as a number.
    bpm: u64,
    rate: u32,
}

impl Voice {
    /// `None`: they are not notes, or the track has no instrument.
    pub fn of(project: &Project, clip: usize) -> Option<Self> {
        let c = project.clips.get(clip).filter(|c| c.is_midi())?;
        let instrument = project.track_of(clip)?.instrument.clone();
        Some(Self {
            file: c.chosen()?.file.clone(),
            instrument: instrument.filter(|i| i.on)?,
            bpm: project.tempo.bpm.to_bits(),
            rate: project.sample_rate,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// It takes a while. `home`: the folder of the project.
    pub fn play(&self, home: &Path) -> Result<Vec<Vec<f32>>> {
        let bpm = f64::from_bits(self.bpm);
        let mut own = self.instrument.clone();
        own.state = own.state.map(|s| home.join(s));
        instrument::play(&own, &home.join(&self.file), bpm, self.rate)
    }
}

/// Everything a clip that is ready depends on: two that are equal sound the
/// same.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub file: PathBuf,
    /// What plays it, when it is notes.
    pub voice: Option<Voice>,
    edit: Edit,
    chain: Vec<Effect>,
    rate: u32,
    /// On a track of one channel, all of it is in one.
    mono: bool,
}

impl Recipe {
    /// `None`: nothing is recorded, or nothing plays the notes. `dry`: without any effect. `home`: the folder
    /// of the project, where the files of its effects are.
    pub fn of(project: &Project, home: &Path, clip: usize, dry: bool) -> Option<Self> {
        let c = &project.clips[clip];
        let take = c.chosen()?;
        let edit = take.edit();
        if edit.pieces.is_empty() {
            return None;
        }
        let voice = Voice::of(project, clip);
        if c.is_midi() && voice.is_none() {
            return None;
        }
        let on = |e: &&Effect| e.on && !dry;
        let track = project.track_of(clip).map_or(&[][..], Track::chain);
        let chain = c.chain().iter().chain(halves(track).0);
        Some(Self {
            file: take.file.clone(),
            voice,
            edit,
            chain: chain.filter(on).map(|e| e.at_home(home)).collect(),
            rate: project.sample_rate,
            mono: project.track_of(clip).is_some_and(|t| !t.stereo),
        })
    }

    /// Of the sound of its file, or what its voice played.
    pub fn make(&self, sound: &[Vec<f32>], rate: u32) -> Result<Vec<Vec<f32>>> {
        let mut cut = self.edit.render(sound, rate);
        if self.mono && cut.len() > 1 {
            let by = 1.0 / cut.len() as f32;
            let frames = 0..cut[0].len();
            let one = frames.map(|i| cut.iter().map(|ch| ch[i]).sum::<f32>() * by);
            cut = vec![one.collect()];
        }
        let cut = at_rate(&cut, rate, self.rate)?;
        effects::apply(&self.chain, cut, self.rate)
    }
}

/// The track's effects that are not in the clip's [`Recipe`].
pub fn rest_of(track: &Track) -> &[Effect] {
    halves(track.chain()).1
}

#[derive(Clone)]
struct Placed {
    at: usize,
    sound: Ready,
}

#[derive(Clone)]
struct Lane {
    name: String,
    gain: (f32, f32),
    chain: Vec<Effect>,
    clips: Vec<Placed>,
    /// What comes out is one channel: left and right together.
    mono: bool,
    /// The group it goes to; none: the master.
    to: Option<usize>,
}

/// What is to be heard, all of it. It never changes: a new one takes its place.
#[derive(Clone)]
pub struct Program {
    rate: u32,
    lanes: Vec<Lane>,
    /// The lanes as they are mixed: a group after all that goes to it.
    order: Vec<usize>,
    master: (f32, f32),
    chain: Vec<Effect>,
    /// What comes out is one channel: left and right together.
    mono: bool,
    /// Where the last clip ends, and the last echo.
    end: usize,
    rung: usize,
    /// The metronome, over all of it, and the frame its first bar begins at.
    click: Option<(Click, usize)>,
}

/// Of the two channels: equal power, and 1 in the middle.
pub fn faders(volume_db: f32, pan: f32) -> (f32, f32) {
    if volume_db <= VOLUME.0 {
        return (0.0, 0.0);
    }
    let (a, by) = (
        (pan + 1.0) * std::f32::consts::FRAC_PI_4,
        db_to_amp(volume_db) * std::f32::consts::SQRT_2,
    );
    (a.cos() * by, a.sin() * by)
}

/// The tracks that are heard when it plays, and the groups they go through:
/// those that are not muted, or alone. A group that is alone is heard with all
/// that goes to it. The master is the group of all of them. A folder is muted, or
/// alone, for all that is in it.
pub fn audible(project: &Project) -> Vec<usize> {
    let all = 0..project.tracks.len();
    let of = |i: usize| &project.tracks[i];
    let own = |i: usize, is: fn(&Track) -> bool| {
        is(of(i)) || project.folders(i).iter().any(|f| is(of(*f)))
    };
    let (muted, alone) = (|i| own(i, |t| t.mute), |i| own(i, |t| t.solo));
    let all = all.filter(|i| !of(*i).folder);
    let on = |i: &usize| !muted(*i) && project.above(*i).iter().all(|g| !muted(*g));
    let master = &project.master;
    if !master.solo && !project.tracks.iter().any(|t| t.solo) {
        return all.filter(|i| !master.mute && on(i)).collect();
    }
    let own = |i: &usize| {
        let mut above = project.above(*i).into_iter();
        let group = !muted(*i) && above.any(alone);
        // One that is muted in a folder that is alone is still muted.
        let own = of(*i).solo || alone(*i) && !muted(*i);
        own || group || master.solo && on(i)
    };
    let own: Vec<usize> = all.clone().filter(own).collect();
    let through: Vec<usize> = own.iter().flat_map(|i| project.above(*i)).collect();
    all.filter(|i| own.contains(i) || through.contains(i))
        .collect()
}

/// What is heard of a group by itself: the group, and what goes to it.
pub fn group_alone(project: &Project, group: usize) -> Vec<usize> {
    let mut p = project.clone();
    let below = p.below(group);
    for (i, t) in p.tracks.iter_mut().enumerate() {
        t.solo &= below.contains(&i);
    }
    for i in p.folders(group).into_iter().chain([group]) {
        p.tracks[i].mute = false;
    }
    p.tracks[group].output.clear();
    (p.master.mute, p.master.solo) = (false, false);
    let on = audible(&p).into_iter();
    let mut all: Vec<_> = on.filter(|i| below.contains(i)).collect();
    all.push(group);
    all.sort_unstable();
    all
}

/// What of a project is heard.
#[derive(Debug, Clone)]
pub struct Heard {
    /// These tracks, muted or not; none: those that are not muted, or alone. One
    /// whose group is not of them goes to the master.
    pub tracks: Option<Vec<usize>>,
    /// Without any effect.
    pub dry: bool,
    /// Through the volume and pan of each track, and through the master.
    pub faders: bool,
    pub master: bool,
}

impl Heard {
    pub fn all(dry: bool) -> Self {
        Self {
            tracks: None,
            dry,
            faders: true,
            master: true,
        }
    }
}

impl Program {
    /// `ready` gives each clip as its [`Recipe`] makes it; one that is not
    /// there yet is not heard. `home`: the folder of the project.
    pub fn new(
        project: &Project,
        home: &Path,
        ready: impl Fn(usize) -> Option<Ready>,
        how: &Heard,
    ) -> Self {
        let rate = project.sample_rate;
        let tracks = how.tracks.clone().unwrap_or_else(|| audible(project));
        let frame = |secs: f64| (secs * f64::from(rate)).round() as usize;
        let live = |chain: &[Effect]| -> Vec<Effect> {
            let on = chain.iter().filter(|e| e.on && !how.dry);
            // Their files are read now, and not while it plays.
            on.map(|e| e.at_home(home)).inspect(Effect::ready).collect()
        };
        let mut lanes = Vec::new();
        let (mut end, mut rung) = (0, 0);
        for (i, t) in project.tracks.iter().enumerate() {
            let heard = tracks.contains(&i);
            let chain = live(rest_of(t));
            let above = project
                .above(i)
                .into_iter()
                .take_while(|g| tracks.contains(g));
            let above: Vec<usize> = above.collect();
            let after = above.iter().map(|g| live(project.tracks[*g].chain()));
            let after: f64 = after.map(|c| effects::tail_secs(&c)).sum();
            let tail = frame(effects::tail_secs(&chain) + after);
            let mut clips = Vec::new();
            for (k, c) in project.clips.iter().enumerate() {
                if c.mute || project.track(&c.track) != Some(i) {
                    continue;
                }
                if let Some(sound) = ready(k) {
                    let at = frame(c.start);
                    let long = sound.first().map_or(0, Vec::len);
                    end = end.max(at + long);
                    if heard {
                        rung = rung.max(at + long + tail);
                    }
                    clips.push(Placed { at, sound });
                }
            }
            let gain = match heard {
                true if how.faders => faders(t.volume_db, t.pan),
                true => (1.0, 1.0),
                false => (0.0, 0.0),
            };
            lanes.push(Lane {
                name: t.name.clone(),
                gain,
                chain,
                clips,
                mono: t.group && !t.stereo,
                to: above.first().copied(),
            });
        }
        // The more groups after it, the sooner.
        let mut order: Vec<usize> = (0..lanes.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(project.above(*i).len()));
        let m = &project.master;
        let (master, chain) = match how.master {
            true => (faders(m.volume_db, m.pan), live(m.chain())),
            false => ((1.0, 1.0), Vec::new()),
        };
        let more = frame(effects::tail_secs(&chain));
        Self {
            rate,
            lanes,
            order,
            master,
            chain,
            mono: how.master && !m.stereo,
            end,
            rung: rung.max(end) + more,
            click: None,
        }
    }

    /// With the metronome, until a time. An export never has it.
    pub fn with_click(mut self, tempo: &Tempo, until: f64) -> Self {
        let until = (until * f64::from(self.rate)).max(0.0) as usize;
        self.click = Some((Click::new(tempo, self.rate), 0));
        self.rung = self.rung.max(until);
        self
    }

    /// All of it so many seconds later: there is room before the start.
    pub fn later(mut self, secs: f64) -> Self {
        let by = (secs * f64::from(self.rate)).round() as usize;
        let clips = self.lanes.iter_mut().flat_map(|l| &mut l.clips);
        clips.for_each(|c| c.at += by);
        if let Some((_, first)) = &mut self.click {
            *first += by;
        }
        self.end += by;
        self.rung += by;
        self
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn end_secs(&self) -> f64 {
        self.end as f64 / f64::from(self.rate)
    }

    /// With what rings after the last clip.
    pub fn rung_secs(&self) -> f64 {
        self.rung as f64 / f64::from(self.rate)
    }

    /// From one time to another, all at once.
    pub fn render(&self, from: f64, to: f64) -> Vec<Vec<f32>> {
        let frame = |secs: f64| (secs * f64::from(self.rate)).round().max(0.0) as usize;
        let (from, to) = (frame(from), frame(to));
        let mut mixer = Mixer::new(Desk::new(self.clone()));
        let long = to.saturating_sub(from);
        let mut out: Vec<Vec<f32>> = (0..2).map(|_| Vec::with_capacity(long)).collect();
        let mut block = vec![vec![0.0; BLOCK]; 2];
        for at in (from..to).step_by(BLOCK) {
            let n = BLOCK.min(to - at);
            mixer.read(at as u64, &mut block, n);
            for (o, b) in out.iter_mut().zip(&block) {
                o.extend_from_slice(&b[..n]);
            }
        }
        out
    }
}

/// Where a new program is put while the old one plays.
#[derive(Clone)]
pub struct Desk {
    program: Arc<Mutex<Arc<Program>>>,
    loud: Arc<Mutex<VecDeque<Loud>>>,
    /// How long the mix takes: each track with its effects, and the master, the last.
    pub load: Load,
}

/// The highest of a block, left and right: of each track after its volume, and of
/// the master, the last.
struct Loud {
    at: u64,
    to: u64,
    peaks: Vec<[f32; 2]>,
}

/// So many blocks are kept: what is mixed is heard only later.
const KEPT: usize = 512;

fn peaks(buf: &[Vec<f32>], n: usize) -> [f32; 2] {
    let of = |ch: &Vec<f32>| ch[..n].iter().fold(0.0f32, |m, s| m.max(s.abs()));
    [of(&buf[0]), of(&buf[1])]
}

impl Desk {
    pub fn new(program: Program) -> Self {
        Self {
            program: Arc::new(Mutex::new(Arc::new(program))),
            loud: Arc::default(),
            load: Load::default(),
        }
    }

    pub fn put(&self, program: Program) {
        *self.program.lock().unwrap() = Arc::new(program);
    }

    /// Whoever plays it goes at this rate to the end: another needs a new desk.
    pub fn rate(&self) -> u32 {
        self.now().rate
    }

    fn now(&self) -> Arc<Program> {
        self.program.lock().unwrap().clone()
    }

    /// How loud each track is between two frames, and the master, the last. Empty
    /// where nothing was mixed.
    pub fn levels(&self, from: u64, to: u64) -> Vec<[f32; 2]> {
        let loud = self.loud.lock().unwrap();
        let mut all: Vec<[f32; 2]> = Vec::new();
        for l in loud.iter().filter(|l| l.at < to && l.to > from) {
            all.resize(all.len().max(l.peaks.len()), [0.0; 2]);
            for (a, p) in all.iter_mut().zip(&l.peaks) {
                *a = [a[0].max(p[0]), a[1].max(p[1])];
            }
        }
        all
    }

    fn note(&self, new: Loud) {
        let mut loud = self.loud.lock().unwrap();
        // The same place again, in a loop: only the last time counts.
        loud.retain(|l| l.to <= new.at || l.at >= new.to);
        if loud.len() == KEPT {
            loud.pop_front();
        }
        loud.push_back(new);
    }

    pub fn source(&self) -> Box<dyn Source> {
        Box::new(Mixer::new(self.clone()))
    }
}

/// A chain at work, and the volume it had last.
struct Strip {
    name: String,
    live: Vec<Live>,
    gain: (f32, f32),
    /// How far left and right are from each other: 0, they are one.
    wide: f32,
    /// For how many samples its effects ring on after the sound, and a little more.
    rings: usize,
    /// For how many samples silence went in and silence came out. When it is as
    /// many as they ring, the effects rest: they are not run. An echo has silence
    /// between its repeats, which are not as long as that.
    silent: usize,
}

/// Under this, what comes out is silence: -100 dB.
const SILENCE: f32 = 1e-5;
/// What effects need after their tail to be as they are with no sound, in seconds.
const SETTLE_SECS: f64 = 1.0;

fn width(mono: bool) -> f32 {
    if mono { 0.0 } else { 1.0 }
}

impl Strip {
    fn new(name: &str, chain: &[Effect], gain: (f32, f32), mono: bool, rate: f64) -> Self {
        Self {
            name: name.to_owned(),
            live: chain.iter().filter_map(|e| Live::new(e, rate, 2)).collect(),
            gain,
            wide: width(mono),
            rings: rings(chain, rate),
            silent: usize::MAX,
        }
    }

    /// Forgets what went by.
    fn clear(&mut self) {
        self.live.iter_mut().for_each(Live::clear);
        self.silent = usize::MAX;
    }

    /// The same, once, for as long as it is not heard.
    fn rest(&mut self) {
        if self.silent != usize::MAX {
            self.clear();
        }
    }

    /// The same effects with other values go on; others begin again.
    fn follow(&mut self, chain: &[Effect], rate: f64) {
        let same = self.live.len() == chain.len()
            && self.live.iter_mut().zip(chain).all(|(l, e)| l.turn(e));
        if !same {
            self.live = Self::new("", chain, (0.0, 0.0), false, rate).live;
            self.silent = usize::MAX;
        }
        self.rings = rings(chain, rate);
    }

    fn run(&mut self, buf: &mut [Vec<f32>], n: usize, to: (f32, f32), mono: bool) {
        let silence = |buf: &[Vec<f32>], under: f32| {
            let mut all = buf.iter().flat_map(|c| &c[..n]);
            all.all(|s| s.abs() <= under)
        };
        let nothing = silence(buf, 0.0);
        if nothing && self.silent >= self.rings {
            // Nothing goes in and nothing rings: nothing comes out.
            (self.gain, self.wide) = (to, width(mono));
            return;
        }
        self.live.iter_mut().for_each(|l| l.run(buf, n));
        self.silent = match nothing && silence(buf, SILENCE) {
            true => self.silent.saturating_add(n),
            false => 0,
        };
        // From the volume it had to the new one, or it would click.
        for (ch, from, to) in [(0, self.gain.0, to.0), (1, self.gain.1, to.1)] {
            let by = (to - from) / n as f32;
            for (i, s) in buf[ch][..n].iter_mut().enumerate() {
                *s *= from + by * (i + 1) as f32;
            }
        }
        self.gain = to;
        self.narrow(buf, n, width(mono));
    }

    /// Left and right are made one, or two again, along a block: or it would click.
    fn narrow(&mut self, buf: &mut [Vec<f32>], n: usize, to: f32) {
        let from = std::mem::replace(&mut self.wide, to);
        if (from, to) == (1.0, 1.0) {
            return;
        }
        let (left, right) = buf.split_at_mut(1);
        let both = left[0][..n].iter_mut().zip(&mut right[0][..n]);
        for (i, (l, r)) in both.enumerate() {
            let wide = from + (to - from) * (i + 1) as f32 / n as f32;
            let (mid, side) = ((*l + *r) * 0.5, (*l - *r) * 0.5 * wide);
            (*l, *r) = (mid + side, mid - side);
        }
    }
}

/// For how many samples a chain is run after the sound.
fn rings(chain: &[Effect], rate: f64) -> usize {
    ((effects::tail_secs(chain) + SETTLE_SECS) * rate) as usize
}

/// The way of what is played or said now to the loudspeakers, through a track:
/// its effects, those of the groups it goes to and the master's, each with its
/// volume. It never changes: a new one takes its place.
pub struct Way {
    stages: Vec<Stage>,
}

struct Stage {
    chain: Vec<Effect>,
    gain: (f32, f32),
    mono: bool,
}

impl Way {
    /// Of a track of the project. All of its effects that work while it plays
    /// are in it: there is no clip that the others were done to ahead.
    /// `home`: the folder of the project.
    pub fn of(project: &Project, home: &Path, track: usize) -> Self {
        let heard = audible(project);
        let live = |chain: &[Effect]| -> Vec<Effect> {
            let on = chain.iter().filter(|e| e.on && !e.whole());
            on.map(|e| e.at_home(home)).inspect(Effect::ready).collect()
        };
        let stage = |i: &usize| {
            let t = &project.tracks[*i];
            Stage {
                chain: live(t.chain()),
                gain: match heard.contains(i) {
                    true => faders(t.volume_db, t.pan),
                    false => (0.0, 0.0),
                },
                mono: t.group && !t.stereo,
            }
        };
        let through = [track].into_iter().chain(project.above(track));
        let mut stages: Vec<Stage> = through.collect::<Vec<_>>().iter().map(stage).collect();
        let m = &project.master;
        stages.push(Stage {
            chain: live(m.chain()),
            gain: faders(m.volume_db, m.pan),
            mono: !m.stereo,
        });
        Self { stages }
    }
}

/// Where a new [`Way`] is put while the sound goes through the old one.
#[derive(Clone)]
pub struct Wire {
    way: Arc<Mutex<Arc<Way>>>,
}

impl Wire {
    pub fn new(way: Way) -> Self {
        Self {
            way: Arc::new(Mutex::new(Arc::new(way))),
        }
    }

    pub fn put(&self, way: Way) {
        *self.way.lock().unwrap() = Arc::new(way);
    }

    /// What the sound goes through, at a rate: left and right, and so many
    /// frames of them. Made where it is called, not where it works.
    pub fn through(&self, rate: u32) -> impl FnMut(&mut [Vec<f32>], usize) + Send + 'static {
        let (wire, rate) = (self.clone(), f64::from(rate));
        let strips = move |way: &Way| -> Vec<Strip> {
            let strip = |s: &Stage| Strip::new("", &s.chain, s.gain, s.mono, rate);
            way.stages.iter().map(strip).collect()
        };
        let mut now = wire.way.lock().unwrap().clone();
        let mut all = strips(&now);
        move |buf, n| {
            let new = wire.way.lock().unwrap().clone();
            if !Arc::ptr_eq(&new, &now) {
                match new.stages.len() == all.len() {
                    true => {
                        let each = all.iter_mut().zip(&new.stages);
                        each.for_each(|(strip, stage)| strip.follow(&stage.chain, rate));
                    }
                    false => all = strips(&new),
                }
                now = new;
            }
            for (strip, stage) in all.iter_mut().zip(&now.stages) {
                strip.run(buf, n, stage.gain, stage.mono);
            }
        }
    }
}

/// Plays a [`Program`], and the next one when it changes.
pub struct Mixer {
    desk: Desk,
    program: Arc<Program>,
    lanes: Vec<Strip>,
    master: Strip,
    /// Where it is; another place is a jump, and what rings stops.
    at: Option<u64>,
    /// What is in each lane, left and right.
    bufs: Vec<Vec<Vec<f32>>>,
}

impl Mixer {
    pub fn new(desk: Desk) -> Self {
        let program = desk.now();
        let rate = f64::from(program.rate);
        let strip = |l: &Lane| Strip::new(&l.name, &l.chain, l.gain, l.mono, rate);
        Self {
            lanes: program.lanes.iter().map(strip).collect(),
            master: Strip::new("", &program.chain, program.master, program.mono, rate),
            program,
            desk,
            at: None,
            bufs: Vec::new(),
        }
    }

    fn follow(&mut self) {
        let now = self.desk.now();
        if Arc::ptr_eq(&now, &self.program) {
            return;
        }
        let rate = f64::from(now.rate);
        let mut old = std::mem::take(&mut self.lanes);
        for l in &now.lanes {
            let known = old.iter().position(|s| s.name == l.name);
            let mut strip = match known {
                Some(i) => old.swap_remove(i),
                None => Strip::new(&l.name, &l.chain, l.gain, l.mono, rate),
            };
            strip.follow(&l.chain, rate);
            self.lanes.push(strip);
        }
        self.master.follow(&now.chain, rate);
        self.program = now;
    }
}

impl Source for Mixer {
    fn rate(&self) -> u32 {
        self.program.rate
    }

    fn channels(&self) -> usize {
        2
    }

    fn frames(&self) -> u64 {
        self.desk.now().rung as u64
    }

    fn read(&mut self, at: u64, out: &mut [Vec<f32>], n: usize) {
        let start = Instant::now();
        self.follow();
        let mut took = vec![0.0; self.lanes.len() + 1];
        if self.at != Some(at) {
            let all = self.lanes.iter_mut().chain([&mut self.master]);
            all.for_each(Strip::clear);
        }
        let to = at + n as u64;
        self.at = Some(to);
        let mut loud = Loud {
            at,
            to,
            peaks: vec![[0.0; 2]; self.lanes.len() + 1],
        };
        let at = at as usize;
        out.iter_mut().for_each(|o| o[..n].fill(0.0));
        self.bufs.resize(self.lanes.len(), vec![Vec::new(); 2]);
        for b in self.bufs.iter_mut().flatten() {
            b.clear();
            b.resize(n, 0.0);
        }
        for &i in &self.program.order {
            let lane = &self.program.lanes[i];
            let own = Instant::now();
            // With what the lanes that go to it have put there.
            let mut buf = std::mem::take(&mut self.bufs[i]);
            for clip in &lane.clips {
                let long = clip.sound.first().map_or(0, Vec::len);
                let (from, to) = (at.max(clip.at), (at + n).min(clip.at + long));
                if from >= to {
                    continue;
                }
                for (side, b) in buf.iter_mut().enumerate() {
                    let ch = &clip.sound[side.min(clip.sound.len() - 1)];
                    let src = &ch[from - clip.at..to - clip.at];
                    let dst = &mut b[from - at..to - at];
                    dst.iter_mut().zip(src).for_each(|(d, s)| *d += s);
                }
            }
            let strip = &mut self.lanes[i];
            match lane.gain == (0.0, 0.0) && strip.gain == (0.0, 0.0) {
                // Nobody hears it: its effects rest.
                true => {
                    strip.rest();
                    buf.iter_mut().for_each(|b| b.fill(0.0));
                }
                false => strip.run(&mut buf, n, lane.gain, lane.mono),
            }
            loud.peaks[i] = peaks(&buf, n);
            let into = match lane.to {
                Some(g) => &mut self.bufs[g],
                None => &mut *out,
            };
            for (o, b) in into.iter_mut().zip(&buf) {
                o.iter_mut().zip(b).for_each(|(o, b)| *o += b);
            }
            self.bufs[i] = buf;
            took[i] = own.elapsed().as_secs_f64();
        }
        let own = Instant::now();
        self.master
            .run(out, n, self.program.master, self.program.mono);
        loud.peaks[self.lanes.len()] = peaks(out, n);
        took[self.lanes.len()] = own.elapsed().as_secs_f64();
        self.desk.note(loud);
        if let Some((click, first)) = &self.program.click {
            for i in 0..n {
                let s = click.at((at + i) as i64 - *first as i64);
                out.iter_mut().for_each(|o| o[i] += s);
            }
        }
        let secs = n as f64 / f64::from(self.program.rate);
        let all = start.elapsed().as_secs_f64();
        self.desk.load.note(secs, all, &took);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Clip, Take};

    const RATE: usize = 48_000;

    fn tone(secs: f64) -> Ready {
        let n = (secs * RATE as f64) as usize;
        let wave = |i| (i as f32 * 0.05).sin() * 0.5;
        Arc::new(vec![(0..n).map(wave).collect()])
    }

    /// Two tracks, a second of sound on each, the second half a second later.
    fn project() -> Project {
        let mut p = Project::new();
        for (name, start) in [("A", 0.0), ("B", 0.5)] {
            p.add_track(name).unwrap();
            p.clips.push(Clip {
                name: name.into(),
                track: name.into(),
                start,
                take: Some(1),
                effects_on: true,
                takes: vec![Take {
                    file: "x.wav".into(),
                    secs: 1.0,
                    pieces: Vec::new(),
                }],
                ..Clip::default()
            });
        }
        p
    }

    fn heard(p: &Project) -> Vec<Vec<f32>> {
        let x = tone(1.0);
        let program = Program::new(p, Path::new(""), |_| Some(x.clone()), &Heard::all(false));
        program.render(0.0, program.rung_secs())
    }

    #[test]
    fn tracks_add_up_and_mute_solo_and_pan_do_what_they_say() {
        let mut p = project();
        let x = tone(1.0);
        let both = heard(&p);
        assert_eq!(both[0].len(), RATE * 3 / 2);
        let i = RATE * 3 / 4;
        assert!((both[0][i] - x[0][i] - x[0][i - RATE / 2]).abs() < 1e-5);
        p.tracks[1].mute = true;
        assert!((heard(&p)[0][i] - x[0][i]).abs() < 1e-5);
        p.tracks[1].solo = true;
        assert!((heard(&p)[0][i] - x[0][i - RATE / 2]).abs() < 1e-5);
        p.tracks[1].pan = 1.0;
        let right = heard(&p);
        assert!(right[0][i].abs() < 1e-5 && right[1][i].abs() > 0.0);
        p.clips[1].mute = true;
        assert!(heard(&p)[1][i].abs() < 1e-6);
    }

    #[test]
    fn the_metronome_is_over_all_of_it() {
        let p = project();
        let x = tone(1.0);
        let make = || Program::new(&p, Path::new(""), |_| Some(x.clone()), &Heard::all(false));
        let plain = make().render(0.0, 4.0);
        let clicks = |s: &[f32]| s.iter().any(|s| s.abs() > 0.05);
        assert!(!clicks(&plain[0][RATE * 2..]));
        let with = make().with_click(&p.tempo, 4.0);
        assert_eq!(with.rung_secs(), 4.0);
        let heard = with.render(0.0, 4.0);
        // A beat is half a second.
        assert!(clicks(&heard[0][RATE * 5 / 2..RATE * 5 / 2 + 480]));
        assert!(!clicks(&heard[0][RATE * 5 / 2 + 4800..RATE * 3]));
        // Two seconds later, and clicks before the start.
        let later = make().with_click(&p.tempo, 4.0).later(2.0).render(0.0, 6.0);
        assert!(clicks(&later[0][RATE..RATE + 480]));
        let same = later[0][RATE * 2..].iter().zip(&heard[0]);
        assert!(same.into_iter().all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn groups_are_heard_with_what_goes_to_them() {
        let mut p = project();
        let all = p.add_group("All").unwrap();
        let some = p.add_group("Some").unwrap();
        p.route(0, "Some").unwrap();
        p.route(some, "all").unwrap();
        let i = RATE / 4;
        let x = tone(1.0)[0][i];
        let first = |p: &Project| heard(p)[0][i];
        assert!((first(&p) - x).abs() < 1e-5);
        // One after the other, in the order they go and not in the list's.
        (p.tracks[all].volume_db, p.tracks[some].volume_db) = (-6.0, -6.0);
        assert!((first(&p) - x * db_to_amp(-12.0)).abs() < 1e-5);
        p.tracks[all].stereo = false;
        p.tracks[some].pan = -1.0;
        let out = heard(&p);
        assert!((out[0][i] - out[1][i]).abs() < 1e-6 && out[0][i] != 0.0);
        (p.tracks[all].stereo, p.tracks[some].pan) = (true, 0.0);

        assert_eq!(audible(&p), [0, 1, 2, 3]);
        p.tracks[all].mute = true;
        assert_eq!(audible(&p), [1]);
        assert_eq!(group_alone(&p, all), [0, 2, 3]);
        assert_eq!(group_alone(&p, some), [0, 3]);
        p.tracks[all].mute = false;
        p.tracks[some].solo = true;
        assert_eq!(audible(&p), [0, 2, 3]);
        p.tracks[some].solo = false;
        p.tracks[1].solo = true;
        assert_eq!(audible(&p), [1]);
        // The master is a group too: of everything.
        p.master.solo = true;
        assert_eq!(audible(&p), [0, 1, 2, 3]);
        p.tracks[all].mute = true;
        assert_eq!(audible(&p), [1]);
        (p.tracks[all].mute, p.master.solo) = (false, false);
        p.master.mute = true;
        assert_eq!(audible(&p), [1]);
        p.tracks[1].solo = false;
        assert!(audible(&p).is_empty() && first(&p) == 0.0);
        assert_eq!(group_alone(&p, all), [0, 2, 3]);
        p.master.mute = false;

        // By itself it does not go through its groups.
        let x = tone(1.0);
        let how = Heard {
            tracks: Some(vec![0]),
            ..Heard::all(false)
        };
        let out = Program::new(&p, Path::new(""), |_| Some(x.clone()), &how).render(0.0, 1.0);
        assert!((out[0][i] - x[0][i]).abs() < 1e-5);
        // An echo of a group rings after the end.
        let end = heard(&p)[0].len();
        p.tracks[all].effects = crate::effects::Preset::find("echo").unwrap().effects;
        p.tracks[all].effects.retain(|e| !e.whole());
        assert!(heard(&p)[0].len() > end);
    }

    #[test]
    fn a_mono_master_makes_one_of_left_and_right() {
        let mut p = project();
        p.tracks[0].pan = -1.0;
        let two = heard(&p);
        p.master.stereo = false;
        let one = heard(&p);
        let i = RATE / 4;
        assert!((two[0][i] - two[1][i]).abs() > 0.01);
        assert_eq!(one[0], one[1]);
        assert!((one[0][i] - (two[0][i] + two[1][i]) * 0.5).abs() < 1e-6);
        // Without the master, it is not the master's.
        let x = tone(1.0);
        let how = Heard {
            master: false,
            ..Heard::all(false)
        };
        let out = Program::new(&p, Path::new(""), |_| Some(x.clone()), &how).render(0.0, 1.0);
        assert!((out[0][i] - two[0][i]).abs() < 1e-5);
    }

    #[test]
    fn each_track_and_the_master_say_how_loud_they_are() {
        let mut p = project();
        p.tracks[0].volume_db = -6.0;
        let x = tone(1.0);
        let desk = Desk::new(Program::new(
            &p,
            Path::new(""),
            |_| Some(x.clone()),
            &Heard::all(false),
        ));
        let mut out = vec![vec![0.0; BLOCK]; 2];
        let mut mixer = Mixer::new(desk.clone());
        for i in 0..8 {
            mixer.read((i * BLOCK) as u64, &mut out, BLOCK);
        }
        let all = desk.levels(0, 8 * BLOCK as u64);
        assert_eq!(all.len(), p.tracks.len() + 1);
        let top = x[0][..8 * BLOCK].iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((all[0][0] - top * db_to_amp(-6.0)).abs() < 0.01, "{all:?}");
        assert!(desk.levels(1 << 30, 1 << 31).is_empty());
    }

    #[test]
    fn an_echo_rings_after_the_end_and_a_jump_stops_it() {
        let mut p = project();
        p.tracks[1].effects = crate::effects::Preset::find("echo").unwrap().effects;
        p.tracks[1].effects.retain(|e| !e.whole());
        let out = heard(&p);
        assert!(out[0].len() > RATE * 2);
        assert!(out[0][RATE * 3 / 2..].iter().any(|s| s.abs() > 0.01));

        let x = tone(1.0);
        let desk = Desk::new(Program::new(
            &p,
            Path::new(""),
            |_| Some(x.clone()),
            &Heard::all(false),
        ));
        let mut m = Mixer::new(desk);
        let mut block = vec![vec![0.0; 256]; 2];
        m.read((RATE + 1000) as u64, &mut block, 256);
        m.read((RATE * 3 / 2 + 5) as u64, &mut block, 256);
        assert!(block[0].iter().all(|s| s.abs() < 1e-6));
    }

    #[test]
    fn effects_rest_while_nothing_goes_in_and_nothing_rings() {
        let text =
            "[[effect]]\ntype='delay'\ntime_ms=200\nfeedback=0.5\n\n[[effect]]\ntype='tremolo'";
        let chain = crate::effects::Preset::parse(text).unwrap().effects;
        let rate = RATE as f64;
        let mut strip = Strip::new("", &chain, (1.0, 1.0), false, rate);
        let mut always: Vec<Live> = chain.iter().filter_map(|e| Live::new(e, rate, 2)).collect();
        // A second of sound, a long silence, and a second of sound again.
        let (block, long) = (480, 20 * RATE);
        let sound = |i: usize| i < RATE || i >= long - RATE;
        let wave = |i: usize| {
            if sound(i) {
                (i as f32 * 0.05).sin() * 0.5
            } else {
                0.0
            }
        };
        let mut rested = 0;
        for at in (0..long).step_by(block) {
            let one: Vec<f32> = (at..at + block).map(wave).collect();
            let (mut ours, mut theirs) = (vec![one.clone(); 2], vec![one; 2]);
            let before = strip.silent;
            strip.run(&mut ours, block, (1.0, 1.0), false);
            rested += usize::from(before >= strip.rings && before == strip.silent);
            always.iter_mut().for_each(|l| l.run(&mut theirs, block));
            // What is not run is what would have been silence, and when the sound
            // comes back it is as if it had been run all along; only the wobble of
            // the tremolo was not kept going, so it is the echo that is looked at.
            let far = ours[0].iter().zip(&theirs[0]).map(|(a, b)| (a - b).abs());
            let far = far.fold(0f32, f32::max);
            assert!(far <= SILENCE || at >= long - RATE, "at {at}: {far}");
        }
        // The echo dies in a few seconds, and then it rests until the sound is back.
        let blocks = long / block;
        assert!(
            rested > blocks / 2 && rested < blocks * 9 / 10,
            "{rested} of {blocks}"
        );
        assert_eq!(strip.silent, 0);
        // A jump: it is at rest at once.
        strip.clear();
        assert!(strip.silent >= strip.rings);
    }

    #[test]
    fn only_what_needs_the_whole_sound_is_done_ahead() {
        let mut p = project();
        p.tracks[0].effects = crate::effects::Preset::find("orc").unwrap().effects;
        let all = p.tracks[0].effects.len();
        assert_eq!(p.tracks[0].effects.last().unwrap().kind.key, "normalize");
        assert_eq!(
            Recipe::of(&p, Path::new(""), 0, false).unwrap().chain.len(),
            all
        );
        p.tracks[0].effects.last_mut().unwrap().on = false;
        let ahead = Recipe::of(&p, Path::new(""), 0, false).unwrap().chain.len();
        assert_eq!(ahead, 2, "pitch and drive");
        assert_eq!(rest_of(&p.tracks[0]).len(), all - 2);
        p.tracks[0].effects_on = false;
        assert!(
            Recipe::of(&p, Path::new(""), 0, false)
                .unwrap()
                .chain
                .is_empty()
        );
    }

    /// Not a promise about every computer, only that it is far from the limit.
    #[test]
    #[ignore = "a measure, run by hand with --release"]
    fn sixteen_tracks_with_four_effects_each() {
        let mut p = project();
        for i in 0..16 {
            let name = format!("T{i}");
            p.add_track(&name).unwrap();
            let t = p.tracks.last_mut().unwrap();
            for key in ["eq", "compressor", "delay", "reverb"] {
                let kind = effects::TABLE.iter().find(|k| k.key == key).unwrap();
                t.effects.push(Effect::new(kind));
            }
            let mut c = p.clips[0].clone();
            c.name = name.clone();
            c.track = name;
            p.clips.push(c);
        }
        let x = tone(10.0);
        let program = Program::new(&p, Path::new(""), |_| Some(x.clone()), &Heard::all(false));
        let since = std::time::Instant::now();
        program.render(0.0, 10.0);
        println!("10 s of sound in {:?}", since.elapsed());
    }

    #[test]
    fn a_folder_is_muted_and_alone_for_what_is_in_it() {
        let mut p = Project::default();
        for name in ["kick", "snare", "bass"] {
            p.add_track(name).unwrap();
        }
        let f = p.add_folder("drums").unwrap();
        p.put_in(0, Some(f)).unwrap();
        p.put_in(p.track("snare").unwrap(), p.track("drums"))
            .unwrap();
        let named = |p: &Project| -> Vec<String> {
            let all = audible(p).into_iter();
            all.map(|i| p.tracks[i].name.clone()).collect()
        };
        assert_eq!(named(&p), ["bass", "kick", "snare"]);
        let f = p.track("drums").unwrap();
        p.tracks[f].mute = true;
        assert_eq!(named(&p), ["bass"]);
        (p.tracks[f].mute, p.tracks[f].solo) = (false, true);
        assert_eq!(named(&p), ["kick", "snare"]);
        let snare = p.track("snare").unwrap();
        p.tracks[snare].mute = true;
        assert_eq!(named(&p), ["kick"]);
        // A group in it is heard with what goes to it from outside.
        let g = p.add_group("bus").unwrap();
        p.put_in(g, p.track("drums")).unwrap();
        p.route(p.track("bass").unwrap(), "bus").unwrap();
        assert_eq!(named(&p), ["bass", "kick", "bus"]);
    }

    #[test]
    fn what_is_played_now_goes_through_its_track_and_the_master() {
        let mut p = project();
        p.tracks[0].volume_db = -6.0;
        let wire = Wire::new(Way::of(&p, Path::new(""), 0));
        let mut through = wire.through(RATE as u32);
        let mut heard = || {
            let mut buf = vec![vec![0.5f32; 64]; 2];
            through(&mut buf, 64);
            buf[0][63]
        };
        assert!((heard() - 0.5 * db_to_amp(-6.0)).abs() < 1e-4);
        // The project changes: so does what is heard, within a block.
        p.tracks[0].volume_db = 0.0;
        wire.put(Way::of(&p, Path::new(""), 0));
        assert!((heard() - 0.5).abs() < 1e-4);
        // Another track alone: this one is not heard.
        p.tracks[1].solo = true;
        wire.put(Way::of(&p, Path::new(""), 0));
        assert_eq!(heard(), 0.0);
    }
}
