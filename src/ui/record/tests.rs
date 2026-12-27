//! The window itself, drawn in memory and used with the mouse and the keys.
//!
//! `AURISCOPE_PICTURES=folder cargo test --bin auriscope -- --ignored` also
//! saves what it looks like; that one needs a graphics card.

use std::path::{Path, PathBuf};

use auriscope::audio::decoder::write_wav_i24;
use auriscope::project::{Start, create};
use auriscope::session::Script;
use egui_kittest::Harness;

use super::*;
use crate::ui::fonts;

const RATE: u32 = 48_000;

/// Four words and a pause, in a quiet room.
fn voice() -> Vec<f32> {
    let words = [
        (0.9, 0.8, 90.0),
        (2.3, 0.25, 140.0),
        (2.6, 0.3, 150.0),
        (3.0, 0.6, 120.0),
    ];
    let mut dice = 7u32;
    (0..RATE as usize * 5)
        .map(|i| {
            let t = i as f64 / f64::from(RATE);
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let room = (f64::from(dice) / f64::from(u32::MAX) - 0.5) * 0.004;
            let word = words
                .iter()
                .find(|(from, secs, _)| t >= *from && t < from + secs);
            let said = word.map_or(0.0, |(from, secs, hz)| {
                let u = (t - from) / secs;
                let shape = (u * 9.0).min(1.0) * (1.0 - u).powf(0.6);
                let tone: f64 = (1..18)
                    .map(|h| {
                        let h = f64::from(h);
                        let mouth = 1.0 / (1.0 + ((h * hz - 600.0) / 250.0).powi(2)) + 0.1 / h;
                        (std::f64::consts::TAU * hz * h * t + h * h).sin() * mouth
                    })
                    .sum();
                tone * shape * 0.3
            });
            (room + said) as f32
        })
        .collect()
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("auriscope-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn studio(file: &Path) -> Studio {
    let session = Session::open(Script::load(file).unwrap()).unwrap();
    Studio::new(session, file.to_path_buf(), Prefs::default(), None)
}

/// A script's project, with one line recorded and shown.
fn recorded(dir: &Path) -> (PathBuf, Studio) {
    let script = dir.join("orc.toml");
    let text = "title = 'Orc'\nspeaker = 'Orc'\npreset = 'orc'\n\
        [[line]]\nid = 'grunt'\ntext = '*a long, tired growl*'\n\
        [[line]]\nid = 'wake'\ntext = 'Grrr… who dares wake me?'\n\
        direction = 'Angry, just woken up'\ntarget_secs = 3.0\n\
        [[line]]\nid = 'hungry'\ntext = 'I am hungry'\n\
        [[line]]\nid = 'die'\ntext = 'Noooo…'\n";
    std::fs::write(&script, text).unwrap();
    let file = create(dir, "Orc voices", Start::Script(&script)).unwrap();
    let mut s = studio(&file);
    s.go(1);
    s.session.add_take(1, &voice(), RATE).unwrap();
    s.show_take(0);
    (file, s)
}

type Bench = Harness<'static, Studio>;

fn bench(studio: Studio, gpu: bool) -> Bench {
    let mut b = Harness::builder().with_size(vec2(1360.0, 820.0));
    if gpu {
        b = b.wgpu();
    }
    let mut ready = false;
    let mut h = b.build_ui_state(
        move |ui, s: &mut Studio| {
            if !std::mem::replace(&mut ready, true) {
                ui.ctx().set_theme(egui::ThemePreference::Dark);
                fonts::install(ui.ctx());
                return;
            }
            s.show(ui);
        },
        studio,
    );
    h.run_steps(4);
    h
}

fn editor(h: &Bench) -> &Editor {
    h.state().editor.as_ref().unwrap()
}

fn place(h: &Bench, t: f64, y: f32) -> egui::Pos2 {
    let e = editor(h);
    pos2(e.body.left() + ((t - e.from) / e.scale) as f32, y)
}

fn drag(h: &mut Bench, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    h.hover_at(from.lerp(to, 0.5));
    h.run_steps(1);
    h.hover_at(to);
    h.run_steps(1);
    h.drop_at(to);
    h.run_steps(2);
}

fn key(h: &mut Bench, k: Key) {
    h.key_press(k);
    h.run_steps(2);
}

#[test]
fn the_handles_change_the_edit_and_undo_takes_it_back() {
    let dir = Folder::new("handles");
    let (file, s) = recorded(&dir.0);
    let mut h = bench(s, false);
    let start = editor(&h).edit.clone();
    let p = start.pieces[0];
    let (top, mid) = (editor(&h).body.top(), editor(&h).body.center().y);
    let now = |h: &Bench| editor(h).edit.pieces[0];

    let from = place(&h, p.at, mid);
    drag(&mut h, from, from + vec2(60.0, 0.0));
    let q = now(&h);
    assert!(q.at > p.at + 0.1 && (q.from - q.at).abs() < 1e-9, "{q:?}");
    assert_eq!(q.end(), p.end());

    let from = place(&h, q.end(), mid);
    drag(&mut h, from, from - vec2(50.0, 0.0));
    let r = now(&h);
    assert!(r.to < q.to - 0.1 && r.at == q.at, "{r:?}");

    let from = place(&h, r.at + r.fade_in, top - 3.0);
    drag(&mut h, from, from + vec2(40.0, 0.0));
    let from = place(&h, r.end() - r.fade_out, top - 3.0);
    drag(&mut h, from, from - vec2(40.0, 0.0));
    let s = now(&h);
    assert!(s.fade_in > 0.1 && s.fade_out > 0.1, "{s:?}");

    let from = place(&h, (s.at + s.end()) / 2.0, top);
    drag(&mut h, from, from - vec2(0.0, 40.0));
    assert_eq!(now(&h).gain_db, 4.0);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("gain_db = 4.0"), "saved at once: {saved}");

    for _ in 0..5 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(1);
    }
    assert_eq!(editor(&h).edit, start);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(now(&h), q);
}

