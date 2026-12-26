//! The effects panel: a preset, its effects one under the other, and the knobs
//! of each.
//!
//! The file on disk is never touched. The effects are worked out on a copy, in
//! the background, a moment after the last change; the views, the levels and
//! the speakers then all show that copy, and the switch at the top goes back
//! to the original at any time.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use auriscope::audio::DecodedAudio;
use auriscope::audio::decoder::write_wav_i16;
use auriscope::effects::{
    self, Band, BandKind, Effect, Preset, TABLE, eq_response_db, in_folder, user_dir,
};
use eframe::egui;
use egui::{Color32, RichText, Sense, Stroke, pos2, vec2};

use super::theme::{ACCENT, BAD, CARD_BG, KEY, SIDE_BG, VAL};
use crate::ui::{App, fonts};

/// How long the knobs have to be still before the sound is made again.
const SETTLE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Effects {
    pub open: bool,
    /// The effects are heard and shown, not the original.
    on: bool,
    preset: Preset,
    /// The file as it is on disk.
    original: Option<Arc<DecodedAudio>>,
    changed: Option<Instant>,
    working: Option<mpsc::Receiver<Result<Arc<DecodedAudio>, String>>>,
    error: Option<String>,
    /// What was saved, and where.
    said: Option<String>,
}

impl Effects {
    /// Another file is open: it starts as it is.
    pub fn new_file(&mut self, audio: Arc<DecodedAudio>) {
        self.original = Some(audio);
        self.on = false;
        self.changed = None;
        self.working = None;
        self.error = None;
    }

    pub fn use_preset(&mut self, preset: Preset) {
        self.preset = preset;
        self.on = true;
        self.said = None;
        self.changed = Some(Instant::now() - SETTLE);
    }

    fn touch(&mut self) {
        self.said = None;
        if self.on {
            self.changed = Some(Instant::now());
        }
    }
}

/// Starts the work when the knobs are still, and takes in its result.
pub fn poll(app: &mut App, ctx: &egui::Context) {
    if let Some(rx) = &app.effects.working {
        match rx.try_recv() {
            Ok(result) => {
                app.effects.working = None;
                match result {
                    // Switched off meanwhile: the original stays.
                    Ok(audio) if app.effects.on => {
                        app.effects.error = None;
                        app.show_instead(audio);
                    }
                    Ok(_) => {}
                    Err(e) => app.effects.error = Some(e),
                }
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(30)),
            Err(mpsc::TryRecvError::Disconnected) => app.effects.working = None,
        }
    }
    let Some(at) = app.effects.changed else {
        return;
    };
    let still = at.elapsed() >= SETTLE && !ctx.input(|i| i.pointer.any_down());
    if !still || app.effects.working.is_some() {
        ctx.request_repaint_after(Duration::from_millis(30));
        return;
    }
    app.effects.changed = None;
    let Some(original) = app.effects.original.clone() else {
        return;
    };
    let preset = app.effects.preset.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let made = processed(&original, &preset).map_err(|e| format!("{e:#}"));
        tx.send(made).ok();
    });
    app.effects.working = Some(rx);
    ctx.request_repaint_after(Duration::from_millis(30));
}

fn processed(original: &DecodedAudio, preset: &Preset) -> Result<Arc<DecodedAudio>> {
    let channels = preset.apply(&original.channels, original.sample_rate())?;
    let mut info = original.info.clone();
    info.frames = channels[0].len();
    Ok(Arc::new(DecodedAudio { info, channels }))
}

pub fn button(app: &mut App, ui: &mut egui::Ui) {
    let text = RichText::new("FX").color(if app.effects.on { ACCENT } else { VAL });
    if ui
        .selectable_label(app.effects.open, text)
        .on_hover_text("Effects, equaliser and presets")
        .clicked()
    {
        app.effects.open = !app.effects.open;
    }
}

pub fn panel(app: &mut App, root: &mut egui::Ui) {
    if !app.effects.open {
        return;
    }
    egui::Panel::left("effects")
        .default_size(320.0)
        .size_range(280.0..=460.0)
        .frame(egui::Frame::NONE.fill(SIDE_BG).inner_margin(10.0))
        .show(root, |ui| {
            head(app, ui);
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| chain(app, ui));
        });
}

