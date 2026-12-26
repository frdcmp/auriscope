//! `auriscope record SCRIPT.toml` — the window that takes a person through a
//! script, one line at a time.
//!
//! A window of its own rather than a mode of the analyser: whoever records is
//! often not whoever runs the analysis, and needs one big text, one meter and
//! four keys. Everything that is not drawing lives in [`auriscope::session`].

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use auriscope::audio::{DecodedAudio, Engine, decode_file, input, input::Input};
use auriscope::session::{Problem, REPORT, Script, Session, Status, trimmed, voice_channel};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Key, Modifiers, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use egui::text::{LayoutJob, TextWrapping};

use super::fonts;

// This window is looked at from a step away, by somebody who is acting: fewer
// things, larger, and with more contrast than the analyser's panels.
const BACK: Color32 = Color32::from_rgb(15, 16, 20);
const SIDE: Color32 = Color32::from_rgb(20, 21, 26);
const CARD: Color32 = Color32::from_rgb(25, 27, 33);
const RAISED: Color32 = Color32::from_rgb(40, 43, 52);
const HOVER: Color32 = Color32::from_rgb(52, 56, 67);
const INK: Color32 = Color32::from_rgb(243, 244, 247);
const SOFT: Color32 = Color32::from_rgb(178, 183, 195);
const DIM: Color32 = Color32::from_rgb(128, 134, 148);
const FAINT: Color32 = Color32::from_rgb(82, 87, 100);
const RED: Color32 = Color32::from_rgb(240, 82, 82);
const GREEN: Color32 = Color32::from_rgb(98, 208, 140);
const AMBER: Color32 = Color32::from_rgb(245, 190, 90);
const BLUE: Color32 = Color32::from_rgb(110, 170, 250);

/// One bar's worth of sound, in the picture's data.
const BIN_SECS: f64 = 0.01;
/// How much of the past the picture shows while nothing is recorded.
const IDLE_SECS: f64 = 4.0;

/// Kept from before the key was pressed: people start with the key, not after.
const LEAD_SECS: f64 = 0.4;
/// Recorded after the key: the last consonant is still in the room.
const TAIL: Duration = Duration::from_millis(200);
/// Nobody shouts for longer; somebody forgot the key.
const LONGEST: Duration = Duration::from_secs(300);
/// How long the "all done" screen stays before the window closes.
const GOODBYE: Duration = Duration::from_millis(2500);

const HELP: &str = "\
Record a script with the microphone, line by line

Usage: auriscope record SCRIPT.toml [--mic NAME]
       auriscope record SCRIPT.toml --check
       auriscope record --mics

  --mic NAME   part of the microphone's name; left out, the script's or the default one
  --check      read the script and list what is left to record, without a window
  --mics       list the microphones

The recordings and session.json go in the script's `out` folder. When the window
closes, the report is printed. Exit code: 0 everything recorded, 3 something is
left, 1 it did not work. Opened again, it goes on from where it was.";

/// A text in English and in Italian.
type Text = (&'static str, &'static str);

enum Phase {
    Idle,
    Recording {
        since: Instant,
        stop_at: Option<Instant>,
    },
}

struct Recorder {
    session: Session,
    italian: bool,
    at: usize,
    /// The take in front of the person, of the current line.
    take: Option<usize>,
    phase: Phase,
    mic: Result<Input, String>,
    wanted_mic: Option<String>,
    /// What came in and was not recorded, the last [`LEAD_SECS`] of it.
    lead: Vec<f32>,
    buffer: Vec<f32>,
    /// The meter: peak now, falling, and whether it ever touched the top.
    level: f32,
    clipped_at: Option<Instant>,
    engine: Option<Engine>,
    /// The same take, trimmed, with the line's effects on.
    effect: Option<Engine>,
    /// The take's outline, in [`BIN_SECS`] steps.
    shape: Vec<f32>,
    /// The same of what the microphone hears: the last [`IDLE_SECS`], or the
    /// recording so far.
    live: Vec<f32>,
    /// Samples heard that don't fill a step yet.
    rest: Vec<f32>,
    error: Option<String>,
    done_at: Option<Instant>,
    result: Arc<Mutex<Option<bool>>>,
}