#[test]
fn stretches_are_cut_silenced_split_and_joined() {
    let dir = Folder::new("cuts");
    let (_, s) = recorded(&dir.0);
    let mut h = bench(s, false);
    let whole = editor(&h).edit.clone();
    let mid = editor(&h).body.center().y;
    let select = |h: &mut Bench| {
        key(h, Key::Num2);
        let (a, b) = (place(h, 1.8, mid), place(h, 2.2, mid));
        drag(h, a, b);
        let (a, b) = editor(h).range.unwrap();
        assert!((a - 1.8).abs() < 0.02 && (b - 2.2).abs() < 0.02, "{a} {b}");
    };
    select(&mut h);
    key(&mut h, Key::M);
    let e = &editor(&h).edit;
    assert_eq!((e.pieces.len(), e.end()), (2, whole.end()));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    select(&mut h);
    key(&mut h, Key::Delete);
    let e = &editor(&h).edit;
    assert_eq!(e.pieces.len(), 2);
    assert!((whole.end() - e.end() - 0.4).abs() < 0.03);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);

    key(&mut h, Key::Num3);
    let at = place(&h, 2.0, mid + 60.0);
    drag(&mut h, at, at);
    assert_eq!(editor(&h).edit.pieces.len(), 2);
    // The second one is chosen: move it away, then bring it back.
    key(&mut h, Key::Num1);
    let from = place(&h, 3.0, mid + 60.0);
    drag(&mut h, from, from + vec2(80.0, 0.0));
    assert!(editor(&h).edit.end() > whole.end() + 0.2);
    let first = place(&h, 1.5, mid + 60.0);
    drag(&mut h, first, first);
    assert_eq!(editor(&h).chosen, 0);
    key(&mut h, Key::U);
    assert_eq!(editor(&h).edit, whole);
}

#[test]
fn keeping_writes_the_file_and_a_later_edit_changes_it() {
    let dir = Folder::new("keep");
    let (file, s) = recorded(&dir.0);
    let mut h = bench(s, false);
    key(&mut h, Key::Enter);
    assert_eq!(h.state().at, 2, "on to the next line");
    let out = file.parent().unwrap().join("export/wake.wav");
    let long = || {
        let a = decode_file(&out, &|_| {}).unwrap();
        a.info.duration_secs()
    };
    let before = long();
    key(&mut h, Key::ArrowUp);
    let (end, mid) = (editor(&h).edit.end(), editor(&h).body.center().y);
    let from = place(&h, end, mid);
    drag(&mut h, from, from - vec2(150.0, 0.0));
    key(&mut h, Key::ArrowUp);
    assert!(long() < before - 0.3, "{} {before}", long());
}