fn head(app: &mut App, ui: &mut egui::Ui) {
    let has_file = app.effects.original.is_some();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Effects")
                .family(fonts::bold())
                .size(fonts::HEADING)
                .color(VAL),
        );
        let mut on = app.effects.on;
        let switch = ui
            .add_enabled(has_file, egui::Checkbox::new(&mut on, "On"))
            .on_hover_text("Off: the original, untouched");
        if switch.changed() {
            app.effects.on = on;
            if on {
                app.effects.changed = Some(Instant::now() - SETTLE);
            } else {
                app.effects.changed = None;
                app.effects.working = None;
                if let Some(original) = app.effects.original.clone() {
                    app.show_instead(original);
                }
            }
        }
        if app.effects.working.is_some() {
            ui.spinner();
        }
    });
    ui.horizontal(|ui| {
        ui.menu_button("Presets", |ui| presets_menu(app, ui));
        if ui
            .button("Save")
            .on_hover_text("As one of your presets, under the name below")
            .clicked()
        {
            app.effects.error = None;
            match save(&app.effects.preset) {
                Ok(path) => app.effects.said = Some(format!("Saved: {}", path.display())),
                Err(e) => app.effects.error = Some(format!("{e:#}")),
            }
        }
        if ui
            .add_enabled(has_file, egui::Button::new("Export…"))
            .on_hover_text("The sound with its effects, as a new WAV file")
            .clicked()
        {
            export(app);
        }
    });
    let e = &mut app.effects;
    ui.add(
        egui::TextEdit::singleline(&mut e.preset.name)
            .hint_text("Name of the preset")
            .desired_width(f32::INFINITY),
    );
    ui.add(
        egui::TextEdit::singleline(&mut e.preset.description)
            .hint_text("What it is like")
            .desired_width(f32::INFINITY),
    );
    if let Some(error) = &e.error {
        ui.add(egui::Label::new(RichText::new(error).color(BAD)).wrap());
    }
    if let Some(said) = &e.said {
        ui.add(egui::Label::new(RichText::new(said).small().color(KEY)).wrap());
    }
}

fn presets_menu(app: &mut App, ui: &mut egui::Ui) {
    let mut chosen: Option<Result<Preset>> = None;
    for (_, text) in effects::BUILT_IN {
        if let Ok(p) = Preset::parse(text)
            && ui.button(&p.name).on_hover_text(&p.description).clicked()
        {
            chosen = Some(Ok(p));
        }
    }
    let own = user_dir().map(|d| in_folder(&d)).unwrap_or_default();
    if !own.is_empty() {
        ui.separator();
    }
    for (key, path) in own {
        if ui.button(key).clicked() {
            chosen = Some(Preset::load(&path));
        }
    }
    ui.separator();
    if ui.button("Open a file…").clicked()
        && let Some(path) = rfd::FileDialog::new()
            .add_filter("Preset", &["toml"])
            .set_title("Open a preset")
            .pick_file()
    {
        chosen = Some(Preset::load(&path));
    }
    if ui.button("Empty").clicked() {
        chosen = Some(Ok(Preset::default()));
    }
    match chosen {
        Some(Ok(p)) => {
            app.effects.error = None;
            app.effects.use_preset(p);
            ui.close();
        }
        Some(Err(e)) => {
            app.effects.error = Some(format!("{e:#}"));
            ui.close();
        }
        None => {}
    }
}

/// The file a preset's name becomes: `Cave Guard` is `cave-guard`.
fn file_key(name: &str) -> String {
    let dashed: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let parts: Vec<_> = dashed.split('-').filter(|p| !p.is_empty()).collect();
    parts.join("-")
}

fn save(preset: &Preset) -> Result<PathBuf> {
    let key = file_key(&preset.name);
    if key.is_empty() {
        bail!("give it a name first");
    }
    let Some(dir) = user_dir() else {
        bail!("there is no folder for your presets on this computer");
    };
    let path = dir.join(format!("{key}.toml"));
    preset.save(&path)?;
    Ok(path)
}

fn export(app: &mut App) {
    let Some(original) = app.effects.original.clone() else {
        return;
    };
    let source = original.info.path.clone();
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let key = file_key(&app.effects.preset.name);
    let name = format!("{stem}_{}.wav", if key.is_empty() { "fx" } else { &key });
    let mut dialog = rfd::FileDialog::new()
        .add_filter("WAV", &["wav"])
        .set_title("Export with the effects")
        .set_file_name(name);
    if let Some(dir) = source.parent() {
        dialog = dialog.set_directory(dir);
    }
    let Some(to) = dialog.save_file() else {
        return;
    };
    let same = |a: &Path, b: &Path| {
        a.canonicalize()
            .ok()
            .is_some_and(|a| Some(a) == b.canonicalize().ok())
    };
    let done = if same(&to, &source) {
        Err(anyhow::anyhow!("that is the original: choose another name"))
    } else {
        processed(&original, &app.effects.preset)
            .and_then(|a| write_wav_i16(&to, a.sample_rate(), &a.channels))
    };
    match done {
        Ok(()) => app.effects.said = Some(format!("Exported: {}", to.display())),
        Err(e) => app.effects.error = Some(format!("{e:#}")),
    }
}

/// What a click on an effect's header asks for.
enum Move {
    Up(usize),
    Down(usize),
    Remove(usize),
}

