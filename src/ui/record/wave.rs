//! The waveform editor: one take, its pieces, and the handles on them.

use std::sync::Arc;

use auriscope::analysis::colormap::ColorMap;
use auriscope::analysis::pyramid::WaveformPyramid;
use auriscope::analysis::stft::{Spectrogram, StftParams, ViewParams, render_view};
use auriscope::audio::DecodedAudio;
use auriscope::edit::{Edit, MAX_GAIN, MIN_GAIN, Piece, SHORTEST, STRIP_STEP};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, Key, Mesh, Modifiers, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use super::look::*;

const RULER: f32 = 26.0;
/// The decibels, on the right.
const GUTTER: f32 = 42.0;
/// Pauses longer than this are shortened to it.
const PAUSE: f64 = 0.12;
const UNDOS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Block,
    Wave,
    Spectrum,
}

impl Style {
    pub const ALL: [(Style, &'static str); 3] = [
        (Style::Block, "Blocks"),
        (Style::Wave, "Wave"),
        (Style::Spectrum, "Spectrum"),
    ];

    /// Behind everything, in a piece, the wave, its loud middle.
    fn colors(self) -> [Color32; 4] {
        let c = Color32::from_rgb;
        match self {
            Style::Block => [c(28, 31, 38), c(111, 197, 146), c(18, 42, 30), c(8, 22, 15)],
            Style::Wave => [
                c(16, 18, 23),
                c(22, 32, 47),
                c(90, 146, 224),
                c(175, 208, 255),
            ],
            Style::Spectrum => [
                c(8, 7, 13),
                Color32::BLACK,
                Color32::from_white_alpha(150),
                Color32::TRANSPARENT,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Move,
    Select,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grip {
    Ruler,
    Left,
    Right,
    FadeIn,
    FadeOut,
    Gain,
    Body,
    Nothing,
}

struct Drag {
    grip: Grip,
    from: Pos2,
    at: f64,
    piece: Piece,
    before: Edit,
    moved: bool,
}

pub struct Editor {
    pub audio: Arc<DecodedAudio>,
    pyramid: WaveformPyramid,
    spectrum: Option<egui::TextureHandle>,
    pub edit: Edit,
    pub chosen: usize,
    pub range: Option<(f64, f64)>,
    pub head: f64,
    /// The first second on the screen, and how many there are to a point.
    pub from: f64,
    pub scale: f64,
    fit: bool,
    /// Where the pieces were drawn last.
    pub body: Rect,
    tall: f32,
    pub tool: Tool,
    snap: bool,
    close: bool,
    pub style: Style,
    past: Vec<Edit>,
    future: Vec<Edit>,
    drag: Option<Drag>,
    /// The edit is no longer the one that was saved.
    changed: bool,
}

impl Editor {
    pub fn new(audio: Arc<DecodedAudio>, edit: Edit, style: Style) -> Self {
        Self {
            pyramid: WaveformPyramid::build(&audio.channels),
            audio,
            spectrum: None,
            head: edit.start(),
            edit,
            chosen: 0,
            range: None,
            from: 0.0,
            scale: 0.01,
            fit: true,
            body: Rect::NOTHING,
            tall: 1.0,
            tool: Tool::Move,
            snap: true,
            close: true,
            style,
            past: Vec::new(),
            future: Vec::new(),
            drag: None,
            changed: false,
        }
    }

    fn rate(&self) -> f64 {
        f64::from(self.audio.sample_rate().max(1))
    }

    fn recorded(&self) -> f64 {
        self.audio.frames() as f64 / self.rate()
    }

    fn total(&self) -> f64 {
        self.recorded().max(self.edit.end()).max(0.05)
    }

    /// True once after every finished change, never in the middle of one.
    pub fn take_change(&mut self) -> bool {
        self.drag.is_none() && std::mem::take(&mut self.changed)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    fn remember(&mut self, before: Edit) {
        if before == self.edit {
            return;
        }
        self.past.push(before);
        if self.past.len() > UNDOS {
            self.past.remove(0);
        }
        self.future.clear();
        self.changed = true;
        self.settle();
    }

    fn settle(&mut self) {
        self.chosen = self.chosen.min(self.edit.pieces.len().saturating_sub(1));
    }

    fn change(&mut self, what: impl FnOnce(&mut Edit)) {
        let before = self.edit.clone();
        what(&mut self.edit);
        self.remember(before);
    }

    pub fn undo(&mut self) {
        if let Some(e) = self.past.pop() {
            self.future.push(std::mem::replace(&mut self.edit, e));
            self.changed = true;
            self.settle();
        }
    }

    pub fn redo(&mut self) {
        if let Some(e) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.edit, e));
            self.changed = true;
            self.settle();
        }
    }

    pub fn replace(&mut self, edit: Edit) {
        self.range = None;
        self.change(|e| *e = edit);
    }

    pub fn whole(&mut self) {
        self.replace(Edit::span(0.0, self.recorded(), 0.0));
    }

    fn cut(&mut self, close: bool) {
        if let Some((a, b)) = self.range.take() {
            self.change(|e| e.cut(a, b, close));
            self.head = a;
        }
    }

    fn delete(&mut self) {
        let (close, i) = (self.close, self.chosen);
        if self.range.is_some() {
            self.cut(close);
        } else if self.edit.pieces.len() > 1 {
            self.change(|e| e.remove(i, close));
        }
    }

    fn keep_only(&mut self) {
        if let Some((a, b)) = self.range.take() {
            self.change(|e| e.keep(a, b));
        }
    }

    fn join(&mut self) {
        let i = self.chosen;
        self.change(|e| e.join(i));
    }

    fn split(&mut self, t: f64) {
        let mut new = None;
        self.change(|e| new = e.split(t));
        if let Some(i) = new {
            self.chosen = i;
        }
    }

    fn strip(&mut self) {
        // Quiet is well under the voice, wherever the room is.
        let rate = self.rate();
        let level = |t: f64| -> f32 {
            let (a, b) = ((t * rate) as usize, ((t + STRIP_STEP) * rate) as usize);
            self.audio
                .channels
                .iter()
                .filter_map(|c| c.get(a..b.min(c.len())))
                .flatten()
                .fold(0.0, |p, s| p.max(s.abs()))
        };
        let steps = (self.recorded() / STRIP_STEP) as usize;
        let mut levels: Vec<f32> = (0..steps).map(|i| level(i as f64 * STRIP_STEP)).collect();
        let peak = levels.iter().fold(0.0f32, |p, v| p.max(*v));
        levels.sort_by(f32::total_cmp);
        let room = levels.get(steps / 10).copied().unwrap_or(0.0);
        let limit = (room * 3.0).max(peak * 0.03).min(peak * 0.2);
        let mut e = self.edit.clone();
        if e.strip(PAUSE, |t| level(t) < limit) {
            self.replace(e);
        }
    }

    // ---- keys and buttons -------------------------------------------------

    /// Undo first: the plain Z would be eaten by it.
    pub fn keys(&mut self, ctx: &egui::Context) {
        let command = Modifiers::COMMAND;
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if hit(command | Modifiers::SHIFT, Key::Z) || hit(command, Key::Y) {
            self.redo();
        }
        if hit(command, Key::Z) {
            self.undo();
        }
        let key = |k: Key| hit(Modifiers::NONE, k);
        for (k, tool) in [
            (Key::Num1, Tool::Move),
            (Key::Num2, Tool::Select),
            (Key::Num3, Tool::Split),
        ] {
            if key(k) {
                self.tool = tool;
            }
        }
        if key(Key::Delete) || key(Key::Backspace) {
            self.delete();
        }
        if key(Key::M) {
            self.cut(false);
        }
        if key(Key::T) {
            self.keep_only();
        }
        if key(Key::U) {
            self.join();
        }
        if key(Key::S) {
            self.split(self.head);
        }
        if key(Key::F) {
            self.fit = true;
        }
        if key(Key::Escape) {
            self.range = None;
        }
        // Not every keyboard has a plus of its own.
        let typed = |c: &str| {
            ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Text(t) if t == c))
            })
        };
        if typed("+") || typed("=") {
            self.zoom(1.0 / 1.5, None);
        }
        if typed("-") {
            self.zoom(1.5, None);
        }
    }

    pub fn tools(&mut self, ui: &mut Ui) {
        let some = !self.edit.pieces.is_empty();
        let range = self.range.is_some();
        let next = self.chosen + 1 < self.edit.pieces.len();
        for (tool, text, key, tip) in [
            (
                Tool::Move,
                "Move",
                "1",
                "Drag a piece; its edges, fades and volume",
            ),
            (Tool::Select, "Select", "2", "Drag over a stretch"),
            (
                Tool::Split,
                "Split",
                "3",
                "Click where to cut a piece in two (S: at the playhead)",
            ),
        ] {
            if Button::new(text, key)
                .on(self.tool == tool)
                .tip(tip)
                .show(ui)
            {
                self.tool = tool;
            }
        }
        ui.add_space(8.0);
        let tip = "Bring the next piece up against this one";
        if Button::new("Join", "U").enabled(next).tip(tip).show(ui) {
            self.join();
        }
        let can = range || self.edit.pieces.len() > 1;
        let tip = "Take out the selection, or the chosen piece";
        if Button::new("Delete", "Del").enabled(can).tip(tip).show(ui) {
            self.delete();
        }
        let tip = "Leave silence where the selection is";
        if Button::new("Silence", "M").enabled(range).tip(tip).show(ui) {
            self.cut(false);
        }
        if Button::new("Keep only", "T")
            .enabled(range)
            .tip("Leave only the selection")
            .show(ui)
        {
            self.keep_only();
        }
        let tip = "Shorten every long pause, in one go";
        if Button::new("Remove pauses", "")
            .enabled(some)
            .tip(tip)
            .show(ui)
        {
            self.strip();
        }
        ui.add_space(8.0);
        let tip = "After a cut, what follows moves up";
        if Button::new("Close gaps", "")
            .on(self.close)
            .tip(tip)
            .show(ui)
        {
            self.close = !self.close;
        }
        let tip = "Edges stick to the playhead and to other pieces";
        if Button::new("Snap", "").on(self.snap).tip(tip).show(ui) {
            self.snap = !self.snap;
        }
        ui.add_space(8.0);
        if Button::new("−", "")
            .tip("Zoom out: the wheel does it too")
            .show(ui)
        {
            self.zoom(1.5, None);
        }
        if Button::new("+", "")
            .tip("Zoom in: the wheel does it too")
            .show(ui)
        {
            self.zoom(1.0 / 1.5, None);
        }
        if Button::new("All", "F").tip("Show the whole take").show(ui) {
            self.fit = true;
        }
    }

    /// The chosen piece in numbers.
    pub fn numbers(&self, ui: &mut Ui) {
        let Some(p) = self.edit.pieces.get(self.chosen) else {
            note(
                ui,
                "Nothing is left of this take: undo, or go back to the whole of it",
            );
            return;
        };
        let ms = |s: f64| format!("{:.0} ms", s * 1000.0);
        for (name, value) in [
            ("Start", clock(p.at)),
            ("End", clock(p.end())),
            ("Length", clock(p.secs())),
            ("Fade in", ms(p.fade_in)),
            ("Fade out", ms(p.fade_out)),
            ("Volume", volume(p.gain_db)),
            (
                "Piece",
                format!("{} of {}", self.chosen + 1, self.edit.pieces.len()),
            ),
        ] {
            ui.label(egui::RichText::new(name).small().color(DIM));
            ui.label(egui::RichText::new(value).monospace().color(INK));
            ui.add_space(8.0);
        }
    }

    // ---- the view ---------------------------------------------------------

    /// `by` more seconds to a point, around a place on the screen or the
    /// playhead.
    fn zoom(&mut self, by: f64, around: Option<f64>) {
        let t = around.unwrap_or(self.head);
        let x = (t - self.from) / self.scale;
        // Down to a few samples on the whole screen.
        self.scale = (self.scale * by).clamp(1.0 / self.rate() / 32.0, 60.0);
        self.from = t - x * self.scale;
    }

    fn hold(&mut self, width: f32) {
        let (total, seen) = (self.total(), f64::from(width));
        let most = total * 1.03 / seen;
        if self.fit || self.scale > most {
            self.scale = most;
        }
        self.fit = false;
        let lead = 0.012 * total;
        let last = (total * 1.018 - seen * self.scale).max(-lead);
        self.from = self.from.clamp(-lead, last);
    }

    fn near(&self, t: f64, but: usize) -> f64 {
        if !self.snap {
            return t;
        }
        let others = self.edit.pieces.iter().enumerate();
        let ends = others
            .filter(|(i, _)| *i != but)
            .flat_map(|(_, p)| [p.at, p.end()]);
        ends.chain([self.head, 0.0])
            .filter(|p| (p - t).abs() < 7.0 * self.scale)
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
            .unwrap_or(t)
    }

    fn grip(&self, at: Pos2, body: Rect) -> Grip {
        let t = self.from + f64::from(at.x - body.left()) * self.scale;
        if at.y < body.top() - 10.0 {
            return Grip::Ruler;
        }
        let x = |t: f64| body.left() + ((t - self.from) / self.scale) as f32;
        if let Some(p) = self.edit.pieces.get(self.chosen) {
            let (a, b) = (x(p.at), x(p.end()));
            let near = |x: f32, by: f32| (at.x - x).abs() < by;
            if at.y < body.top() + 9.0 {
                if near(x(p.at + p.fade_in), 9.0) {
                    return Grip::FadeIn;
                }
                if near(x(p.end() - p.fade_out), 9.0) {
                    return Grip::FadeOut;
                }
                if near((a + b) / 2.0, 32.0) {
                    return Grip::Gain;
                }
            }
            if self.tool == Tool::Move {
                // On a piece a few points wide the nearer edge wins.
                let (l, r) = ((at.x - a).abs(), (at.x - b).abs());
                if l < 8.0 && l <= r {
                    return Grip::Left;
                }
                if r < 8.0 {
                    return Grip::Right;
                }
            }
        }
        if self.edit.piece_at(t).is_some() {
            Grip::Body
        } else {
            Grip::Nothing
        }
    }

    fn press(&mut self, at: Pos2, body: Rect) {
        let t = self.from + f64::from(at.x - body.left()) * self.scale;
        let mut grip = self.grip(at, body);
        if matches!(grip, Grip::Body | Grip::Nothing) {
            self.range = None;
            let under = self.edit.piece_at(t);
            if self.tool == Tool::Split {
                self.split(t);
                return;
            }
            if let Some(i) = under {
                self.chosen = i;
            }
            if self.tool == Tool::Select {
                grip = Grip::Nothing;
            }
        }
        if grip == Grip::Ruler {
            self.head = t.clamp(0.0, self.total());
        }
        let Some(piece) = self.edit.pieces.get(self.chosen).copied().or_else(|| {
            // With no piece there is still a playhead to move.
            matches!(grip, Grip::Ruler | Grip::Nothing).then_some(Piece {
                from: 0.0,
                to: 0.0,
                at: 0.0,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
            })
        }) else {
            return;
        };
        self.drag = Some(Drag {
            grip,
            from: at,
            at: t,
            piece,
            before: self.edit.clone(),
            moved: false,
        });
    }

    fn drag_to(&mut self, at: Pos2, body: Rect) {
        let Some(d) = &mut self.drag else { return };
        d.moved |= (at - d.from).length() > 3.0;
        if !d.moved {
            return;
        }
        let (grip, old, start, dy) = (d.grip, d.piece, d.at, at.y - d.from.y);
        let t = self.from + f64::from(at.x - body.left()) * self.scale;
        let by = t - start;
        let (total, recorded, i) = (self.total(), self.recorded(), self.chosen);
        match grip {
            Grip::Ruler => self.head = t.clamp(0.0, total),
            Grip::Nothing if self.tool == Tool::Select => {
                let fix = |t: f64| self.near(t, usize::MAX).clamp(0.0, total);
                let (a, b) = (fix(start.min(t)), fix(start.max(t)));
                self.range = (b - a > SHORTEST).then_some((a, b));
            }
            _ => {}
        }
        let left = match i {
            0 => 0.0,
            _ => self.edit.pieces.get(i - 1).map_or(0.0, Piece::end),
        };
        let right = self.edit.pieces.get(i + 1).map_or(f64::MAX, |p| p.at);
        let edges = (self.near(old.at + by, i), self.near(old.end() + by, i));
        let Some(p) = self.edit.pieces.get_mut(i) else {
            return;
        };
        let least = SHORTEST * 2.0;
        match grip {
            Grip::Left => {
                let lowest = (old.at - old.from).max(left);
                let to = edges.0.clamp(lowest.min(old.at), old.end() - least);
                p.from = old.from + to - old.at;
                p.at = to;
                p.fade_in = old.fade_in.min(p.secs() - old.fade_out).max(0.0);
                p.tidy();
            }
            Grip::Right => {
                let highest = (old.end() + recorded - old.to).min(right);
                let to = edges.1.clamp(old.at + least, highest.max(old.end()));
                p.to = old.to + to - old.end();
                p.fade_out = old.fade_out.min(p.secs() - old.fade_in).max(0.0);
                p.tidy();
            }
            Grip::FadeIn => {
                p.fade_in = (old.fade_in + by).clamp(0.0, old.secs() - old.fade_out);
            }
            Grip::FadeOut => {
                p.fade_out = (old.fade_out - by).clamp(0.0, old.secs() - old.fade_in);
            }
            Grip::Gain => {
                let db = old.gain_db - dy * 0.1;
                p.gain_db = ((db * 2.0).round() / 2.0).clamp(MIN_GAIN, MAX_GAIN);
            }
            Grip::Body => {
                // Whichever end finds something to stick to.
                let free = old.at + by;
                let stuck = if edges.0 == free {
                    edges.1 - old.secs()
                } else {
                    edges.0
                };
                p.at = stuck.clamp(left, (right - old.secs()).max(left));
            }
            Grip::Ruler | Grip::Nothing => {}
        }
    }

    fn release(&mut self) {
        let Some(d) = self.drag.take() else { return };
        if d.moved {
            self.remember(d.before);
        } else if matches!(d.grip, Grip::Body | Grip::Nothing) {
            self.head = d.at.clamp(0.0, self.total());
        }
    }

    /// Draws the take and lets it be edited. True when the person moved the
    /// playhead or changed something, so what is playing has to stop.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, locked: bool) -> bool {
        let plot = Rect::from_min_max(rect.min, pos2(rect.right() - GUTTER, rect.bottom()));
        let body = Rect::from_min_max(
            pos2(plot.left(), plot.top() + RULER + 14.0),
            pos2(plot.right(), plot.bottom() - 8.0),
        );
        self.body = body;
        self.hold(plot.width());
        let r = ui.interact(rect, ui.id().with("wave"), Sense::click_and_drag());
        let (pressed, down, now, scroll, alt) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.latest_pos(),
                i.smooth_scroll_delta,
                i.modifiers.alt,
            )
        });
        let mut touched = false;
        let over = r.hovered() || r.is_pointer_button_down_on();
        if let Some(at) = now.filter(|_| !locked) {
            if pressed && over && plot.contains(at) {
                self.press(at, body);
                touched = true;
            }
            if self.drag.is_some() {
                self.drag_to(at, body);
            }
            if over && r.double_clicked() {
                let grip = self.grip(at, body);
                let i = self.chosen;
                self.change(|e| {
                    let Some(p) = e.pieces.get_mut(i) else { return };
                    match grip {
                        Grip::Gain => p.gain_db = 0.0,
                        Grip::FadeIn => p.fade_in = 0.0,
                        Grip::FadeOut => p.fade_out = 0.0,
                        _ => {}
                    }
                });
            }
        }
        if !down {
            self.release();
        }
        let hover = now.filter(|p| over && plot.contains(*p));
        if let Some(at) = hover {
            let t = self.from + f64::from(at.x - plot.left()) * self.scale;
            if scroll.y != 0.0 && alt {
                self.tall = (self.tall * (scroll.y * 0.005).exp()).clamp(1.0, 60.0);
            } else if scroll.y != 0.0 {
                self.zoom((-f64::from(scroll.y) * 0.005).exp(), Some(t));
            }
            if scroll.x != 0.0 {
                self.from -= f64::from(scroll.x) * self.scale;
            }
            self.hold(plot.width());
        }
        let grip = match (&self.drag, hover) {
            (Some(d), _) => Some(d.grip),
            (None, Some(at)) if !locked => Some(self.grip(at, body)),
            _ => None,
        };
        if let Some(g) = grip {
            ui.ctx().set_cursor_icon(match (g, self.tool) {
                (Grip::Left | Grip::Right | Grip::FadeIn | Grip::FadeOut, _) => {
                    CursorIcon::ResizeHorizontal
                }
                (Grip::Gain, _) => CursorIcon::ResizeVertical,
                (Grip::Ruler, _) => CursorIcon::PointingHand,
                (_, Tool::Select) => CursorIcon::Text,
                (_, Tool::Split) => CursorIcon::Crosshair,
                (Grip::Body, _) if self.drag.is_some() => CursorIcon::Grabbing,
                (Grip::Body, _) => CursorIcon::Grab,
                _ => CursorIcon::Default,
            });
        }
        if self.style == Style::Spectrum && self.spectrum.is_none() {
            self.spectrum = Some(self.look_inside(ui.ctx()));
        }
        self.draw(ui, rect, plot, body, grip);
        touched
    }

    /// The whole take at once, on a strip above the editor.
    pub fn overview(&mut self, ui: &mut Ui, rect: Rect) {
        let r = ui.interact(rect, ui.id().with("overview"), Sense::click_and_drag());
        let wide = f64::from(rect.width());
        let total = self.total();
        let plot = wide - f64::from(GUTTER);
        if r.is_pointer_button_down_on()
            && let Some(at) = r.interact_pointer_pos()
        {
            let t = f64::from(at.x - rect.left()) / wide * total;
            self.from = t - plot * self.scale / 2.0;
            self.hold(plot as f32);
        }
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, Color32::from_rgb(12, 13, 17));
        let x = |t: f64| rect.left() + (t / total * wide) as f32;
        let mut mesh = Mesh::default();
        for piece in &self.edit.pieces {
            let (a, b) = (x(piece.at), x(piece.end()));
            let half = rect.height() / 2.0 - 2.0;
            let mid = rect.center().y;
            self.bars(
                &mut mesh,
                piece,
                (a, b),
                1.0,
                (mid, half),
                0,
                |_, bin, k| (bin.min * k, bin.max * k, Color32::from_rgb(127, 138, 163)),
                |px| f64::from(px - rect.left()) / wide * total,
            );
        }
        p.add(Shape::mesh(mesh));
        let seen = Rect::from_x_y_ranges(
            x(self.from).max(rect.left())..=x(self.from + plot * self.scale).min(rect.right()),
            rect.y_range(),
        );
        p.rect_filled(seen, 0.0, BLUE.gamma_multiply(0.12));
        p.rect_stroke(seen, 0.0, Stroke::new(1.0, BLUE), StrokeKind::Inside);
        p.vline(x(self.head), rect.y_range(), Stroke::new(1.0, RED));
        r.on_hover_cursor(CursorIcon::Grab);
    }

    /// One upright bar per `step` points between two places on the screen.
    #[expect(clippy::too_many_arguments)]
    fn bars(
        &self,
        mesh: &mut Mesh,
        piece: &Piece,
        (left, right): (f32, f32),
        step: f32,
        (mid, half): (f32, f32),
        channel: usize,
        shape: impl Fn(f32, auriscope::analysis::pyramid::Bin, f32) -> (f32, f32, Color32),
        time: impl Fn(f32) -> f64,
    ) {
        let n = ((right - left) / step).ceil().max(0.0) as usize;
        if n == 0 {
            return;
        }
        let rate = self.rate();
        let source = |x: f32| (time(x) - piece.at + piece.from) * rate;
        let end = left + n as f32 * step;
        let samples = &self.audio.channels[channel];
        let bins = self
            .pyramid
            .query(channel, samples, source(left), source(end), n);
        for (i, bin) in bins.into_iter().enumerate() {
            let x = left + i as f32 * step;
            let fade = piece.fade(time(x + step / 2.0)) * piece.gain();
            let (lo, hi, color) = shape(x, bin, fade * self.tall);
            let (top, bottom) = (
                mid - (hi * half).clamp(-half, half),
                mid - (lo * half).clamp(-half, half),
            );
            let low = bottom.max(top + step.min(1.0));
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x, top), pos2((x + step).min(right), low)),
                color,
            );
        }
    }

    fn look_inside(&self, ctx: &egui::Context) -> egui::TextureHandle {
        let rate = self.audio.sample_rate();
        let mono = self.audio.mono();
        let params = StftParams {
            window_size: 1024,
            ..StftParams::default()
        };
        let lut = ColorMap::Inferno.lut(1.0);
        let frames = mono.len() as f64;
        let view = ViewParams {
            start_frame: 0.0,
            end_frame: frames.max(1.0),
            min_hz: 0.0,
            max_hz: (rate as f32 / 2.0).min(14_000.0),
            log_frequency: false,
            db_min: -100.0,
            db_max: -20.0,
        };
        let image = Spectrogram::compute(&mono, rate, params, &|_| {}, &|| false)
            .map(|s| render_view(&s, None, &view, 2048, 384, &lut))
            .unwrap_or_else(|| egui::ColorImage::filled([1, 1], Color32::BLACK));
        ctx.load_texture("take", image, egui::TextureOptions::LINEAR)
    }

    fn wave(&self, p: &egui::Painter, piece: &Piece, x: (f32, f32), body: Rect, ghost: bool) {
        let [_, _, wave, loud] = self.style.colors();
        let wave = match (ghost, self.style) {
            (false, _) => wave,
            (true, Style::Block) => Color32::from_rgb(68, 74, 86),
            (true, _) => Color32::from_rgb(40, 56, 80),
        };
        let step = 1.0 / p.ctx().pixels_per_point();
        let rate = self.rate();
        let time = |px: f32| self.from + f64::from(px - body.left()) * self.scale;
        let lanes = self.audio.channels.len().max(1);
        let high = body.height() / lanes as f32;
        for c in 0..self.audio.channels.len() {
            let mid = body.top() + high * (c as f32 + 0.5);
            let half = high / 2.0 - 3.0;
            if self.scale * rate < 1.5 {
                // Close enough to see the samples: a line through them.
                let first = ((time(x.0) - piece.at + piece.from) * rate)
                    .floor()
                    .max(0.0);
                let last = ((time(x.1) - piece.at + piece.from) * rate).ceil().max(0.0);
                let samples = &self.audio.channels[c];
                let to = (last as usize + 1).min(samples.len());
                let points: Vec<Pos2> = (first as usize..to)
                    .map(|i| {
                        let t = i as f64 / rate - piece.from + piece.at;
                        let y = samples[i] * piece.gain() * piece.fade(t) * self.tall;
                        pos2(
                            body.left() + ((t - self.from) / self.scale) as f32,
                            mid - (y * half).clamp(-half, half),
                        )
                    })
                    .collect();
                if self.scale * rate < 0.16 {
                    for at in &points {
                        p.circle_filled(*at, 2.5, wave);
                    }
                }
                p.add(Shape::line(points, Stroke::new(1.5, wave)));
                continue;
            }
            let mut mesh = Mesh::default();
            self.bars(
                &mut mesh,
                piece,
                x,
                step,
                (mid, half),
                c,
                |_, b, k| (b.min * k, b.max * k, wave),
                time,
            );
            if !ghost && loud != Color32::TRANSPARENT {
                self.bars(
                    &mut mesh,
                    piece,
                    x,
                    step,
                    (mid, half),
                    c,
                    |_, b, k| ((-b.rms).max(b.min) * k, b.rms.min(b.max) * k, loud),
                    time,
                );
            }
            p.add(Shape::mesh(mesh));
        }
    }

    fn draw(&self, ui: &Ui, rect: Rect, plot: Rect, body: Rect, grip: Option<Grip>) {
        let [back, inside, ..] = self.style.colors();
        let all = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        all.rect_filled(rect, 0.0, back);
        let p = all.with_clip_rect(plot.intersect(ui.clip_rect()));
        let x = |t: f64| plot.left() + ((t - self.from) / self.scale) as f32;
        ruler(&p, plot, self.from, self.scale);

        let pieces = &self.edit.pieces;
        // What was cut away stays in sight, faint: it can be pulled back.
        for (i, piece) in pieces.iter().enumerate() {
            let (a, b) = (x(piece.at), x(piece.end()));
            let lowest = match i {
                0 => f32::MIN,
                _ => x(pieces[i - 1].end()),
            };
            let highest = pieces.get(i + 1).map_or(f32::MAX, |n| x(n.at));
            let start = x(piece.at - piece.from).max(lowest).max(plot.left());
            let long = piece.end() + self.recorded() - piece.to;
            let end = x(long).min(highest).min(plot.right());
            let bare = Piece {
                fade_in: 0.0,
                fade_out: 0.0,
                ..*piece
            };
            // Shown past its edges, a piece has no fade there.
            if a > start {
                let left = Piece {
                    from: 0.0,
                    at: piece.at - piece.from,
                    ..bare
                };
                self.wave(&p, &left, (start, a.min(plot.right())), body, true);
            }
            if end > b {
                let right = Piece {
                    to: self.recorded(),
                    ..bare
                };
                self.wave(&p, &right, (b.max(plot.left()), end), body, true);
            }
        }
        for (i, piece) in pieces.iter().enumerate() {
            let (a, b) = (x(piece.at), x(piece.end()));
            let (l, r) = (a.max(plot.left()), b.min(plot.right()));
            if r <= l {
                continue;
            }
            let on = i == self.chosen;
            let part = Rect::from_x_y_ranges(l..=r, body.y_range());
            match &self.spectrum {
                Some(t) if self.style == Style::Spectrum => {
                    let u = |px: f32| {
                        let t = self.from + f64::from(px - plot.left()) * self.scale;
                        ((t - piece.at + piece.from) / self.recorded()) as f32
                    };
                    let uv = Rect::from_min_max(pos2(u(l), 0.0), pos2(u(r), 1.0));
                    p.image(t.id(), part, uv, Color32::WHITE);
                }
                _ => {
                    p.rect_filled(part, 0.0, inside);
                }
            }
            self.wave(&p, piece, (l, r), body, false);
            self.fades(&p, piece, body, (a, b));
            let line = if on {
                Stroke::new(2.0, INK)
            } else {
                Stroke::new(1.0, Color32::from_white_alpha(60))
            };
            let frame = Rect::from_x_y_ranges(a..=b, body.y_range());
            p.rect_stroke(frame, 0.0, line, StrokeKind::Middle);
        }
        if let Some(piece) = pieces.get(self.chosen) {
            self.handles(&p, piece, body, grip);
        }
        if let Some((a, b)) = self.range {
            let r = Rect::from_x_y_ranges(x(a)..=x(b), plot.top() + RULER..=plot.bottom());
            p.rect_filled(r, 0.0, Color32::from_white_alpha(38));
            p.vline(r.left(), r.y_range(), Stroke::new(1.0, INK));
            p.vline(r.right(), r.y_range(), Stroke::new(1.0, INK));
            let at = pos2(r.center().x, body.bottom() - 16.0);
            tag(&p, at, &format!("{:.0} ms", (b - a) * 1000.0), INK);
        }
        let h = x(self.head);
        p.vline(h, plot.top() + 14.0..=plot.bottom(), Stroke::new(1.5, RED));
        p.add(Shape::convex_polygon(
            vec![
                pos2(h - 6.0, plot.top() + 12.0),
                pos2(h + 6.0, plot.top() + 12.0),
                pos2(h, plot.top() + 21.0),
            ],
            RED,
            Stroke::NONE,
        ));
        self.decibels(&all, rect, body);
    }

    fn fades(&self, p: &egui::Painter, piece: &Piece, body: Rect, (a, b): (f32, f32)) {
        let block = self.style == Style::Block;
        let (shade, line) = if block {
            (
                Color32::from_black_alpha(110),
                Color32::from_rgb(14, 32, 22),
            )
        } else {
            (Color32::from_black_alpha(120), AMBER)
        };
        for (fade, from, way) in [(piece.fade_in, a, 1.0f32), (piece.fade_out, b, -1.0)] {
            let wide = (fade / self.scale) as f32;
            if wide < 1.5 {
                continue;
            }
            const N: usize = 32;
            let mut mesh = Mesh::default();
            let mut curve = Vec::with_capacity(N + 1);
            for i in 0..=N {
                let k = i as f32 / N as f32;
                let up = (k * std::f32::consts::FRAC_PI_2).sin();
                let at = pos2(from + way * wide * k, body.bottom() - body.height() * up);
                mesh.colored_vertex(pos2(at.x, body.top()), shade);
                mesh.colored_vertex(at, shade);
                if i > 0 {
                    let v = i as u32 * 2;
                    mesh.add_triangle(v - 2, v - 1, v);
                    mesh.add_triangle(v - 1, v, v + 1);
                }
                curve.push(at);
            }
            p.add(Shape::mesh(mesh));
            p.add(Shape::line(curve, Stroke::new(1.5, line)));
        }
    }

    fn handles(&self, p: &egui::Painter, piece: &Piece, body: Rect, grip: Option<Grip>) {
        let x = |t: f64| body.left() + ((t - self.from) / self.scale) as f32;
        let (a, b, mid) = (x(piece.at), x(piece.end()), body.center().y);
        let lit = |g: Grip, c: Color32| if grip == Some(g) { Color32::WHITE } else { c };
        for (at, g) in [(a, Grip::Left), (b, Grip::Right)] {
            let r = Rect::from_center_size(pos2(at, mid), vec2(9.0, 46.0));
            p.rect_filled(r, 3.0, lit(g, INK));
            for dx in [-1.5, 1.5] {
                p.vline(at + dx, mid - 9.0..=mid + 9.0, Stroke::new(1.0, RAISED));
            }
        }
        let top = body.top();
        for (at, g) in [
            (x(piece.at + piece.fade_in), Grip::FadeIn),
            (x(piece.end() - piece.fade_out), Grip::FadeOut),
        ] {
            let points = vec![
                pos2(at - 7.0, top - 8.0),
                pos2(at + 7.0, top - 8.0),
                pos2(at, top + 5.0),
            ];
            let line = Stroke::new(1.0, BACK);
            p.add(Shape::convex_polygon(points, lit(g, AMBER), line));
        }
        if b - a > 90.0 {
            let text = volume(piece.gain_db);
            tag(p, pos2((a + b) / 2.0, top), &text, lit(Grip::Gain, INK));
        }
    }

    fn decibels(&self, p: &egui::Painter, rect: Rect, body: Rect) {
        let left = rect.right() - GUTTER;
        let strip = Rect::from_min_max(pos2(left, rect.top()), rect.max);
        p.rect_filled(strip, 0.0, SIDE);
        let lanes = self.audio.channels.len().max(1);
        let high = body.height() / lanes as f32;
        for c in 0..lanes {
            let mid = body.top() + high * (c as f32 + 0.5);
            let half = high / 2.0 - 3.0;
            let mut last = f32::MAX;
            for db in [0.0f32, -3.0, -6.0, -12.0, -24.0, -36.0, -48.0] {
                let y = 10.0f32.powf(db / 20.0) * half * self.tall;
                if y > half + 1.0 || y < 13.0 || (db == 0.0 && lanes > 1) || last - y < 12.0 {
                    continue;
                }
                last = y;
                for y in [mid - y, mid + y] {
                    p.hline(left..=left + 4.0, y, Stroke::new(1.0, FAINT));
                    let at = pos2(left + 8.0, y);
                    p.text(at, Align2::LEFT_CENTER, format!("{db:.0}"), mono(9.5), DIM);
                }
            }
            p.text(
                pos2(left + 8.0, mid),
                Align2::LEFT_CENTER,
                "−∞",
                mono(9.5),
                DIM,
            );
        }
    }
}

