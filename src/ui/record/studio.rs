//! A project or a script, open: the lines, the one being said, its takes and
//! their editor.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use auriscope::audio::{DecodedAudio, Engine, FileInfo, decode_file, input, input::Input};
use auriscope::edit::Edit;
use auriscope::effects;
use auriscope::project;
use auriscope::session::{Problem, Session, Status, automatic, voice_channel};
use eframe::egui::{
    self, Align, Color32, Key, Mesh, Modifiers, RichText, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use egui::text::{LayoutJob, TextWrapping};

use super::look::*;
use super::prefs::Prefs;
use super::wave::{self, Editor, Style};
use crate::ui::util::reveal;

/// One bar of the picture of what is being recorded.
const BIN_SECS: f64 = 0.004;
/// How much of the past the picture shows while nothing is recorded.
const IDLE_SECS: f64 = 4.0;
/// Kept from before the key was pressed: people start with the key, not after.
const LEAD_SECS: f64 = 0.4;
/// Recorded after the key: the last consonant is still in the room.
const TAIL: Duration = Duration::from_millis(200);
/// Nobody shouts for longer; somebody forgot the key.
const LONGEST: Duration = Duration::from_secs(600);
/// How long a test of the microphone is.
const TEST: Duration = Duration::from_secs(3);
/// How long the "all done" screen stays before the window closes.
const GOODBYE: Duration = Duration::from_millis(2500);

/// Narrower than this there is no room for the list of lines.
const WIDE: f32 = 1240.0;

/// What the window should do next.
pub enum Ask {
    Close,
    Projects,
    /// Open this again: its lines changed.
    Again(PathBuf),
}

enum Phase {
    Idle,
    Recording {
        since: Instant,
        stop_at: Option<Instant>,
    },
    Testing(Instant),
}

#[derive(PartialEq, Clone, Copy)]
enum Menu {
    None,
    Mic,
    Voice,
}

/// The finished sound, ready to be heard.
struct Player {
    engine: Engine,
    edit: Edit,
    preset: String,
    dry: bool,
    /// Where in the edit it starts, and how much longer than it the sound is:
    /// an effect may change the speed.
    start: f64,
    times: f64,
    /// Where to stop, and where the playhead goes back to.
    until: f64,
    back: f64,
}

pub struct Studio {
    session: Session,
    path: PathBuf,
    pub prefs: Prefs,
    at: usize,
    take: Option<usize>,
    phase: Phase,
    mic: Result<Input, String>,
    mics: Vec<String>,
    menu: Menu,
    /// What came in and was not recorded, the last [`LEAD_SECS`] of it.
    lead: Vec<f32>,
    buffer: Vec<f32>,
    /// The meter: peak now, falling, and whether it ever touched the top.
    level: f32,
    clipped_at: Option<Instant>,
    /// Lowest and highest of every [`BIN_SECS`] of what the microphone hears.
    live: Vec<(f32, f32)>,
    /// Samples heard that don't fill a step yet.
    rest: Vec<f32>,
    editor: Option<Editor>,
    player: Option<Player>,
    test: Option<Engine>,
    looping: bool,
    /// The kept file is older than its edit.
    stale: bool,
    adding: Option<String>,
    said: Option<(String, Instant)>,
    error: Option<String>,
    done_at: Option<Instant>,
}

fn problem_text(p: Problem) -> &'static str {
    match p {
        Problem::Silent => "I heard nothing",
        Problem::Clipped => "Distorted: further from the microphone, or lower its gain",
        Problem::TooQuiet => "Too quiet: closer, or louder",
        Problem::Noisy => "Noisy: the room is almost as loud as the voice",
        Problem::TooShort => "Shorter than asked",
        Problem::TooLong => "Longer than asked",
        Problem::CutStart => "The start is cut: press the key, then speak",
        Problem::CutEnd => "The end is cut: finish, then press the key",
    }
}