fn chain(app: &mut App, ui: &mut egui::Ui) {
    let rate = app.sample_rate();
    let mut touched = false;
    let mut order = None;
    let count = app.effects.preset.effects.len();
    for (i, effect) in app.effects.preset.effects.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            egui::Frame::NONE
                .fill(CARD_BG)
                .corner_radius(6.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        touched |= ui.checkbox(&mut effect.on, "").changed();
                        ui.label(
                            RichText::new(effect.kind.label)
                                .family(fonts::bold())
                                .color(if effect.on { VAL } else { KEY }),
                        )
                        .on_hover_text(effect.kind.about);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").on_hover_text("Remove").clicked() {
                                order = Some(Move::Remove(i));
                            }
                            let down =
                                ui.add_enabled(i + 1 < count, egui::Button::new("↓").small());
                            if down.on_hover_text("Later").clicked() {
                                order = Some(Move::Down(i));
                            }
                            let up = ui.add_enabled(i > 0, egui::Button::new("↑").small());
                            if up.on_hover_text("Earlier").clicked() {
                                order = Some(Move::Up(i));
                            }
                        });
                    });
                    touched |= match effect.kind.key {
                        "eq" => equaliser(ui, &mut effect.bands, rate),
                        _ => knobs(ui, effect),
                    };
                });
        });
        ui.add_space(6.0);
    }
    let list = &mut app.effects.preset.effects;
    match order {
        Some(Move::Up(i)) => list.swap(i, i - 1),
        Some(Move::Down(i)) => list.swap(i, i + 1),
        Some(Move::Remove(i)) => drop(list.remove(i)),
        None => {}
    }
    touched |= order.is_some();
    ui.menu_button("+ Add an effect", |ui| {
        for kind in TABLE {
            if ui.button(kind.label).on_hover_text(kind.about).clicked() {
                let mut new = Effect::new(kind);
                if kind.key == "eq" {
                    new.bands = starting_bands();
                }
                list.push(new);
                touched = true;
                ui.close();
            }
        }
    });
    if touched {
        // The first effect of an empty chain is meant to be heard.
        if count == 0 && app.effects.original.is_some() {
            app.effects.on = true;
        }
        app.effects.touch();
    }
}

fn knobs(ui: &mut egui::Ui, effect: &mut Effect) -> bool {
    let mut touched = false;
    egui::Grid::new("knobs").num_columns(2).show(ui, |ui| {
        for (p, v) in effect.kind.params.iter().zip(&mut effect.values) {
            // `time_ms` reads better as `time`: the unit is on the number.
            let words: Vec<_> = p.key.split('_').collect();
            let unit_said = words.len() > 1 && !p.unit.is_empty();
            let shown = words[..words.len() - usize::from(unit_said)].join(" ");
            let name = if p.key == "wet" { "mix" } else { &shown };
            ui.label(RichText::new(name).color(KEY));
            let by_ratio = p.min > 0.0 && p.max / p.min >= 50.0;
            let suffix = if p.unit.is_empty() {
                String::new()
            } else {
                format!(" {}", p.unit)
            };
            let digits = if p.max - p.min > 500.0 { 0 } else { 2 };
            let slider = egui::Slider::new(v, p.min..=p.max)
                .logarithmic(by_ratio)
                .max_decimals(digits)
                .suffix(suffix);
            let r = ui.add(slider);
            if r.double_clicked() {
                *v = p.default;
                touched = true;
            }
            touched |= r.changed();
            ui.end_row();
        }
    });
    touched
}

/// A new equaliser: one band for each thing one usually wants from it, all
/// flat but the rumble.
fn starting_bands() -> Vec<Band> {
    let band = |kind, hz| Band {
        kind,
        hz,
        db: 0.0,
        q: 0.7,
    };
    vec![
        band(BandKind::LowCut, 60.0),
        band(BandKind::LowShelf, 160.0),
        band(BandKind::Bell, 1000.0),
        band(BandKind::HighShelf, 6000.0),
    ]
}

const EQ_LOW: f64 = 20.0;
const EQ_HIGH: f64 = 20_000.0;
const EQ_DB: f64 = 18.0;