fn volume(db: f32) -> String {
    if db == 0.0 {
        "0.0 dB".into()
    } else {
        format!("{db:+.1} dB")
    }
}

fn tag(p: &egui::Painter, at: Pos2, text: &str, color: Color32) {
    let word = p.layout_no_wrap(text.to_owned(), mono(10.5), BACK);
    let r = Rect::from_center_size(at, vec2(word.size().x + 14.0, 18.0));
    p.rect_filled(r, 5.0, color);
    p.galley(r.center() - word.size() / 2.0, word, BACK);
}

/// The times along the top, and their lines down the picture.
pub fn ruler(p: &egui::Painter, plot: Rect, from: f64, scale: f64) {
    const STEPS: [f64; 18] = [
        0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0,
        5.0, 10.0, 30.0, 60.0,
    ];
    let step = STEPS
        .into_iter()
        .find(|s| s / scale >= 88.0)
        .unwrap_or(300.0);
    let small = step / 5.0;
    let end = from + f64::from(plot.width()) * scale;
    let mut i = (from / small).floor() as i64;
    while (i as f64) * small < end {
        let t = i as f64 * small;
        let x = plot.left() + ((t - from) / scale) as f32;
        let big = i.rem_euclid(5) == 0;
        let (alpha, y) = if big { (28, 17.0) } else { (11, 22.0) };
        let line = Stroke::new(1.0, Color32::from_white_alpha(alpha));
        p.vline(x, plot.top() + y..=plot.bottom(), line);
        if big && t >= -1e-9 {
            let text = match step {
                s if s >= 1.0 => format!("{}:{:02}", t as u64 / 60, t.round() as u64 % 60),
                s if s >= 0.1 => format!("{t:.1}"),
                s if s >= 0.001 => format!("{:.0} ms", t * 1000.0),
                _ => format!("{:.1} ms", t * 1000.0),
            };
            let at = pos2(x + 5.0, plot.top() + 11.0);
            p.text(at, Align2::LEFT_CENTER, text, mono(10.0), DIM);
        }
        i += 1;
    }
}

pub const TOP: f32 = RULER;