/// Problems that make a take useless; the others are a matter of taste.
fn serious(p: Problem) -> bool {
    use Problem::*;
    matches!(p, Silent | Clipped | CutStart | CutEnd)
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

fn preset_label(name: &str) -> String {
    let mut c = name.chars();
    match c.next() {
        None => "No effect".into(),
        Some(first) => first.to_uppercase().collect::<String>() + &c.as_str().replace('-', " "),
    }
}

impl Studio {
    pub fn new(session: Session, path: PathBuf, prefs: Prefs, mic: Option<String>) -> Self {
        let at = session.next_waiting(0).unwrap_or(0);
        let mut prefs = prefs;
        if let Some(mic) = mic.or_else(|| session.script.mic.clone()) {
            prefs.mic = Some(mic);
        }
        let mut new = Self {
            session,
            path,
            prefs,
            at,
            take: None,
            phase: Phase::Idle,
            mic: Err(String::new()),
            mics: Vec::new(),
            menu: Menu::None,
            lead: Vec::new(),
            buffer: Vec::new(),
            level: 0.0,
            clipped_at: None,
            live: Vec::new(),
            rest: Vec::new(),
            editor: None,
            player: None,
            test: None,
            looping: false,
            stale: false,
            adding: None,
            said: None,
            error: None,
            done_at: None,
        };
        new.open_mic();
        new.go(at);
        new
    }

    fn is_project(&self) -> bool {
        self.session.script.project.is_some()
    }

    /// One sound to edit, with nothing to read: no list and no text.
    fn is_sound(&self) -> bool {
        self.session.script.sound && self.session.slots.len() == 1
    }

    // ---- the microphone ---------------------------------------------------

    fn open_mic(&mut self) {
        self.lead.clear();
        self.rest.clear();
        self.live.clear();
        // The old one is closed first: some cards open only once.
        self.mic = Err(String::new());
        if cfg!(test) {
            self.mic = Err("No microphone in a test".into());
            return;
        }
        self.mic = Input::open(self.prefs.mic.as_deref()).map_err(|e| format!("{e:#}"));
        if let Ok(mic) = &self.mic {
            self.session.report.microphone = mic.device_name.clone();
        }
    }

    fn attempt(&mut self, what: Result<()>) -> bool {
        self.error = what.err().map(|e| format!("{e:#}"));
        self.error.is_none()
    }

    fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    /// Takes in what the microphone heard since the last frame.
    fn listen(&mut self) {
        let Ok(mic) = &mut self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let recording = !matches!(self.phase, Phase::Idle);
        let into = if recording {
            &mut self.buffer
        } else {
            &mut self.lead
        };
        let before = into.len();
        mic.drain(into);
        self.rest.extend_from_slice(&into[before..]);
        let peak = into[before..].iter().fold(0.0f32, |p, s| p.max(s.abs()));
        if !recording {
            let keep = (LEAD_SECS * f64::from(rate)) as usize * channels;
            let extra = self.lead.len().saturating_sub(keep);
            self.lead.drain(..extra);
        }
        let step = ((f64::from(rate) * BIN_SECS) as usize * channels).max(1);
        let whole = self.rest.len() - self.rest.len() % step;
        let edges = |c: &[f32]| {
            c.iter()
                .fold((0.0f32, 0.0f32), |(a, b), s| (a.min(*s), b.max(*s)))
        };
        self.live.extend(self.rest[..whole].chunks(step).map(edges));
        self.rest.drain(..whole);
        if !recording {
            let keep = (IDLE_SECS / BIN_SECS) as usize;
            let extra = self.live.len().saturating_sub(keep);
            self.live.drain(..extra);
        }
        self.level = peak.max(self.level * 0.90);
        if peak >= 0.999 {
            self.clipped_at = Some(Instant::now());
        }
        if mic.failed() {
            // What was said so far is kept.
            if self.is_recording() {
                self.finish();
            }
            self.phase = Phase::Idle;
            self.mic = Err("The microphone went away".into());
        }
    }

    fn start(&mut self) {
        if self.mic.is_err() {
            self.open_mic();
            return;
        }
        self.put_away();
        self.silence();
        self.menu = Menu::None;
        self.error = None;
        self.buffer = std::mem::take(&mut self.lead);
        // The picture starts where the recording does.
        let lead = (LEAD_SECS / BIN_SECS) as usize;
        self.live.drain(..self.live.len().saturating_sub(lead));
        self.phase = Phase::Recording {
            since: Instant::now(),
            stop_at: None,
        };
    }

    /// The channel the person chose, or the one the voice is in.
    fn one_channel(&self, heard: &[f32], channels: usize) -> Vec<f32> {
        match self.prefs.channel.filter(|c| *c < channels) {
            Some(c) => heard.iter().skip(c).step_by(channels).copied().collect(),
            None => voice_channel(heard, channels),
        }
    }

    fn finish(&mut self) {
        self.phase = Phase::Idle;
        let Ok(mic) = &self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let heard = std::mem::take(&mut self.buffer);
        let samples = self.one_channel(&heard, channels);
        let done = self.session.add_take(self.at, &samples, rate).map(|_| ());
        if self.attempt(done) {
            self.show_take(self.session.report.lines[self.at].takes.len() - 1);
        }
    }

    fn end_test(&mut self) {
        self.phase = Phase::Idle;
        let Ok(mic) = &self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let heard = std::mem::take(&mut self.buffer);
        let samples = self.one_channel(&heard, channels);
        if samples.is_empty() {
            return;
        }
        match Engine::new(sound(vec![samples], rate)) {
            Ok(e) => {
                e.play();
                self.test = Some(e);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    // ---- the lines and their takes ----------------------------------------

    fn silence(&mut self) {
        if let (Some(p), Some(e)) = (self.player.take(), &mut self.editor)
            && p.engine.is_playing()
        {
            e.head = p.back;
        }
        self.test = None;
    }

    fn show_take(&mut self, take: usize) {
        self.put_away();
        self.silence();
        self.take = Some(take);
        self.editor = None;
        let found = &self.session.report.lines[self.at].takes[take];
        let edit = found.edit();
        match decode_file(&self.session.script.out.join(&found.file), &|_| {}) {
            Ok(audio) => self.editor = Some(Editor::new(audio, edit, self.prefs.style)),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// Saves an edit that was finished, in the project; the exported file
    /// follows when the line is left.
    fn save_edit(&mut self) {
        let (Some(take), Some(e)) = (self.take, &mut self.editor) else {
            return;
        };
        if !e.take_change() {
            return;
        }
        let saved = self.session.set_edit(self.at, take, Some(&e.edit));
        let entry = &self.session.report.lines[self.at];
        self.stale |= entry.status == Status::Kept && entry.kept_take == Some(take);
        self.attempt(saved);
    }

    /// Before leaving a line: its file follows its edit.
    fn put_away(&mut self) {
        self.save_edit();
        if std::mem::take(&mut self.stale) {
            let done = self.session.remake(self.at);
            self.attempt(done);
        }
    }

    /// Before leaving the session.
    pub fn leave(&mut self) {
        // Closed while speaking: the take is still worth something.
        if self.is_recording() {
            self.listen();
            self.finish();
        }
        self.put_away();
        self.silence();
        self.session.save().ok();
        self.prefs.save();
    }

    /// To a line; past the end is the last one.
    pub fn go(&mut self, to: usize) {
        let to = to.min(self.session.slots.len() - 1);
        self.put_away();
        self.silence();
        self.at = to;
        self.take = None;
        self.editor = None;
        let entry = &self.session.report.lines[to];
        let n = entry.takes.len();
        let kept = entry.kept_take.filter(|t| *t < n);
        // A line that is asked for again starts from an empty page.
        let again = self.session.slots[to].retake.is_some() && entry.status == Status::Waiting;
        if let Some(take) = kept.or(n.checked_sub(1)).filter(|_| !again) {
            self.show_take(take);
        }
    }

    fn go_on(&mut self) {
        match self.session.next_waiting(self.at) {
            Some(next) => self.go(next),
            None if self.is_project() => self.say("Everything is recorded"),
            None => {
                self.silence();
                self.done_at = Some(Instant::now());
            }
        }
    }

    fn say(&mut self, what: &str) {
        self.said = Some((what.to_owned(), Instant::now()));
    }

    /// Anything with a sound in it can be kept: the rest is the person's call.
    fn usable(&self) -> bool {
        let some = |e: &Editor| !e.edit.pieces.is_empty();
        self.take.is_some() && self.editor.as_ref().is_some_and(some)
    }

    fn keep(&mut self, go_on: bool) {
        let Some(take) = self.take.filter(|_| self.usable()) else {
            return;
        };
        self.save_edit();
        self.stale = false;
        let done = self.session.keep(self.at, take);
        if self.attempt(done) {
            if go_on {
                self.go_on();
            } else if let Some(f) = &self.session.report.lines[self.at].file {
                let text = format!("Saved {}", f.display());
                self.say(&text);
            }
        }
    }

    fn skip(&mut self) {
        let done = self.session.skip(self.at);
        if self.attempt(done) {
            self.go_on();
        }
    }

    fn wear(&mut self, preset: &str) {
        self.silence();
        let done = self.session.set_preset(self.at, preset);
        self.stale |= self.session.report.lines[self.at].status == Status::Kept;
        self.attempt(done);
    }

    // ---- listening --------------------------------------------------------

    fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.engine.is_playing())
    }

    /// Plays the edit from the playhead, or the selection; or stops.
    fn play(&mut self, dry: bool) {
        if self.is_playing() {
            if let (Some(p), Some(e)) = (&self.player, &mut self.editor) {
                p.engine.pause();
                e.head = p.back;
            }
            return;
        }
        self.test = None;
        let Some(e) = &self.editor else { return };
        if e.edit.pieces.is_empty() {
            return;
        }
        let preset = self.session.slots[self.at].preset_name.clone();
        let same = |p: &Player| p.edit == e.edit && p.preset == preset && p.dry == dry;
        if !self.player.as_ref().is_some_and(same) {
            self.player = None;
            match self.render(dry) {
                Ok(p) => self.player = Some(p),
                Err(e) => {
                    self.error = Some(format!("{e:#}"));
                    return;
                }
            }
        }
        let (Some(p), Some(e)) = (&mut self.player, &mut self.editor) else {
            return;
        };
        let (start, end) = (e.edit.start(), e.edit.end());
        let (a, b) = match e.range {
            Some((a, b)) if b > start && a < end => (a.max(start), b.min(end)),
            _ if e.head >= start && e.head < end - 0.01 => (e.head, end),
            _ => (start, end),
        };
        let rate = f64::from(e.audio.sample_rate());
        let frame = |t: f64| ((t - p.start) * p.times * rate).max(0.0) as u64;
        p.back = a;
        // To the very end: an echo goes on after the last piece.
        p.until = if b >= end { f64::MAX } else { b };
        let around = if e.range.is_some() {
            (a, b)
        } else {
            (start, end)
        };
        let around = self.looping.then(|| (frame(around.0), frame(around.1)));
        p.engine.shared.set_loop(around);
        p.engine.seek(frame(a));
        p.engine.play();
    }

    fn render(&self, dry: bool) -> Result<Player> {
        let Some(e) = &self.editor else {
            anyhow::bail!("nothing to play");
        };
        let slot = &self.session.slots[self.at];
        let made = self.session.finished(self.at, &e.audio, &e.edit, dry)?;
        let mut times = 1.0;
        for f in slot.preset.iter().flat_map(|p| &p.effects) {
            if f.on && !dry && matches!(f.kind.key, "speed" | "stretch") {
                let at = f.kind.params.iter().position(|p| p.key == "times");
                let by = at.map_or(1.0, |i| f.values[i]);
                // Twice the speed is half the length; stretched twice, double.
                times *= if f.kind.key == "speed" { 1.0 / by } else { by };
            }
        }
        Ok(Player {
            engine: Engine::new(sound(made, e.audio.sample_rate()))?,
            edit: e.edit.clone(),
            preset: slot.preset_name.clone(),
            dry,
            start: e.edit.start(),
            times,
            until: f64::MAX,
            back: 0.0,
        })
    }

    /// The playhead follows what is heard, and goes back when it is over.
    fn follow(&mut self) {
        let (Some(p), Some(e)) = (&self.player, &mut self.editor) else {
            return;
        };
        let rate = f64::from(e.audio.sample_rate().max(1));
        if p.back.is_nan() {
            return;
        }
        if p.engine.is_playing() {
            let t = p.start + p.engine.playhead() as f64 / rate / p.times;
            e.head = t.min(e.edit.end());
            if t >= p.until && !self.looping {
                p.engine.pause();
                e.head = p.back;
                self.over();
            }
        } else {
            e.head = p.back;
            self.over();
        }
    }

    /// Kept for the next time, with nothing more to follow.
    fn over(&mut self) {
        if let Some(p) = &mut self.player {
            p.back = f64::NAN;
        }
    }

    fn record_key(&mut self) {
        match &mut self.phase {
            Phase::Idle => self.start(),
            Phase::Recording { stop_at, .. } => {
                stop_at.get_or_insert(Instant::now() + TAIL);
            }
            Phase::Testing(_) => {}
        }
    }

    /// Read before anything is drawn: the space bar would press the button
    /// that was clicked last.
    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = |k: Key| {
            ctx.input_mut(|i| {
                // A key held down is one press, not many.
                let held = i
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { key, repeat: true, .. } if *key == k));
                i.consume_key(Modifiers::NONE, k) && !held
            })
        };
        let (space, r) = (pressed(Key::Space), pressed(Key::R));
        if self.is_recording() {
            // Every other key waits for the end of the recording.
            if space || r {
                self.record_key();
            }
            return;
        }
        if r {
            self.record_key();
            return;
        }
        if self.menu != Menu::None && pressed(Key::Escape) {
            self.menu = Menu::None;
        }
        if space {
            self.play(false);
        } else if pressed(Key::O) {
            self.play(true);
        } else if pressed(Key::Enter) {
            self.keep(true);
        } else if pressed(Key::N) {
            self.skip();
        } else if pressed(Key::L) {
            self.toggle_loop();
        } else if pressed(Key::Home) {
            self.rewind();
        } else if pressed(Key::ArrowUp) && self.at > 0 {
            self.go(self.at - 1);
        } else if pressed(Key::ArrowDown) && self.at + 1 < self.session.slots.len() {
            self.go(self.at + 1);
        }
        if let Some(e) = &mut self.editor {
            e.keys(ctx);
        }
    }

    fn toggle_loop(&mut self) {
        self.looping = !self.looping;
        if self.is_playing() {
            self.play(false);
        }
    }

    fn rewind(&mut self) {
        self.silence();
        if let Some(e) = &mut self.editor {
            e.head = e.edit.start();
        }
    }

    // ---- drawing ----------------------------------------------------------

    pub fn show(&mut self, ui: &mut Ui) -> Option<Ask> {
        let ctx = ui.ctx().clone();
        let page = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BACK));
        if let Some(at) = self.done_at {
            page.show(ui, |ui| self.goodbye(ui));
            return (at.elapsed() > GOODBYE).then_some(Ask::Close);
        }
        self.listen();
        match &self.phase {
            Phase::Recording { since, stop_at }
                if since.elapsed() > LONGEST || stop_at.is_some_and(|t| Instant::now() >= t) =>
            {
                self.finish();
            }
            Phase::Testing(since) if since.elapsed() > TEST => self.end_test(),
            _ => {}
        }
        self.follow();
        self.keys(&ctx);
        let mut ask = None;
        let plain = |side: egui::Panel| side.resizable(false).show_separator_line(false);
        let only_sound = self.is_sound();
        if !only_sound && ui.max_rect().width() >= WIDE {
            plain(egui::Panel::left("lines").exact_size(250.0))
                .frame(egui::Frame::NONE.fill(SIDE).inner_margin(12.0))
                .show(ui, |ui| ask = self.list(ui));
        }
        plain(egui::Panel::top("head").exact_size(52.0))
            .frame(
                egui::Frame::NONE
                    .fill(BACK)
                    .inner_margin(egui::Margin::symmetric(14, 11)),
            )
            .show(ui, |ui| ask = self.header(ui).or(ask.take()));
        plain(egui::Panel::bottom("dock").exact_size(74.0))
            .frame(
                egui::Frame::NONE
                    .fill(BACK)
                    .inner_margin(egui::Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| self.dock(ui, only_sound));
        if only_sound {
            plain(egui::Panel::right("voice").exact_size(220.0))
                .frame(egui::Frame::NONE.fill(SIDE).inner_margin(12.0))
                .show(ui, |ui| {
                    title(ui, "Voice");
                    ui.add_space(6.0);
                    self.voices(ui);
                });
        }
        page.show(ui, |ui| self.stage(ui, only_sound));
        self.menus(&ctx);
        self.save_edit();
        ask
    }

    fn header(&mut self, ui: &mut Ui) -> Option<Ask> {
        let mut ask = None;
        let idle = matches!(self.phase, Phase::Idle);
        let narrow = ui.available_width() < 1040.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // The microphone: its name, its level, and the list behind it.
            let name = match &self.mic {
                Ok(m) => m.device_name.clone(),
                Err(_) => "No microphone".into(),
            };
            let (rect, r) = ui.allocate_exact_size(vec2(290.0, 28.0), Sense::click());
            let p = ui.painter().with_clip_rect(rect);
            let back = if r.hovered() { HOVER } else { RAISED };
            p.rect_filled(rect, 6.0, back);
            let color = if self.mic.is_ok() { INK } else { RED };
            let text = format!("{}  {name}", icon::MIC);
            let font = egui::FontId::proportional(crate::ui::fonts::BODY);
            let mut job = LayoutJob::simple_singleline(text, font.clone(), color);
            job.wrap = TextWrapping::truncate_at_width(150.0);
            let word = p.layout_job(job);
            let at = pos2(rect.left() + 10.0, rect.center().y - word.size().y / 2.0);
            p.galley(at, word, color);
            let bar = egui::Rect::from_center_size(
                pos2(rect.right() - 74.0, rect.center().y),
                vec2(96.0, 7.0),
            );
            meter(&p, bar, self.level);
            let at = pos2(rect.right() - 14.0, rect.center().y);
            p.text(at, egui::Align2::CENTER_CENTER, icon::DOWN, font, SOFT);
            if r.on_hover_text("Choose the microphone").clicked() && idle {
                self.toggle_menu(Menu::Mic);
            }
            let preset = preset_label(&self.session.slots[self.at].preset_name);
            let text = format!("{}  {preset} {}", icon::MASK, icon::DOWN);
            if !self.is_sound()
                && Button::new(&text, "")
                    .enabled(idle)
                    .tip("The effects on this line")
                    .show(ui)
            {
                self.toggle_menu(Menu::Voice);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if self.is_project() {
                    let text = format!("{}  Projects", icon::FOLDER);
                    if Button::new(&text, "").enabled(idle).show(ui) {
                        ask = Some(Ask::Projects);
                    }
                }
                let Some(e) = &mut self.editor else { return };
                let styles = if narrow { &[][..] } else { &Style::ALL[..] };
                for &(style, name) in styles.iter().rev() {
                    let on = e.style == style;
                    if Button::new(name, "")
                        .on(on)
                        .tip("How the sound is drawn")
                        .show(ui)
                    {
                        e.style = style;
                        self.prefs.style = style;
                        self.prefs.save();
                    }
                }
                ui.add_space(8.0);
                let tip = "Go back to the whole recording";
                if Button::new("Whole take", "")
                    .enabled(idle)
                    .tip(tip)
                    .show(ui)
                {
                    e.whole();
                }
                let found = self.take.map(|t| {
                    let m = &self.session.report.lines[self.at].takes[t].measure;
                    automatic(m)
                });
                let tip = "Cut around the voice, as after recording";
                if Button::new("Auto trim", "").enabled(idle).tip(tip).show(ui)
                    && let Some(edit) = found
                {
                    e.replace(edit);
                }
                let redo = e.can_redo() && idle;
                if Button::new(icon::REDO, "")
                    .enabled(redo)
                    .tip("Redo: Ctrl+Shift+Z")
                    .show(ui)
                {
                    e.redo();
                }
                let undo = e.can_undo() && idle;
                if Button::new(icon::UNDO, "")
                    .enabled(undo)
                    .tip("Undo: Ctrl+Z")
                    .show(ui)
                {
                    e.undo();
                }
            });
        });
        ask
    }

    fn toggle_menu(&mut self, menu: Menu) {
        self.menu = if self.menu == menu { Menu::None } else { menu };
        if self.menu == Menu::Mic {
            self.mics = input::devices().unwrap_or_default();
        }
    }

    fn menus(&mut self, ctx: &egui::Context) {
        let menu = self.menu;
        if menu == Menu::None {
            return;
        }
        let left = if !self.is_sound() && ctx.content_rect().width() >= WIDE {
            264.0
        } else {
            14.0
        };
        let (x, wide) = match menu {
            Menu::Mic => (left, 380.0),
            _ => (left + 296.0, 230.0),
        };
        let area = egui::Area::new(egui::Id::new("menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, 46.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(29, 32, 39))
                    .stroke(Stroke::new(1.0, HOVER))
                    .corner_radius(8.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_width(wide);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        match menu {
                            Menu::Mic => self.mic_menu(ui),
                            _ => self.voices(ui),
                        }
                    });
            });
        // A click outside closes it; on its own button the button does.
        let outside = ctx.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| p.y > 52.0 && !area.response.rect.contains(p))
        });
        if outside && matches!(self.phase, Phase::Idle) {
            self.menu = Menu::None;
        }
    }

    fn mic_menu(&mut self, ui: &mut Ui) {
        let mut wanted = None;
        let here = self.prefs.mic.clone();
        if row(ui, "System default", "", here.is_none()).clicked() {
            wanted = Some(None);
        }
        for name in &self.mics {
            // The preference may be only a part of a name.
            let on = here.as_ref().is_some_and(|h| {
                h == name || self.mic.as_ref().is_ok_and(|m| &m.device_name == name)
            });
            if row(ui, name, "", on).clicked() {
                wanted = Some(Some(name.clone()));
            }
        }
        if let Some(mic) = wanted {
            self.prefs.mic = mic;
            self.prefs.channel = None;
            self.prefs.save();
            self.open_mic();
        }
        ui.add_space(6.0);
        match &self.mic {
            Err(e) => {
                ui.add(egui::Label::new(RichText::new(e).color(RED)).wrap());
            }
            Ok(m) => {
                let (channels, rate) = (m.channels, m.sample_rate);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Channel").color(SOFT));
                    let mut picked = None;
                    let now = self.prefs.channel.filter(|c| *c < channels);
                    let tip = "The one the voice is in";
                    if Button::new("Auto", "").on(now.is_none()).tip(tip).show(ui) {
                        picked = Some(None);
                    }
                    for c in 0..channels.min(4) {
                        let text = (c + 1).to_string();
                        if Button::new(&text, "").on(now == Some(c)).show(ui) {
                            picked = Some(Some(c));
                        }
                    }
                    if let Some(c) = picked {
                        self.prefs.channel = c;
                        self.prefs.save();
                    }
                    note(ui, &format!("{:.1} kHz", f64::from(rate) / 1000.0));
                });
                ui.add_space(4.0);
                let testing = matches!(self.phase, Phase::Testing(_));
                let text = match (&self.phase, &self.test) {
                    (Phase::Testing(t), _) => {
                        let left = TEST.saturating_sub(t.elapsed()).as_secs_f32();
                        format!("Speak… {left:.0}")
                    }
                    (_, Some(e)) if e.is_playing() => "This is how it sounds".into(),
                    _ => "Test: record 3 seconds and listen".to_owned(),
                };
                if Button::new(&text, "").enabled(!testing).show(ui) {
                    self.silence();
                    self.buffer.clear();
                    self.phase = Phase::Testing(Instant::now());
                }
            }
        }
    }

    fn voices(&mut self, ui: &mut Ui) {
        let here = self.session.slots[self.at].preset_name.clone();
        let folder = self.session.script.folder.join("effects");
        let mut names: Vec<String> = vec![String::new()];
        names.extend(effects::BUILT_IN.iter().map(|b| b.0.to_owned()));
        for dir in [Some(folder), effects::user_dir()].into_iter().flatten() {
            names.extend(effects::in_folder(&dir).into_iter().map(|f| f.0));
        }
        if !names.contains(&here) {
            names.push(here.clone());
        }
        let mut seen = std::collections::HashSet::new();
        names.retain(|n| seen.insert(n.clone()));
        egui::ScrollArea::vertical()
            .max_height(480.0)
            .show(ui, |ui| {
                for name in names {
                    let label = preset_label(&name);
                    if row(ui, &label, "", name == here).clicked() && name != here {
                        self.wear(&name);
                    }
                }
            });
    }

    /// The lines, by what they say: who reads them has no use for file names.
    fn list(&mut self, ui: &mut Ui) -> Option<Ask> {
        let mut ask = None;
        let report = &self.session.report;
        let kept = report.lines.iter().filter(|l| l.status == Status::Kept);
        let kept = kept.count();
        let all = self.session.slots.len();
        let file = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let script = &self.session.script;
        let name = match (&script.title, &script.speaker) {
            (t, _) if !t.is_empty() => t.as_str(),
            (_, s) if !s.is_empty() => s,
            _ => &file,
        };
        title(ui, name);
        note(ui, &format!("{kept} of {all} recorded"));
        ui.add_space(8.0);

        let mut clicked = None;
        let recording = !matches!(self.phase, Phase::Idle);
        let shown = egui::Id::new("shown");
        ui.spacing_mut().item_spacing.y = 2.0;
        let room = if self.is_project() { 44.0 } else { 0.0 };
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(ui.available_height() - room)
            .show(ui, |ui| {
                for (i, slot) in self.session.slots.iter().enumerate() {
                    let here = i == self.at;
                    let size = vec2(ui.available_width(), 32.0);
                    let (rect, row) = ui.allocate_exact_size(size, Sense::click());
                    let row = row.on_hover_text(&slot.id);
                    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    if here {
                        p.rect_filled(rect, 6.0, RAISED);
                    } else if row.hovered() && !recording {
                        p.rect_filled(rect, 6.0, CARD);
                    }
                    let entry = &self.session.report.lines[i];
                    let dot = pos2(rect.left() + 15.0, rect.center().y);
                    let again = slot.retake.is_some() && !entry.takes.is_empty();
                    match entry.status {
                        Status::Kept => {
                            p.circle_filled(dot, 7.0, GREEN);
                            tick(&p, dot, 3.2, BACK, 1.8);
                        }
                        Status::Skipped => {
                            p.hline(dot.x - 5.0..=dot.x + 5.0, dot.y, Stroke::new(2.0, FAINT));
                        }
                        Status::Waiting => {
                            let color = match () {
                                () if again => AMBER,
                                () if here => INK,
                                () => FAINT,
                            };
                            p.circle_stroke(dot, 6.0, Stroke::new(1.5, color));
                        }
                    }
                    let color = match entry.status {
                        _ if here => INK,
                        Status::Waiting => SOFT,
                        _ => DIM,
                    };
                    let mut job =
                        LayoutJob::simple_singleline(slot.text.clone(), light(15.0), color);
                    job.wrap = TextWrapping::truncate_at_width(rect.width() - 42.0);
                    let galley = p.layout_job(job);
                    let at = pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0);
                    p.galley(at, galley, color);
                    if here && ui.memory(|m| m.data.get_temp::<usize>(shown)) != Some(i) {
                        row.scroll_to_me(Some(Align::Center));
                        ui.memory_mut(|m| m.data.insert_temp(shown, i));
                    }
                    if row.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        if let Some(i) = clicked.filter(|_| !recording) {
            self.go(i);
        }
        if self.is_project() {
            ui.add_space(8.0);
            ask = self.add_line(ui, recording);
        }
        ask
    }

    fn add_line(&mut self, ui: &mut Ui, recording: bool) -> Option<Ask> {
        let Some(text) = &mut self.adding else {
            let label = format!("{}  Add a line", icon::PLUS);
            if Button::new(&label, "").enabled(!recording).show(ui) {
                self.adding = Some(String::new());
            }
            return None;
        };
        let field = egui::TextEdit::singleline(text)
            .hint_text("What to say, then Enter")
            .desired_width(f32::INFINITY)
            .margin(vec2(8.0, 6.0));
        let r = ui.add(field);
        if !r.lost_focus() {
            r.request_focus();
            return None;
        }
        let text = self.adding.take().unwrap_or_default();
        if text.trim().is_empty() || !ui.input(|i| i.key_pressed(Key::Enter)) {
            return None;
        }
        let done = project::add_line(&self.path, text.trim()).map(|_| ());
        self.attempt(done).then(|| Ask::Again(self.path.clone()))
    }

    /// What to say, as large as it fits, and how to say it.
    fn prompt(&self, ui: &Ui, rect: egui::Rect) {
        let slot = &self.session.slots[self.at];
        let waiting = self.session.report.lines[self.at].status == Status::Waiting;
        let p = ui.painter().with_clip_rect(rect);
        let width = (rect.width() - 48.0).min(1100.0);
        let lay = |text: &str, font: egui::FontId, color: Color32| {
            let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
            job.halign = Align::Center;
            p.layout_job(job)
        };
        // Under the line: the reason for a retake, the mood, the variant.
        let mut below = Vec::new();
        if let Some(why) = slot.retake.as_ref().filter(|_| waiting) {
            below.push(lay(&format!("Again: {why}"), light(18.0), AMBER));
        }
        let mut how = slot.direction.clone();
        if let Some(target) = slot.target_secs {
            let about = format!("about {target:.1} s");
            how = if how.is_empty() {
                about
            } else {
                format!("{how}  ·  {about}")
            };
        }
        if !how.is_empty() {
            below.push(lay(&how, light(17.0), SOFT));
        }
        if let Some((i, n)) = slot.variant {
            let more = if i > 1 {
                ": the same, but different from the one before"
            } else {
                ""
            };
            below.push(lay(&format!("Version {i} of {n}{more}"), light(14.0), DIM));
        }
        const GAP: f32 = 6.0;
        let under: f32 = below.iter().map(|g| g.size().y + GAP).sum();
        let room = rect.height() - under - 8.0;
        // Long texts get smaller letters rather than a scroll bar.
        let text = [70.0, 58.0, 48.0, 40.0, 33.0, 27.0, 22.0, 18.0, 15.0]
            .into_iter()
            .map(|size| lay(&slot.text, light(size), INK))
            .find(|g| g.size().y <= room && (g.rows.len() <= 2 || g.size().y <= room * 0.8))
            .unwrap_or_else(|| lay(&slot.text, light(13.0), INK));
        let mut y = rect.center().y - (text.size().y + under) / 2.0;
        for galley in std::iter::once(text).chain(below) {
            let height = galley.size().y;
            p.galley(pos2(rect.center().x, y), galley, INK);
            y += height + GAP;
        }
    }

    /// What the microphone hears, or what is being recorded.
    fn live(&self, ui: &Ui, rect: egui::Rect) {
        let recording = self.is_recording();
        let slot = &self.session.slots[self.at];
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, Color32::from_rgb(16, 18, 23));
        let long = self.live.len() as f64 * BIN_SECS;
        let voice = self
            .live
            .windows(8)
            .position(|w| w.iter().all(|(a, b)| b.max(-a) > 0.03));
        let (span, from) = if recording {
            let end = slot.max_secs.or(slot.target_secs).unwrap_or(3.0);
            let start = voice.map_or(LEAD_SECS, |v| v as f64 * BIN_SECS);
            ((start + end * 1.5).max(2.0).max(long * 1.1), 0.0)
        } else {
            // The newest sound is on the right and the rest runs off.
            (IDLE_SECS, long - IDLE_SECS)
        };
        let scale = span / f64::from(rect.width().max(1.0));
        let x = |t: f64| rect.left() + ((t - from) / scale) as f32;
        let body = egui::Rect::from_min_max(pos2(rect.left(), rect.top() + wave::TOP), rect.max);
        if recording {
            wave::ruler(&p, rect, 0.0, scale);
            if let (Some(v), Some(min), Some(max)) = (voice, slot.min_secs, slot.max_secs) {
                let v = v as f64 * BIN_SECS;
                let zone = egui::Rect::from_x_y_ranges(x(v + min)..=x(v + max), body.y_range());
                p.rect_filled(zone, 0.0, GREEN.gamma_multiply(0.10));
                let at = pos2(zone.center().x, zone.bottom() - 10.0);
                let green = GREEN.gamma_multiply(0.8);
                p.text(
                    at,
                    egui::Align2::CENTER_BOTTOM,
                    "end here",
                    light(13.0),
                    green,
                );
            }
        }
        let (mid, half) = (body.center().y, body.height() / 2.0 - 6.0);
        let mut mesh = Mesh::default();
        // At most one bar a point: more than that only costs.
        let every = ((scale / BIN_SECS).floor() as usize).max(1);
        for (i, part) in self.live.chunks(every).enumerate() {
            let (a, b) = part
                .iter()
                .fold((0.0f32, 0.0f32), |(a, b), v| (a.min(v.0), b.max(v.1)));
            let left = x((i * every) as f64 * BIN_SECS);
            let right = x(((i + 1) * every) as f64 * BIN_SECS);
            if right < rect.left() {
                continue;
            }
            let color = match () {
                () if b.max(-a) >= 0.999 => AMBER,
                () if recording => RED,
                () => FAINT,
            };
            let bar = egui::Rect::from_min_max(
                pos2(left, mid - (b * half).max(0.5)),
                pos2(right, mid - (a * half).min(-0.5)),
            );
            mesh.add_colored_rect(bar, color);
        }
        p.add(Shape::mesh(mesh));
        if recording {
            p.vline(x(long), body.y_range(), Stroke::new(1.5, RED));
        } else if self.mic.is_ok() {
            let at = pos2(rect.center().x, rect.bottom() - 26.0);
            let text = "Press R, say it, press R again";
            p.text(at, egui::Align2::CENTER_CENTER, text, light(17.0), SOFT);
        }
    }

    fn stage(&mut self, ui: &mut Ui, only_sound: bool) {
        let all = ui.max_rect();
        let cut = |top: f32, bottom: f32| {
            egui::Rect::from_x_y_ranges(all.left() + 14.0..=all.right() - 14.0, top..=bottom)
        };
        let line = cut(all.bottom() - 32.0, all.bottom());
        let mut top = all.top();
        if !only_sound {
            let high = (all.height() * 0.27).clamp(96.0, 210.0);
            self.prompt(ui, cut(top, top + high));
            top += high;
        }
        let recording = self.is_recording();
        let mut stop = false;
        match &mut self.editor {
            Some(e) if !recording => {
                let place = |ui: &mut Ui, r: egui::Rect| {
                    let r = r.shrink2(vec2(8.0, 5.0));
                    let layout = egui::Layout::left_to_right(Align::Center);
                    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(layout));
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui
                };
                let bar = cut(top, top + 38.0);
                let info = cut(bar.bottom(), bar.bottom() + 26.0);
                let small = cut(info.bottom(), info.bottom() + 38.0);
                let main = cut(small.bottom(), line.top());
                let round = egui::CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                };
                ui.painter().rect_filled(bar.union(info), round, CARD);
                let mut tools = place(ui, bar);
                tools.set_clip_rect(bar);
                let before = e.edit.clone();
                e.tools(&mut tools);
                let mut numbers = place(ui, info);
                numbers.set_clip_rect(info);
                e.numbers(&mut numbers);
                e.overview(ui, small);
                let locked = !matches!(self.phase, Phase::Idle) || self.menu != Menu::None;
                stop = e.show(ui, main, locked) || before != e.edit;
            }
            _ => self.live(ui, cut(top, line.top())),
        }
        if stop && self.is_playing() {
            // Without putting the playhead back: the person has just moved it.
            self.player = None;
        }
        let (text, color) = self.verdict();
        let mut job = LayoutJob::simple_singleline(text, light(16.0), color);
        job.wrap = TextWrapping::truncate_at_width(line.width());
        let galley = ui.painter().layout_job(job);
        ui.painter()
            .galley(line.center() - galley.size() / 2.0, galley, color);
    }

    /// The one sentence that says what is going on, or what to do now.
    fn verdict(&self) -> (String, Color32) {
        if let Err(e) = &self.mic
            && self.editor.is_none()
        {
            return (format!("{e}. Press R to try again"), RED);
        }
        if let Some(e) = &self.error {
            return (e.clone(), RED);
        }
        if let Phase::Recording { since, .. } = &self.phase {
            let hot = |t: Instant| t.elapsed() < Duration::from_secs(2);
            if self.clipped_at.is_some_and(hot) {
                return ("Too loud: a step back".into(), RED);
            }
            return (clock(since.elapsed().as_secs_f64()), INK);
        }
        if let Ok(m) = &self.mic
            && m.dropped_frames() > 0
        {
            return ("Some audio was lost".into(), RED);
        }
        if let Some((text, at)) = &self.said
            && at.elapsed() < Duration::from_secs(4)
        {
            return (text.clone(), GREEN);
        }
        let takes = &self.session.report.lines[self.at].takes;
        let Some(take) = self.take.and_then(|t| takes.get(t)) else {
            return (String::new(), DIM);
        };
        let m = &take.measure;
        if self.is_sound() {
            return (String::new(), DIM);
        }
        if m.problems.is_empty() {
            return (format!("Good  ·  {:.1} s", m.voice_secs), GREEN);
        }
        // The worst thing first, and only that: one thing to fix at a time.
        let worst = m.problems.iter().find(|p| serious(**p));
        let color = if worst.is_some() { RED } else { AMBER };
        let what = problem_text(*worst.unwrap_or(&m.problems[0]));
        (what.into(), color)
    }

    fn dock(&mut self, ui: &mut Ui, only_sound: bool) {
        let idle = matches!(self.phase, Phase::Idle);
        let recording = self.is_recording();
        let has = idle && self.usable();
        let all = ui.max_rect();
        let mid = egui::Layout::left_to_right(Align::Center);
        let part = |ui: &mut Ui, layout| {
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(all).layout(layout));
            ui.spacing_mut().item_spacing.x = 8.0;
            ui
        };
        let left = &mut part(ui, mid);
        let now = match (&self.phase, &self.editor) {
            (Phase::Recording { since, .. }, _) => since.elapsed().as_secs_f64(),
            (_, Some(e)) => e.head,
            _ => 0.0,
        };
        let text = RichText::new(clock(now)).font(mono(21.0)).color(INK);
        left.add_sized(vec2(118.0, 40.0), egui::Label::new(text));
        if Button::new(icon::HOME, "")
            .enabled(has)
            .tall(38.0)
            .tip("To the start: Home")
            .show(left)
        {
            self.rewind();
        }
        let text = if self.is_playing() {
            format!("{}  Stop", icon::STOP)
        } else {
            format!("{}  Play", icon::PLAY)
        };
        if Button::new(&text, "Space")
            .enabled(has)
            .tall(38.0)
            .show(left)
        {
            self.play(false);
        }
        let on = self.looping;
        if Button::new(icon::LOOP, "L")
            .enabled(has)
            .on(on)
            .tall(38.0)
            .tip("Play over and over: the selection, or all of it")
            .show(left)
        {
            self.toggle_loop();
        }
        let dressed = self.session.slots[self.at].preset.is_some() && all.width() > 960.0;
        if dressed
            && Button::new("Dry", "O")
                .enabled(has)
                .tall(38.0)
                .tip("Without the effects")
                .show(left)
        {
            self.play(true);
        }

        let right = &mut part(ui, egui::Layout::right_to_left(Align::Center));
        if only_sound {
            let there = self.session.report.lines[self.at].file.clone();
            let export = Button::new("Export", "Enter").kind(Kind::Keep).enabled(has);
            if export.tall(44.0).show(right) {
                self.keep(false);
            }
            if let Some(f) = there
                && Button::new("Show the file", "")
                    .tall(38.0)
                    .enabled(idle)
                    .show(right)
            {
                self.put_away();
                reveal(&self.session.script.out.join(f));
            }
        } else {
            let keep = Button::new("Keep, next", "Enter")
                .kind(Kind::Keep)
                .enabled(has);
            if keep.tall(44.0).show(right) {
                self.keep(true);
            }
            if Button::new("Skip", "N")
                .enabled(idle)
                .tall(38.0)
                .show(right)
            {
                self.skip();
            }
            self.takes(right, idle);
        }

        let text = match recording {
            true => format!("{}  Stop", icon::STOP),
            false => format!("{}  Record", icon::DOT),
        };
        // In the middle, or as near to it as the rest leaves room for.
        let wide = 150.0;
        let (from, to) = (
            left.min_rect().right() + 12.0,
            right.min_rect().left() - 12.0,
        );
        let x = (all.center().x - wide / 2.0).clamp(from, (to - wide).max(from));
        let place = egui::Rect::from_min_size(pos2(x, all.top()), vec2(wide, all.height()));
        let center = &mut ui.new_child(egui::UiBuilder::new().max_rect(place).layout(mid));
        let record = Button::new(&text, "R").kind(Kind::Record).tall(48.0);
        let testing = matches!(self.phase, Phase::Testing(_));
        if record.enabled(!testing).show(center) {
            self.record_key();
        }
    }

    /// The takes of this line, to go back to one of them.
    fn takes(&mut self, ui: &mut Ui, idle: bool) {
        let n = self.session.report.lines[self.at].takes.len();
        if n < 2 {
            return;
        }
        let mut chosen = None;
        ui.add_space(6.0);
        // From the right; the last ones, if there is no room for all.
        for i in (n.saturating_sub(5)..n).rev() {
            let text = (i + 1).to_string();
            let here = self.take == Some(i);
            if Button::new(&text, "").on(here).enabled(idle).show(ui) {
                chosen = Some(i);
            }
        }
        note(ui, "Take");
        if let Some(i) = chosen {
            self.show_take(i);
        }
    }

    fn goodbye(&self, ui: &Ui) {
        let c = ui.max_rect().center();
        let p = ui.painter();
        p.circle_filled(c - vec2(0.0, 60.0), 40.0, GREEN);
        tick(p, c - vec2(0.0, 60.0), 18.0, BACK, 5.0);
        let middle = egui::Align2::CENTER_CENTER;
        p.text(
            c + vec2(0.0, 20.0),
            middle,
            "All done, thank you",
            light(34.0),
            INK,
        );
        let text = "Everything is saved: this window closes by itself";
        p.text(c + vec2(0.0, 60.0), middle, text, light(17.0), DIM);
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