fn problem_text(p: Problem) -> Text {
    match p {
        Problem::Silent => ("I heard nothing", "Non ho sentito niente"),
        Problem::Clipped => (
            "Distorted: further from the microphone, or lower its gain",
            "Distorto: più lontano dal microfono, o abbassa il gain",
        ),
        Problem::TooQuiet => (
            "Too quiet: closer, or louder",
            "Troppo piano: più vicino, o più forte",
        ),
        Problem::Noisy => (
            "Noisy: the room is almost as loud as the voice",
            "Rumoroso: la stanza si sente quasi quanto la voce",
        ),
        Problem::TooShort => ("Shorter than asked", "Più corto di quanto chiesto"),
        Problem::TooLong => ("Longer than asked", "Più lungo di quanto chiesto"),
        Problem::CutStart => (
            "The start is cut: press the key, then speak",
            "L'inizio è tagliato: premi il tasto, poi parla",
        ),
        Problem::CutEnd => (
            "The end is cut: finish, then press the key",
            "La fine è tagliata: finisci, poi premi il tasto",
        ),
    }
}

/// Problems that make a take useless; the others are a matter of taste.
fn serious(p: Problem) -> bool {
    matches!(
        p,
        Problem::Silent | Problem::Clipped | Problem::CutStart | Problem::CutEnd
    )
}

