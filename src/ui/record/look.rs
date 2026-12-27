//! The recording window's colours and small drawn things.
//!
//! This window is looked at from a step away, by somebody who is acting:
//! fewer things, larger, and with more contrast than the analyser's panels.

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::ui::fonts;

pub const BACK: Color32 = Color32::from_rgb(15, 16, 20);
pub const SIDE: Color32 = Color32::from_rgb(20, 21, 26);
pub const CARD: Color32 = Color32::from_rgb(25, 27, 33);
pub const RAISED: Color32 = Color32::from_rgb(40, 43, 52);
pub const HOVER: Color32 = Color32::from_rgb(52, 56, 67);
pub const INK: Color32 = Color32::from_rgb(243, 244, 247);
pub const SOFT: Color32 = Color32::from_rgb(178, 183, 195);
pub const DIM: Color32 = Color32::from_rgb(128, 134, 148);
pub const FAINT: Color32 = Color32::from_rgb(82, 87, 100);
pub const RED: Color32 = Color32::from_rgb(240, 82, 82);
pub const GREEN: Color32 = Color32::from_rgb(98, 208, 140);
pub const AMBER: Color32 = Color32::from_rgb(245, 190, 90);
pub const BLUE: Color32 = Color32::from_rgb(110, 170, 250);

pub mod icon {
    pub const MIC: &str = "\u{f130}";
    pub const DOWN: &str = "\u{f0d7}";
    pub const PLAY: &str = "\u{f04b}";
    pub const STOP: &str = "\u{f04d}";
    pub const HOME: &str = "\u{f048}";
    pub const LOOP: &str = "\u{f01e}";
    pub const DOT: &str = "\u{f111}";
    pub const FOLDER: &str = "\u{f07b}";
    pub const UNDO: &str = "\u{f0e2}";
    pub const REDO: &str = "\u{f01e}";
    pub const PLUS: &str = "\u{f067}";
    pub const MASK: &str = "\u{f1de}";
}

pub fn light(size: f32) -> FontId {
    FontId::new(size, fonts::light())
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// `0:01.250`.
pub fn clock(secs: f64) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// A check mark, drawn: the fonts' own differ in size and height.
pub fn tick(p: &egui::Painter, c: egui::Pos2, r: f32, color: Color32, width: f32) {
    let points = vec![
        c + vec2(-r, r * 0.05),
        c + vec2(-r * 0.25, r * 0.75),
        c + vec2(r, -r * 0.7),
    ];
    p.line(points, Stroke::new(width, color));
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    /// A tool or a switch that is on.
    On,
    Record,
    Keep,
}

pub struct Button<'a> {
    pub text: &'a str,
    pub key: &'a str,
    pub kind: Kind,
    pub enabled: bool,
    pub tall: f32,
    pub tip: &'a str,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str, key: &'a str) -> Self {
        Self {
            text,
            key,
            kind: Kind::Plain,
            enabled: true,
            tall: 28.0,
            tip: "",
        }
    }

    pub fn on(mut self, on: bool) -> Self {
        if on {
            self.kind = Kind::On;
        }
        self
    }

    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    pub fn enabled(mut self, yes: bool) -> Self {
        self.enabled = yes;
        self
    }

    pub fn tall(mut self, tall: f32) -> Self {
        self.tall = tall;
        self
    }

    pub fn tip(mut self, tip: &'a str) -> Self {
        self.tip = tip;
        self
    }

    /// Draws it. True when it is clicked.
    pub fn show(self, ui: &mut Ui) -> bool {
        let big = self.tall > 36.0;
        let ink = match self.kind {
            _ if !self.enabled => FAINT,
            Kind::Plain => INK,
            Kind::Record => Color32::WHITE,
            Kind::On | Kind::Keep => BACK,
        };
        let size = if big { 15.0 } else { fonts::BODY };
        let p = ui.painter();
        let word = p.layout_no_wrap(self.text.to_owned(), FontId::proportional(size), ink);
        let dim = ink.gamma_multiply(0.6);
        let key = p.layout_no_wrap(self.key.to_owned(), mono(size - 2.0), dim);
        let gap = if self.key.is_empty() { 0.0 } else { 7.0 };
        let pad = if big { 20.0 } else { 9.0 };
        let wide = word.size().x + gap + key.size().x;
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, r) = ui.allocate_exact_size(vec2(wide + pad * 2.0, self.tall), sense);
        let hover = self.enabled && r.hovered();
        let back = match self.kind {
            _ if !self.enabled => CARD,
            Kind::Plain if hover => HOVER,
            Kind::Plain => RAISED,
            Kind::On => BLUE,
            Kind::Record => RED,
            Kind::Keep => GREEN,
        };
        let back = if hover || self.kind == Kind::Plain {
            back
        } else {
            back.gamma_multiply(0.92)
        };
        let round = if self.kind == Kind::Record {
            self.tall / 2.0
        } else {
            6.0
        };
        let p = ui.painter();
        p.rect_filled(rect, round, back);
        let left = rect.left() + pad;
        let mid = rect.center().y;
        let key_at = pos2(left + word.size().x + gap, mid - key.size().y / 2.0);
        p.galley(pos2(left, mid - word.size().y / 2.0), word, ink);
        p.galley(key_at, key, dim);
        let r = if self.tip.is_empty() {
            r
        } else {
            r.on_hover_text(self.tip)
        };
        if self.enabled {
            r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        } else {
            false
        }
    }
}

/// A row of a list: a title, something small under it, and a mark when it is
/// the chosen one.
pub fn row(ui: &mut Ui, title: &str, small: &str, on: bool) -> egui::Response {
    let tall = if small.is_empty() { 30.0 } else { 44.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::click());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if on || r.hovered() {
        p.rect_filled(rect, 6.0, if on { RAISED } else { CARD });
    }
    let x = rect.left() + 10.0;
    let y = if small.is_empty() {
        rect.center().y
    } else {
        rect.top() + 15.0
    };
    let body = FontId::proportional(fonts::BODY);
    let color = if on { INK } else { SOFT };
    p.text(pos2(x, y), Align2::LEFT_CENTER, title, body, color);
    if !small.is_empty() {
        let font = FontId::proportional(fonts::SMALL);
        p.text(pos2(x, y + 17.0), Align2::LEFT_CENTER, small, font, DIM);
    }
    if on {
        tick(
            &p,
            pos2(rect.right() - 16.0, rect.center().y),
            4.5,
            BLUE,
            1.8,
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(light(20.0)).color(INK));
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(DIM));
}

/// A level from -60 dB to full, green to red.
pub fn meter(p: &egui::Painter, rect: egui::Rect, level: f32) {
    p.rect_filled(rect, rect.height() / 2.0, Color32::from_rgb(10, 11, 14));
    let db = 20.0 * level.max(1e-6).log10();
    let k = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let color = match db {
        d if d > -3.0 => RED,
        d if d > -12.0 => AMBER,
        _ => GREEN,
    };
    let full = egui::Rect::from_min_size(rect.min, vec2(rect.width() * k, rect.height()));
    if full.width() > 1.0 {
        p.rect_filled(full, rect.height() / 2.0, color);
    }
}