fn equaliser(ui: &mut egui::Ui, bands: &mut Vec<Band>, rate: f64) -> bool {
    let mut touched = curve(ui, bands, rate);
    let mut gone = None;
    for (i, b) in bands.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}", i + 1))
                        .monospace()
                        .color(ACCENT),
                );
                egui::ComboBox::from_id_salt("kind")
                    .width(86.0)
                    .selected_text(b.kind.label())
                    .show_ui(ui, |ui| {
                        for kind in BandKind::ALL {
                            touched |= ui
                                .selectable_value(&mut b.kind, kind, kind.label())
                                .changed();
                        }
                    });
                let speed = b.hz * 0.01;
                let hz = egui::DragValue::new(&mut b.hz)
                    .range(EQ_LOW..=EQ_HIGH)
                    .speed(speed)
                    .max_decimals(0)
                    .suffix(" Hz");
                touched |= ui.add(hz).changed();
                if !matches!(b.kind, BandKind::LowCut | BandKind::HighCut) {
                    let db = egui::DragValue::new(&mut b.db)
                        .range(-40.0..=40.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .suffix(" dB");
                    touched |= ui.add(db).changed();
                }
                let q = egui::DragValue::new(&mut b.q)
                    .range(0.1..=30.0)
                    .speed(0.02)
                    .max_decimals(2)
                    .prefix("q ");
                touched |= ui.add(q).on_hover_text("Higher is narrower").changed();
                if ui.small_button("✕").clicked() {
                    gone = Some(i);
                }
            });
        });
    }
    if let Some(i) = gone {
        bands.remove(i);
        touched = true;
    }
    if ui.small_button("+ Band").clicked() {
        bands.push(Band {
            kind: BandKind::Bell,
            hz: 1000.0,
            db: 0.0,
            q: 1.0,
        });
        touched = true;
    }
    touched
}

/// The equaliser's curve, with a handle for each band: across is frequency,
/// up and down is gain, the wheel is the width.
fn curve(ui: &mut egui::Ui, bands: &mut [Band], rate: f64) -> bool {
    let mut touched = false;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
    let octaves = (EQ_HIGH / EQ_LOW).log2();
    let x = |hz: f64| rect.left() + rect.width() * ((hz / EQ_LOW).log2() / octaves) as f32;
    let hz_at = |x: f32| EQ_LOW * 2f64.powf(f64::from((x - rect.left()) / rect.width()) * octaves);
    let y =
        |db: f64| rect.center().y - rect.height() * 0.5 * (db.clamp(-EQ_DB, EQ_DB) / EQ_DB) as f32;
    let db_at = |y: f32| f64::from((rect.center().y - y) / (rect.height() * 0.5)) * EQ_DB;
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_rgb(14, 14, 18));
    let line = Stroke::new(1.0, Color32::from_gray(38));
    for hz in [100.0, 1000.0, 10_000.0] {
        p.vline(x(hz), rect.y_range(), line);
        let name = if hz < 1000.0 {
            "100".to_string()
        } else {
            format!("{}k", hz / 1000.0)
        };
        let at = pos2(x(hz) + 3.0, rect.bottom() - 2.0);
        p.text(
            at,
            egui::Align2::LEFT_BOTTOM,
            name,
            egui::FontId::monospace(fonts::RULER),
            Color32::from_gray(90),
        );
    }
    for db in [-12.0, 0.0, 12.0] {
        p.hline(rect.x_range(), y(db), line);
    }
    // Over half the sample rate there is no sound to draw a curve for.
    let end = x((rate * 0.48).min(EQ_HIGH)) - rect.left();
    let points: Vec<_> = (0..=end as usize)
        .map(|i| {
            let x = rect.left() + i as f32;
            pos2(x, y(eq_response_db(bands, rate, hz_at(x))))
        })
        .collect();
    p.add(egui::Shape::line(points, Stroke::new(2.0, ACCENT)));
    for (i, b) in bands.iter_mut().enumerate() {
        let cut = matches!(b.kind, BandKind::LowCut | BandKind::HighCut);
        let at = pos2(x(b.hz), y(if cut { 0.0 } else { b.db }));
        let hit = egui::Rect::from_center_size(at, vec2(18.0, 18.0));
        let r = ui.interact(hit, ui.id().with(("band", i)), Sense::drag());
        if r.dragged()
            && let Some(to) = r.interact_pointer_pos()
        {
            b.hz = hz_at(to.x).clamp(EQ_LOW, EQ_HIGH);
            if !cut {
                b.db = db_at(to.y).clamp(-EQ_DB, EQ_DB);
            }
            touched = true;
        }
        let hot = r.hovered() || r.dragged();
        if hot {
            let turn = ui.input(|i| i.smooth_scroll_delta.y);
            if turn != 0.0 {
                b.q = (b.q * f64::from(turn / 100.0).exp()).clamp(0.1, 30.0);
                ui.ctx().input_mut(|i| i.smooth_scroll_delta.y = 0.0);
                touched = true;
            }
        }
        p.circle_filled(
            at,
            if hot { 7.0 } else { 6.0 },
            if hot { VAL } else { ACCENT },
        );
        let id = egui::FontId::monospace(fonts::RULER);
        p.text(at, egui::Align2::CENTER_CENTER, i + 1, id, Color32::BLACK);
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::file_key;

    #[test]
    fn a_name_becomes_a_file() {
        assert_eq!(file_key("Cave Guard!"), "cave-guard");
        assert_eq!(file_key("../x/ y"), "x-y");
        assert_eq!(file_key(" . "), "");
    }
}