impl Recorder {
    fn new(
        cc: &eframe::CreationContext<'_>,
        session: Session,
        mic: Option<String>,
        result: Arc<Mutex<Option<bool>>>,
    ) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        fonts::install(&cc.egui_ctx);
        let italian = session.script.language.to_lowercase().starts_with("it");
        let at = session.next_waiting(0).unwrap_or(0);
        let mut new = Self {
            session,
            italian,
            at,
            take: None,
            phase: Phase::Idle,
            mic: Err(String::new()),
            wanted_mic: mic,
            lead: Vec::new(),
            buffer: Vec::new(),
            level: 0.0,
            clipped_at: None,
            engine: None,
            effect: None,
            shape: Vec::new(),
            live: Vec::new(),
            rest: Vec::new(),
            error: None,
            done_at: None,
            result,
        };
        new.open_mic();
        new
    }

    fn t(&self, text: Text) -> &'static str {
        if self.italian { text.1 } else { text.0 }
    }

    fn open_mic(&mut self) {
        self.lead.clear();
        self.mic = Input::open(self.wanted_mic.as_deref()).map_err(|e| format!("{e:#}"));
        if let Ok(mic) = &self.mic {
            self.session.report.microphone = mic.device_name.clone();
        }
    }

    fn attempt(&mut self, what: Result<()>) {
        self.error = what.err().map(|e| format!("{e:#}"));
    }

    fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Recording { .. })
    }

    /// Takes in what the microphone heard since the last frame.
    fn listen(&mut self) {
        let Ok(mic) = &mut self.mic else { return };
        let (channels, rate) = (mic.channels, mic.sample_rate);
        let recording = matches!(self.phase, Phase::Recording { .. });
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
        let step = (f64::from(rate) * BIN_SECS) as usize * channels;
        let whole = self.rest.len() - self.rest.len() % step.max(1);
        self.live.extend(bins(&self.rest[..whole], rate, channels));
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
            if recording {
                self.finish();
            }
            self.mic = Err(self
                .t(("The microphone went away", "Il microfono si è scollegato"))
                .into());
        }
    }

    fn start(&mut self) {
        if self.mic.is_err() {
            self.open_mic();
            return;
        }
        self.silence();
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

    fn finish(&mut self) {
        self.phase = Phase::Idle;
        let Ok(mic) = &self.mic else { return };
        let (samples, rate) = (voice_channel(&self.buffer, mic.channels), mic.sample_rate);
        self.buffer.clear();
        let done = self.session.add_take(self.at, &samples, rate).map(|_| ());
        if done.is_ok() {
            self.show_take(self.session.report.lines[self.at].takes.len() - 1);
        }
        self.attempt(done);
    }

    fn silence(&mut self) {
        self.engine = None;
        self.effect = None;
    }

    /// The take as the listener will hear it, with the effects of its line.
    fn load_effect(&mut self, audio: &DecodedAudio, take: usize) -> Result<()> {
        let Some(preset) = &self.session.slots[self.at].preset else {
            return Ok(());
        };
        let measure = &self.session.report.lines[self.at].takes[take].measure;
        if measure.voice_secs <= 0.0 {
            return Ok(());
        }
        let rate = audio.sample_rate();
        let channels = preset.apply(&[trimmed(&audio.channels[0], rate, measure)], rate)?;
        let info = audio.info.clone();
        self.effect = Some(Engine::new(Arc::new(DecodedAudio { info, channels }))?);
        Ok(())
    }

    fn show_take(&mut self, take: usize) {
        self.silence();
        self.take = Some(take);
        self.shape.clear();
        let file = &self.session.report.lines[self.at].takes[take].file;
        match decode_file(&self.session.script.out.join(file), &|_| {}) {
            Ok(audio) => {
                self.shape = bins(&audio.channels[0], audio.sample_rate(), 1);
                let effect = self.load_effect(&audio, take);
                self.attempt(effect);
                match Engine::new(audio) {
                    Ok(engine) => self.engine = Some(engine),
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn go(&mut self, to: usize) {
        self.at = to;
        self.take = None;
        self.silence();
        self.shape.clear();
        let entry = &self.session.report.lines[to];
        if entry.status == Status::Kept
            && let Some(take) = entry.kept_take.filter(|t| *t < entry.takes.len())
        {
            self.show_take(take);
        }
    }

    fn go_on(&mut self) {
        match self.session.next_waiting(self.at) {
            Some(next) => self.go(next),
            None => {
                self.silence();
                self.done_at = Some(Instant::now());
            }
        }
    }

    /// Anything with a sound in it can be kept: the rest is the person's call.
    fn usable(&self, take: usize) -> bool {
        let takes = &self.session.report.lines[self.at].takes;
        takes
            .get(take)
            .is_some_and(|t| !t.measure.problems.contains(&Problem::Silent))
    }

    fn keep(&mut self) {
        let Some(take) = self.take.filter(|t| self.usable(*t)) else {
            return;
        };
        let done = self.session.keep(self.at, take);
        let fine = done.is_ok();
        self.attempt(done);
        if fine {
            self.go_on();
        }
    }

    fn skip(&mut self) {
        let done = self.session.skip(self.at);
        let fine = done.is_ok();
        self.attempt(done);
        if fine {
            self.go_on();
        }
    }

    /// Plays the take, or stops it: with its effects, if it has any, or as it
    /// was said.
    fn play(&mut self, original: bool) {
        let (wanted, other) = match &self.effect {
            Some(effect) if !original => (Some(effect), self.engine.as_ref()),
            effect => (self.engine.as_ref(), effect.as_ref()),
        };
        if let Some(other) = other {
            other.pause();
        }
        let Some(engine) = wanted else { return };
        if engine.is_playing() {
            engine.pause();
        } else {
            engine.seek(0);
            engine.play();
        }
    }

    fn record_key(&mut self) {
        match &mut self.phase {
            Phase::Idle => self.start(),
            Phase::Recording { stop_at, .. } => {
                stop_at.get_or_insert(Instant::now() + TAIL);
            }
        }
    }

    /// Read before anything is drawn: the space bar would press the button
    /// that was clicked last.
    fn keys(&mut self, ctx: &egui::Context) {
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
        let (space, enter, p, s) = (
            pressed(Key::Space),
            pressed(Key::Enter),
            pressed(Key::P),
            pressed(Key::S),
        );
        let o = pressed(Key::O);
        let (up, down) = (pressed(Key::ArrowUp), pressed(Key::ArrowDown));
        if space {
            self.record_key();
        } else if self.is_recording() {
            // Every other key waits for the end of the recording.
        } else if enter {
            self.keep();
        } else if p || o {
            self.play(o);
        } else if s {
            self.skip();
        } else if up && self.at > 0 {
            self.go(self.at - 1);
        } else if down && self.at + 1 < self.session.slots.len() {
            self.go(self.at + 1);
        }
    }

    /// `1.2 s`, with the comma where the language wants one.
    fn secs(&self, s: f64) -> String {
        let text = format!("{s:.1} s");
        if self.italian {
            text.replace('.', ",")
        } else {
            text
        }
    }

    /// The lines, by what they say: who reads them has no use for file names.
    fn list(&mut self, ui: &mut Ui) {
        let kept = self.count(Status::Kept);
        let all = self.session.slots.len();
        let title = match (&self.session.script.title, &self.session.script.speaker) {
            (t, s) if t.is_empty() && s.is_empty() => "Auriscope",
            (t, s) if t.is_empty() => s,
            (t, _) => t,
        };
        ui.add_space(8.0);
        ui.label(RichText::new(title).font(light(26.0)).color(INK));
        let text = format!(
            "{kept} {} {all} {}",
            self.t(("of", "di")),
            self.t(("recorded", "registrate"))
        );
        ui.label(RichText::new(text).font(light(14.0)).color(DIM));
        ui.add_space(8.0);
        self.progress(ui);
        ui.add_space(12.0);

        let mut clicked = None;
        let recording = self.is_recording();
        let shown = egui::Id::new("shown");
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for (i, slot) in self.session.slots.iter().enumerate() {
                    let here = i == self.at;
                    let size = vec2(ui.available_width(), 34.0);
                    let (rect, row) = ui.allocate_exact_size(size, Sense::click());
                    let row = row.on_hover_text(&slot.id);
                    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    if here {
                        p.rect_filled(rect, 8.0, RAISED);
                    } else if row.hovered() && !recording {
                        p.rect_filled(rect, 8.0, CARD);
                    }
                    let entry = &self.session.report.lines[i];
                    let dot = pos2(rect.left() + 17.0, rect.center().y);
                    let again = slot.retake.is_some() && !entry.takes.is_empty();
                    match entry.status {
                        Status::Kept => {
                            p.circle_filled(dot, 7.5, GREEN);
                            tick(&p, dot, 3.4, BACK, 1.8);
                        }
                        Status::Skipped => {
                            p.hline(dot.x - 5.0..=dot.x + 5.0, dot.y, Stroke::new(2.0, FAINT));
                        }
                        Status::Waiting => {
                            let color = if again {
                                AMBER
                            } else if here {
                                INK
                            } else {
                                FAINT
                            };
                            p.circle_stroke(dot, 6.5, Stroke::new(1.5, color));
                        }
                    }
                    let color = match entry.status {
                        _ if here => INK,
                        Status::Waiting => SOFT,
                        _ => DIM,
                    };
                    let mut job =
                        LayoutJob::simple_singleline(slot.text.clone(), light(15.0), color);
                    job.wrap = TextWrapping::truncate_at_width(rect.width() - 46.0);
                    let galley = p.layout_job(job);
                    let at = pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0);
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
    }

    fn count(&self, status: Status) -> usize {
        let lines = &self.session.report.lines;
        lines.iter().filter(|l| l.status == status).count()
    }

    fn progress(&self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
        let part =
            |k: f32| egui::Rect::from_min_size(rect.min, vec2(rect.width() * k, rect.height()));
        let all = self.session.slots.len() as f32;
        let done = (all as usize - self.count(Status::Waiting)) as f32;
        ui.painter().rect_filled(rect, 2.0, RAISED);
        ui.painter().rect_filled(part(done / all), 2.0, GREEN);
    }

    /// What to say, as large as it fits, and how to say it.
    fn prompt(&self, ui: &Ui, rect: egui::Rect) {
        let slot = &self.session.slots[self.at];
        let waiting = self.session.report.lines[self.at].status == Status::Waiting;
        let p = ui.painter();
        let width = (rect.width() - 48.0).min(1100.0);
        let lay = |text: &str, font: FontId, color: Color32| {
            let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
            job.halign = Align::Center;
            p.layout_job(job)
        };

        // Under the line: the reason for a retake, the mood, the variant.
        let mut below = Vec::new();
        if let Some(why) = slot.retake.as_ref().filter(|_| waiting) {
            let text = format!("{}: {why}", self.t(("Again", "Da rifare")));
            below.push(lay(&text, light(19.0), AMBER));
        }
        if !slot.direction.is_empty() {
            below.push(lay(&slot.direction, light(21.0), SOFT));
        }
        if let Some((i, n)) = slot.variant {
            let mut text = format!(
                "{} {i} {} {n}",
                self.t(("Version", "Versione")),
                self.t(("of", "di"))
            );
            if i > 1 {
                text += self.t((
                    ": the same, but different from the one before",
                    ": la stessa cosa, ma diversa da prima",
                ));
            }
            below.push(lay(&text, light(15.0), DIM));
        }
        const GAP: f32 = 12.0;
        let under: f32 = below.iter().map(|g| g.size().y + GAP).sum();
        let room = rect.height() - under - 24.0;
        // Long texts get smaller letters rather than a scroll bar.
        let text = [84.0, 70.0, 58.0, 48.0, 40.0, 33.0, 27.0, 22.0, 18.0, 15.0]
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

    /// One picture for the level, the length and the voice: what the
    /// microphone hears now, what is being recorded, or the take.
    fn wave(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let slot = &self.session.slots[self.at];
        let take = self
            .take
            .and_then(|t| self.session.report.lines[self.at].takes.get(t))
            .filter(|_| !self.is_recording());
        let bins = if take.is_some() {
            &self.shape
        } else {
            &self.live
        };
        let recording = self.is_recording();
        // Where the voice starts, and how long it is if it is over.
        let voice = match take {
            Some(t) if t.measure.voice_secs > 0.0 => {
                Some((t.measure.voice_start_secs, Some(t.measure.voice_secs)))
            }
            None if recording => onset(bins).map(|at| (at as f64 * BIN_SECS, None)),
            _ => None,
        };
        let long = bins.len() as f64 * BIN_SECS;
        let span = match take {
            Some(_) => long.max(0.5),
            None if recording => {
                let end = slot.max_secs.or(slot.target_secs).unwrap_or(3.0);
                (voice.map_or(LEAD_SECS, |v| v.0) + end * 1.5)
                    .max(2.0)
                    .max(long * 1.1)
            }
            None => IDLE_SECS,
        };

        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 14.0, CARD);
        let inner = rect.shrink2(vec2(18.0, 34.0));
        let x = |s: f64| inner.left() + inner.width() * (s / span) as f32;
        if let (Some((from, _)), Some(min), Some(max)) = (voice, slot.min_secs, slot.max_secs) {
            let zone = egui::Rect::from_x_y_ranges(
                x(from + min)..=x(from + max).min(rect.right()),
                rect.y_range(),
            );
            p.rect_filled(zone, 0.0, GREEN.gamma_multiply(0.10));
            let mark = Stroke::new(1.0, GREEN.gamma_multiply(0.45));
            p.vline(zone.left(), zone.y_range(), mark);
            p.vline(zone.right(), zone.y_range(), mark);
            p.text(
                pos2(zone.center().x, zone.bottom() - 8.0),
                Align2::CENTER_BOTTOM,
                self.t(("end here", "finisci qui")),
                light(12.0),
                GREEN.gamma_multiply(0.8),
            );
        }

        const STEP: f32 = 5.0;
        let bars = (inner.width() / STEP) as usize;
        // Idle, the newest sound is on the right and the rest runs off.
        let shift = if take.is_none() && !recording {
            span - long
        } else {
            0.0
        };
        for i in 0..bars {
            let (from, to) = (
                i as f64 / bars as f64 * span - shift,
                (i + 1) as f64 / bars as f64 * span - shift,
            );
            let at = |s: f64| ((s / BIN_SECS).max(0.0) as usize).min(bins.len());
            let (a, b) = (at(from), at(to).max(at(from) + 1));
            let peak = match bins.get(a..b.min(bins.len())) {
                Some(part) if to > 0.0 => part.iter().fold(0.0f32, |p, v| p.max(*v)),
                _ => 0.0,
            };
            let said = voice.is_some_and(|(start, secs)| {
                from >= start - 0.02 && from <= secs.map_or(long, |secs| start + secs)
            });
            let color = if peak >= 0.999 {
                RED
            } else if said {
                if recording { RED } else { BLUE }
            } else {
                FAINT
            };
            let half = (peak.sqrt() * inner.height() / 2.0).max(1.0);
            let bar = egui::Rect::from_center_size(
                pos2(inner.left() + (i as f32 + 0.5) * STEP, inner.center().y),
                vec2(3.0, half * 2.0),
            );
            p.rect_filled(bar, 1.5, color);
        }

        // Where the playback is; the effect's audio starts at the voice.
        let rate = f64::from(self.session.report.sample_rate.max(1));
        let playing = |e: &Option<Engine>| {
            e.as_ref()
                .filter(|e| e.is_playing())
                .map(|e| e.playhead() as f64 / rate)
        };
        let head = playing(&self.engine)
            .or_else(|| playing(&self.effect).zip(voice).map(|(at, v)| at + v.0));
        if let Some(at) = head.filter(|_| take.is_some()) {
            p.vline(x(at), inner.y_range(), Stroke::new(2.0, INK));
        }

        let top = rect.top() + 18.0;
        if let Some(target) = slot.target_secs {
            p.text(
                pos2(rect.right() - 18.0, top),
                Align2::RIGHT_CENTER,
                format!("{} {}", self.t(("about", "circa")), self.secs(target)),
                light(14.0),
                DIM,
            );
        }
        if !recording {
            self.takes(ui, pos2(rect.left() + 14.0, top));
        }
    }

    /// The takes of this line, to go back to one of them.
    fn takes(&mut self, ui: &mut Ui, at: egui::Pos2) {
        let n = self.session.report.lines[self.at].takes.len();
        if n < 2 {
            return;
        }
        let label = ui.painter().text(
            at + vec2(4.0, 0.0),
            Align2::LEFT_CENTER,
            self.t(("Takes", "Prove")),
            light(14.0),
            DIM,
        );
        // The last ones, if there is no room for all.
        let mut chosen = None;
        for (k, i) in (n.saturating_sub(9)..n).enumerate() {
            let center = pos2(label.right() + 20.0 + k as f32 * 26.0, at.y);
            let rect = egui::Rect::from_center_size(center, vec2(24.0, 22.0));
            let r = ui.interact(rect, ui.id().with(("take", i)), Sense::click());
            let here = self.take == Some(i);
            if here || r.hovered() {
                ui.painter()
                    .rect_filled(rect, 6.0, if here { BLUE } else { RAISED });
            }
            let color = if here { BACK } else { SOFT };
            let text = (i + 1).to_string();
            ui.painter()
                .text(center, Align2::CENTER_CENTER, text, light(14.0), color);
            if r.clicked() {
                chosen = Some(i);
            }
        }
        if let Some(i) = chosen {
            self.show_take(i);
        }
    }

    /// The one sentence that says what is going on, or what to do now.
    fn verdict(&self) -> (String, Color32) {
        if let Err(e) = &self.mic {
            let retry = self.t(("Space to try again", "Spazio per riprovare"));
            return (format!("{e}. {retry}"), RED);
        }
        if let Some(e) = &self.error {
            return (e.clone(), RED);
        }
        if let Phase::Recording { since, .. } = &self.phase {
            if self.is_hot() {
                let text = self.t(("Too loud: a step back", "Troppo forte: un passo indietro"));
                return (text.into(), RED);
            }
            return (self.secs(since.elapsed().as_secs_f64()), INK);
        }
        let takes = &self.session.report.lines[self.at].takes;
        let Some(take) = self.take.and_then(|t| takes.get(t)) else {
            let text = self.t((
                "Press Space, say it, press Space again",
                "Premi Spazio, dilla, premi di nuovo Spazio",
            ));
            return (text.into(), DIM);
        };
        let m = &take.measure;
        if m.problems.is_empty() {
            let text = format!(
                "{}  ·  {}",
                self.t(("Good", "Va bene")),
                self.secs(m.voice_secs)
            );
            return (text, GREEN);
        }
        // The worst thing first, and only that: one thing to fix at a time.
        let worst = m.problems.iter().find(|p| serious(**p));
        let color = if worst.is_some() { RED } else { AMBER };
        let what = self.t(problem_text(*worst.unwrap_or(&m.problems[0])));
        let long = matches!(m.problems[0], Problem::TooLong | Problem::TooShort);
        let text = if worst.is_none() && long {
            format!("{what}  ·  {}", self.secs(m.voice_secs))
        } else {
            what.into()
        };
        (text, color)
    }

    fn is_hot(&self) -> bool {
        self.clipped_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    }

    /// The round button, with a halo as wide as the voice is loud.
    fn big_button(&mut self, ui: &mut Ui, center: egui::Pos2) {
        const R: f32 = 36.0;
        let rect = egui::Rect::from_center_size(center, vec2(R * 2.0, R * 2.0));
        let r = ui.interact(rect, ui.id().with("record"), Sense::click());
        let recording = self.is_recording();
        let p = ui.painter();
        let db = 20.0 * self.level.max(1e-6).log10();
        let loud = ((db + 50.0) / 50.0).clamp(0.0, 1.0);
        let halo = if recording || self.is_hot() {
            RED
        } else {
            SOFT
        };
        p.circle_filled(center, R + 5.0 + loud * 18.0, halo.gamma_multiply(0.16));
        p.circle_filled(center, R + 4.0, BACK);
        p.circle_stroke(
            center,
            R + 1.0,
            Stroke::new(2.0, if recording { RED } else { SOFT }),
        );
        let red = if r.hovered() {
            RED
        } else {
            RED.gamma_multiply(0.92)
        };
        if recording {
            let square = egui::Rect::from_center_size(center, vec2(26.0, 26.0));
            p.rect_filled(square, 5.0, red);
        } else {
            p.circle_filled(center, R - 5.0, red);
        }
        let label = match (recording, self.take.is_some()) {
            (true, _) => self.t(("Stop", "Ferma")),
            (_, true) => self.t(("Again", "Rifai")),
            _ => self.t(("Record", "Registra")),
        };
        let below = center + vec2(0.0, R + 36.0);
        let key = self.t(("Space", "Spazio"));
        labelled(ui, below, label, key, INK);
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.record_key();
        }
    }

    fn dock(&mut self, ui: &mut Ui, rect: egui::Rect) {
        const BUTTON: egui::Vec2 = vec2(112.0, 46.0);
        let center = pos2(rect.center().x, rect.top() + 62.0);
        self.big_button(ui, center);

        let idle = !self.is_recording();
        let has_take = idle && self.take.is_some();
        let can_keep = idle && self.take.is_some_and(|t| self.usable(t));
        let place = |slot: f32| {
            let x = center.x
                + slot.signum() * (66.0 + BUTTON.x / 2.0)
                + (slot - slot.signum()) * (BUTTON.x + 10.0);
            egui::Rect::from_center_size(pos2(x, center.y), BUTTON)
        };
        let enter = self.t(("Enter", "Invio"));
        let text = self.t(("Keep", "Tieni"));
        if pill(ui, place(1.0), text, enter, can_keep, Some(GREEN)) {
            self.keep();
        }
        let text = self.t(("Skip", "Salta"));
        if pill(ui, place(2.0), text, "S", idle, None) {
            self.skip();
        }
        let text = self.t(("Listen", "Ascolta"));
        if pill(ui, place(-1.0), text, "P", has_take, None) {
            self.play(false);
        }
        if self.effect.is_some() {
            let text = self.t(("Dry", "Senza effetto"));
            if pill(ui, place(-2.0), text, "O", has_take, None) {
                self.play(true);
            }
        }
    }

    fn stage(&mut self, ui: &mut Ui) {
        let all = ui.max_rect();
        let cut = |top: f32, bottom: f32| egui::Rect::from_x_y_ranges(all.x_range(), top..=bottom);
        let dock = cut(all.bottom() - 172.0, all.bottom());
        let line = cut(dock.top() - 44.0, dock.top());
        let high = (all.height() * 0.26).clamp(110.0, 250.0);
        let wide = (all.width() - 48.0).min(980.0);
        let card = egui::Rect::from_center_size(
            pos2(all.center().x, line.top() - high / 2.0),
            vec2(wide, high),
        );
        self.prompt(ui, cut(all.top() + 12.0, card.top() - 12.0));
        self.wave(ui, card);

        let (text, color) = self.verdict();
        let mut job = LayoutJob::simple(text, light(17.0), color, wide);
        job.halign = Align::Center;
        let galley = ui.painter().layout_job(job);
        let at = pos2(line.center().x, line.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, color);
        self.dock(ui, dock);

        // Small print, out of the way.
        let mut left = String::new();
        let mut color = FAINT;
        if let Ok(mic) = &self.mic {
            left = format!("{}  ·  {} kHz", mic.device_name, mic.sample_rate / 1000);
            if mic.dropped_frames() > 0 {
                left += self.t(("  ·  some audio was lost", "  ·  è stato perso dell'audio"));
                color = RED;
            }
        }
        let p = ui.painter();
        let y = all.bottom() - 10.0;
        let at = pos2(all.left() + 18.0, y);
        p.text(at, Align2::LEFT_BOTTOM, left, light(12.0), color);
        if let Some(preset) = &self.session.slots[self.at].preset {
            let text = format!("{}: {}", self.t(("Effect", "Effetto")), preset.name);
            let at = pos2(all.right() - 18.0, y);
            p.text(at, Align2::RIGHT_BOTTOM, text, light(12.0), FAINT);
        }
    }

    fn goodbye(&self, ui: &Ui) {
        let (p, c) = (ui.painter(), ui.max_rect().center());
        p.circle_filled(c - vec2(0.0, 70.0), 44.0, GREEN);
        tick(p, c - vec2(0.0, 70.0), 19.0, BACK, 6.0);
        let text = self.t(("That was the last one. Thank you!", "Era l'ultima. Grazie!"));
        p.text(
            c + vec2(0.0, 20.0),
            Align2::CENTER_CENTER,
            text,
            light(40.0),
            INK,
        );
        let text = format!(
            "{} {}",
            self.count(Status::Kept),
            self.t(("lines recorded", "battute registrate"))
        );
        p.text(
            c + vec2(0.0, 66.0),
            Align2::CENTER_CENTER,
            text,
            light(18.0),
            DIM,
        );
    }
}

fn light(size: f32) -> FontId {
    FontId::new(size, fonts::light())
}

/// A check mark, drawn: the fonts' own differ in size and height.
fn tick(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32, width: f32) {
    let points = vec![
        c + vec2(-r, r * 0.05),
        c + vec2(-r * 0.25, r * 0.75),
        c + vec2(r, -r * 0.7),
    ];
    p.line(points, Stroke::new(width, color));
}

/// A word and its key, side by side and centred.
fn labelled(ui: &Ui, center: egui::Pos2, text: &str, key: &str, color: Color32) {
    let p = ui.painter();
    let word = p.layout_no_wrap(text.to_owned(), light(15.0), color);
    let cap = p.layout_no_wrap(key.to_owned(), light(12.0), color.gamma_multiply(0.75));
    let cap_width = cap.size().x + 12.0;
    let left = center.x - (word.size().x + 8.0 + cap_width) / 2.0;
    let word_width = word.size().x;
    p.galley(pos2(left, center.y - word.size().y / 2.0), word, color);
    let frame = egui::Rect::from_min_size(
        pos2(left + word_width + 8.0, center.y - 9.0),
        vec2(cap_width, 18.0),
    );
    let line = Stroke::new(1.0, color.gamma_multiply(0.35));
    p.rect_stroke(frame, 5.0, line, egui::StrokeKind::Inside);
    p.galley(frame.center() - cap.size() / 2.0, cap, color);
}

/// A button with its key under the word. True when it is clicked.
fn pill(ui: &Ui, rect: egui::Rect, text: &str, key: &str, on: bool, fill: Option<Color32>) -> bool {
    let sense = if on { Sense::click() } else { Sense::hover() };
    let r = ui.interact(rect, ui.id().with(("pill", key)), sense);
    let hover = on && r.hovered();
    let (back, ink) = match (on, fill) {
        (false, _) => (CARD, FAINT),
        (_, Some(c)) if hover => (c, BACK),
        (_, Some(c)) => (c.gamma_multiply(0.9), BACK),
        _ if hover => (HOVER, INK),
        _ => (RAISED, INK),
    };
    let p = ui.painter();
    p.rect_filled(rect, 12.0, back);
    let up = |y: f32| rect.center() + vec2(0.0, y);
    p.text(up(-8.0), Align2::CENTER_CENTER, text, light(15.0), ink);
    let dim = ink.gamma_multiply(0.65);
    p.text(up(11.0), Align2::CENTER_CENTER, key, light(12.0), dim);
    if on {
        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

/// The bin a voice starts in: louder than a room or a key, and not for an
/// instant only.
fn onset(bins: &[f32]) -> Option<usize> {
    bins.windows(3).position(|w| w.iter().all(|v| *v > 0.03))
}

/// The loudest of every [`BIN_SECS`].
fn bins(samples: &[f32], rate: u32, channels: usize) -> Vec<f32> {
    let size = ((f64::from(rate) * BIN_SECS) as usize).max(1) * channels.max(1);
    samples
        .chunks(size)
        .map(|c| c.iter().fold(0.0f32, |p, s| p.max(s.abs())))
        .collect()
}

impl eframe::App for Recorder {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        *self.result.lock().unwrap() = Some(self.session.report.complete);
        let page = egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BACK));
        if let Some(at) = self.done_at {
            page.show(ui, |ui| self.goodbye(ui));
            if at.elapsed() > GOODBYE {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        self.listen();
        if let Phase::Recording { since, stop_at } = &self.phase
            && (since.elapsed() > LONGEST || stop_at.is_some_and(|t| Instant::now() >= t))
        {
            self.finish();
        }
        self.keys(&ctx);
        // Beside a narrow window's text there is no room for the list.
        if ui.max_rect().width() >= 860.0 {
            egui::Panel::left("lines")
                .exact_size(264.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.fill(SIDE).inner_margin(14.0))
                .show(ui, |ui| self.list(ui));
        }
        page.show(ui, |ui| self.stage(ui));
        // The meter moves all the time.
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn on_exit(&mut self) {
        // Closed while speaking: the take is still worth something.
        if self.is_recording() {
            self.listen();
            self.finish();
        }
        self.session.save().ok();
    }
}

struct Options {
    script: Option<String>,
    mic: Option<String>,
    check: bool,
    mics: bool,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut o = Options {
        script: None,
        mic: None,
        check: false,
        mics: false,
    };
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--check" => o.check = true,
            "--mics" => o.mics = true,
            "--mic" => o.mic = Some(args.next().context("--mic: which one?")?.clone()),
            flag if flag.starts_with('-') => anyhow::bail!("{flag}: no such option\n\n{HELP}"),
            _ if o.script.is_some() => anyhow::bail!("one script at a time"),
            path => o.script = Some(path.into()),
        }
    }
    Ok(o)
}

fn run(args: &[String]) -> Result<bool> {
    let o = parse(args)?;
    if o.mics {
        input::devices()?.iter().for_each(|d| println!("{d}"));
        return Ok(true);
    }
    let path = o
        .script
        .with_context(|| format!("which script?\n\n{HELP}"))?;
    let session = Session::open(Script::load(Path::new(&path))?)?;
    if o.check {
        for (slot, entry) in session.slots.iter().zip(&session.report.lines) {
            println!(
                "{:<8} {}  {}",
                format!("{:?}", entry.status).to_lowercase(),
                slot.id,
                slot.text
            );
        }
        return Ok(session.report.complete);
    }
    let report = session.script.out.join(REPORT);
    if session.report.complete {
        println!("{}", std::fs::read_to_string(&report)?);
        return Ok(true);
    }
    let mic = o.mic.or_else(|| session.script.mic.clone());
    let result = Arc::new(Mutex::new(None));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Auriscope · Record")
            .with_app_id("io.github.frdcmp.Auriscope")
            .with_icon(super::icon::window_icon())
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([640.0, 560.0]),
        ..Default::default()
    };
    let shared = result.clone();
    eframe::run_native(
        "Auriscope Record",
        options,
        Box::new(move |cc| Ok(Box::new(Recorder::new(cc, session, mic, shared)))),
    )
    .map_err(|e| anyhow::anyhow!("the window: {e}"))?;
    // Closed before the first line: there may be no report yet.
    println!("{}", std::fs::read_to_string(&report).unwrap_or_default());
    let complete = *result.lock().unwrap();
    Ok(serde_json::from_slice::<auriscope::session::Report>(
        &std::fs::read(&report).unwrap_or_default(),
    )
    .map(|r| r.complete)
    .unwrap_or(complete.unwrap_or(false)))
}

pub fn main(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