#[test]
#[ignore = "needs a graphics card"]
fn pictures() {
    let Some(to) = std::env::var_os("AURISCOPE_PICTURES").map(PathBuf::from) else {
        return;
    };
    let shot = |h: &mut Bench, name: &str| {
        h.run_steps(3);
        h.render().unwrap().save(to.join(name)).unwrap();
    };
    let dir = Folder::new("pictures");
    let (_, s) = recorded(&dir.0);
    let mut h = bench(s, true);
    shot(&mut h, "1-block.png");
    h.set_size(vec2(1000.0, 600.0));
    shot(&mut h, "0-small.png");
    h.set_size(vec2(1360.0, 820.0));
    h.state_mut().editor.as_mut().unwrap().style = Style::Wave;
    shot(&mut h, "2-wave.png");
    h.state_mut().editor.as_mut().unwrap().style = Style::Spectrum;
    shot(&mut h, "3-spectrum.png");
    h.state_mut().editor.as_mut().unwrap().style = Style::Block;
    let mid = editor(&h).body.center().y;
    key(&mut h, Key::Num2);
    let (a, b) = (place(&h, 1.75, mid), place(&h, 2.25, mid));
    drag(&mut h, a, b);
    shot(&mut h, "4-selection.png");
    key(&mut h, Key::M);
    h.state_mut().menu = Menu::Voice;
    shot(&mut h, "5-voices.png");
    h.state_mut().mics = vec!["HD Pro Webcam C920".into(), "Scarlett 2i2 USB".into()];
    h.state_mut().menu = Menu::Mic;
    shot(&mut h, "6-mic.png");
    h.state_mut().menu = Menu::None;
    let e = h.state_mut().editor.as_mut().unwrap();
    (e.scale, e.from) = (0.00002, 2.7);
    shot(&mut h, "7-close.png");
    let e = h.state_mut().editor.as_mut().unwrap();
    (e.scale, e.from) = (0.000002, 2.7);
    shot(&mut h, "8-samples.png");
    // Recording: what came in so far.
    let heard = voice();
    let step = (f64::from(RATE) * BIN_SECS) as usize;
    h.state_mut().live = heard[RATE as usize / 2..RATE as usize * 3]
        .chunks(step)
        .map(|c| {
            c.iter()
                .fold((0.0, 0.0), |(a, b), s| (f32::min(a, *s), f32::max(b, *s)))
        })
        .collect();
    h.state_mut().phase = Phase::Recording {
        since: Instant::now(),
        stop_at: None,
    };
    shot(&mut h, "9-recording.png");
    h.state_mut().phase = Phase::Idle;

    let sound = dir.0.join("my take.wav");
    write_wav_i24(&sound, RATE, &[voice(), voice()]).unwrap();
    let file = create(&dir.0, "Sound", Start::Audio(&sound)).unwrap();
    let mut h = bench(studio(&file), true);
    shot(&mut h, "10-sound.png");

    let prefs = Prefs {
        recent: vec![file, dir.0.join("Orc voices/Orc voices.auri")],
        ..Prefs::default()
    };
    let start = super::super::start::Start::new(&prefs, None);
    let mut ready = false;
    let mut h = Harness::builder()
        .with_size(vec2(1360.0, 820.0))
        .wgpu()
        .build_ui_state(
            move |ui, (start, prefs): &mut (super::super::start::Start, Prefs)| {
                if !std::mem::replace(&mut ready, true) {
                    ui.ctx().set_theme(egui::ThemePreference::Dark);
                    fonts::install(ui.ctx());
                    return;
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(BACK))
                    .show(ui, |ui| start.show(ui, prefs));
            },
            (start, prefs),
        );
    h.run_steps(4);
    h.render().unwrap().save(to.join("11-start.png")).unwrap();
}
