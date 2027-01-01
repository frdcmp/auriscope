//! The window: the bar at the top, the views, the panel at the side, the
//! transport. It draws the [`Player`], and in `stage` the Studio, and sends
//! them commands.

use std::path::{Path, PathBuf};
use std::time::Duration;

use auriscope::audio::length_secs;
use auriscope::effects::{BandKind, Effect};
use auriscope::project::GAP;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::tab::{Tab as TabItem, TabBar};
use gpui_kit::component::{Icon, Side, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, DragMoveEvent, Entity,
    ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions,
    Pixels, Point, Render, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, canvas, div, px,
};

use auriscope::scan::Found;

use crate::adding::{self, Adding};
use crate::control::{Command, Page, Part, Rgb, Whose};
use crate::floating::{self, Floats};
use crate::keys::{self, Does, Press};
use crate::model::{Player, Slide};
use crate::prefs::Prefs;
use crate::rack::{is_cut, knobs};
use crate::script::{Lines, Wording};
use crate::settings::{self, Settings};
use crate::side::{self, TABS};
use crate::stage::{Pull, Typing};
use crate::studio::{self, Landing, Studio};
use crate::suite::Suite;
use crate::update::{self, Release};
use crate::views::{self, Lane};
use crate::{history, incoming, menus, mixdown, performance, press, text, theme, track};

pub const CONTEXT: &str = "Auriscope";
/// How often the Studio looks around when nothing moves in it.
const BEAT: Duration = Duration::from_millis(60);
/// Moving less than this is a click.
pub const CLICK: f32 = 3.0;

enum Drag {
    /// Over the sound: a selection from this frame, once it has moved.
    Select {
        from: f64,
        at: Point<Pixels>,
        moved: bool,
    },
    /// Along it, with the middle button.
    Pan(Pixels),
    Overview,
    Knob(Held, Lane),
    /// A band of an equaliser, by its point: the effect's number, the band's,
    /// and how far from its middle it was taken.
    Band(At, usize, Lane, (f32, f32)),
}

/// Which effect: its number, and whose it is. None: of the list in front.
/// Where something is being chosen for an effect, and the list of it.
pub struct Choosing {
    pub at: At,
    pub slot: &'static str,
    pub list: gpui_kit::ScrollHandle,
}

#[derive(Clone, PartialEq)]
pub struct At {
    pub whose: Option<Whose>,
    pub number: usize,
}

impl At {
    /// The same command, for the list this effect is in.
    pub fn command(&self, command: Command) -> Command {
        match &self.whose {
            Some(whose) => Command::Of {
                whose: whose.clone(),
                command: Box::new(command),
            },
            None => command,
        }
    }
}

/// What a bar turns.
#[derive(Clone)]
pub enum Held {
    Effect(At, String),
    /// The same as a knob that is turned: up is more.
    Dial(At, String),
    View(Slide),
    /// Of a track, or of the master.
    Fader(String),
    Pan(String),
    /// A word of the export's options.
    Export(&'static str),
}

pub struct Shell {
    pub suite: Suite,
    player: Entity<Player>,
    pub studio: Entity<Studio>,
    pub focus: FocusHandle,
    pub settings: Settings,
    pub volume: Entity<SliderState>,
    /// On the Studio's track.
    pub track: Lane,
    pub pull: Option<Pull>,
    /// How many there were: each is one change.
    pub pulls: usize,
    /// Of the script recorder.
    pub lines: Lines,
    pub typing: Option<Typing>,
    /// An effect is being chosen.
    pub adding: Option<Adding>,
    /// The plugins there are, once they were looked for.
    pub plugins: Vec<Found>,
    pub scanning: bool,
    /// What the right button opened.
    pub menu: Option<menus::Open>,
    /// The track that is about to be removed: it is asked.
    pub removing: Option<String>,
    /// The text of a line, as it is written.
    pub wording: Option<Wording>,
    /// Of the version that is about to be kept.
    pub note: Entity<InputState>,
    /// The band that is chosen, from 1, with its equaliser.
    pub band: Option<(At, usize)>,
    /// The amp or cabinet of an effect is being chosen.
    pub choosing: Option<Choosing>,
    /// Quiet, medium and loud of the person's palette, and the waveform.
    pub colours: [Entity<ColorPickerState>; 4],
    newer: Option<Release>,
    updating: Updating,
    drag: Option<Drag>,
    pub hover: Option<Point<Pixels>>,
    /// Those of the effects that are open, by their number of the Studio.
    pub floats: Floats,
    pub main: AnyWindowHandle,
    wave: Lane,
    spec: Lane,
    whole: Lane,
    _subscriptions: Vec<Subscription>,
}

/// Takes the pointer for what is held, before anything that is under it.
pub fn follower(shell: Entity<Shell>) -> impl IntoElement {
    let paint = move |_, (), window: &mut Window, _: &mut App| {
        let up = shell.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() {
                shell.update(cx, |s, cx| s.follow(e, cx));
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() {
                up.update(cx, |s, _| {
                    if matches!(s.drag, Some(Drag::Knob(..) | Drag::Band(..))) {
                        s.drag = None;
                    }
                });
            }
        });
    };
    canvas(|_, _, _| (), paint).absolute().size_0()
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(suite: Suite, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (player, studio) = (suite.player.clone(), suite.studio.clone());
        let volume = cx.new(|_| {
            SliderState::new()
                .min(-60.0)
                .max(12.0)
                .step(0.5)
                .default_value(0.0)
        });
        let colours = drawn_with(player.read(cx))
            .map(|c| cx.new(|cx| ColorPickerState::new(window, cx).default_value(theme::of(c))));
        let mut subscriptions = vec![
            cx.subscribe(&volume, |this, _, e: &SliderEvent, cx| {
                if let SliderEvent::Change(v) = e {
                    this.run(Command::Gain { db: v.start() }, cx);
                }
            }),
            // Whoever changed it, a person or a program, the window follows.
            cx.observe_in(&player, window, |this, player, window, cx| {
                let p = player.read(cx);
                let db = p.gain_db;
                this.volume.update(cx, |v, cx| {
                    if v.value().start() != db {
                        v.set_value(db, window, cx);
                    }
                });
                let now = drawn_with(player.read(cx));
                for (state, colour) in this.colours.clone().into_iter().zip(now) {
                    if state.read(cx).value().map(rgb_of) != Some(colour) {
                        state.update(cx, |s, cx| s.set_value(theme::of(colour), window, cx));
                    }
                }
                this.retitle(window, cx);
                cx.notify();
            }),
            cx.observe_in(&studio, window, |this, _, window, cx| {
                this.retitle(window, cx);
                floating::follow(cx);
                cx.notify();
            }),
        ];
        for (i, state) in colours.iter().enumerate() {
            subscriptions.push(
                cx.subscribe(state, move |this, _, e: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(Some(colour)) = e else {
                        return;
                    };
                    this.paint_with(i, rgb_of(*colour), cx);
                }),
            );
        }
        let settings = Settings::new(window, cx);
        subscriptions.push(cx.observe(settings.find(), |_, _, cx| cx.notify()));
        let this = cx.weak_entity();
        subscriptions.push(cx.intercept_keystrokes(move |e, _, cx| {
            this.update(cx, |this, cx| settings::catch(this, e, cx))
                .ok();
        }));
        let note = cx.new(|cx| InputState::new(window, cx).placeholder(text::VERSION_NOTE));
        subscriptions.push(cx.subscribe_in(
            &note,
            window,
            |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.save_version(window, cx);
                }
            },
        ));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        look_for_newer(cx);
        keep_time(&studio, cx);
        Self {
            suite,
            player,
            studio,
            focus,
            settings,
            volume,
            track: Default::default(),
            pull: None,
            pulls: 0,
            lines: Default::default(),
            typing: None,
            adding: None,
            plugins: Vec::new(),
            scanning: false,
            menu: None,
            removing: None,
            wording: None,
            note,
            band: None,
            choosing: None,
            colours,
            newer: None,
            updating: Updating::No,
            drag: None,
            hover: None,
            floats: Floats::default(),
            main: window.window_handle(),
            wave: Default::default(),
            spec: Default::default(),
            whole: Default::default(),
            _subscriptions: subscriptions,
        }
    }

    fn retitle(&self, window: &mut Window, cx: &App) {
        let name = match self.suite.part(cx) {
            Part::Studio => self.studio.read(cx).name(),
            Part::Player => {
                let audio = self.player.read(cx).audio.as_ref();
                audio.map(|a| a.info.file_name())
            }
        };
        window.set_window_title(&match name {
            Some(n) => format!("{n} — {}", text::APP),
            None => text::APP.into(),
        });
    }

    pub fn run(&self, command: Command, cx: &mut App) {
        self.suite.press(command, cx);
    }

    pub fn ask_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let path = match paths.await {
                Ok(Ok(paths)) => paths.and_then(|p| p.into_iter().next()),
                Ok(Err(e)) => return no_dialog(&this, &e, cx),
                Err(_) => None,
            };
            if let Some(path) = path {
                this.update(cx, |this, cx| this.run(Command::Open { path }, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// A file for an effect to work with: the model of an amp, a cabinet.
    /// Opens the list of what an effect can work with, at the one it has.
    pub fn choose(
        &mut self,
        at: At,
        slot: &'static str,
        row: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let list = gpui_kit::ScrollHandle::new();
        // With a little of what is before it.
        list.scroll_to_top_of_item(row.unwrap_or(0).saturating_sub(4));
        self.choosing = Some(Choosing { at, slot, list });
        cx.notify();
    }

    /// One was chosen, or none: the list goes.
    pub fn chose(&mut self, command: Option<Command>, cx: &mut Context<Self>) {
        self.choosing = None;
        if let Some(command) = command {
            self.run(command, cx);
        }
        cx.notify();
    }

    pub fn ask_effect_file(&mut self, at: At, slot: &'static str, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let path = match paths.await {
                Ok(Ok(paths)) => paths.and_then(|p| p.into_iter().next()),
                Ok(Err(e)) => return no_dialog(&this, &e, cx),
                Err(_) => None,
            };
            let Some(path) = path else { return };
            let command = Command::EffectFile {
                number: at.number,
                slot: slot.into(),
                file: path.to_string_lossy().into_owned(),
            };
            this.update(cx, |this, cx| this.run(at.command(command), cx))
                .ok();
        })
        .detach();
    }

    /// Why an effect can't work: a file of its is gone, or can't be read.
    pub fn trouble(&self, at: &At, e: &Effect, cx: &App) -> Option<String> {
        if e.kind.files.is_empty() {
            return None;
        }
        // In a project they are named from its folder.
        let studio = at.whose.is_some() || self.suite.part(cx) == Part::Studio;
        let session = self.studio.read(cx).session.as_ref().filter(|_| studio);
        match session {
            Some(s) => e.at_home(s.folder()).trouble(),
            None => e.trouble(),
        }
    }

    // ---- the pointer -------------------------------------------------------

    fn frame_at(&self, x: Pixels, cx: &App) -> f64 {
        views::x_frame(self.player.read(cx).view, self.wave.get(), x)
    }

    fn down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.drag = Some(match e.button {
            MouseButton::Middle => Drag::Pan(e.position.x),
            _ => Drag::Select {
                from: self.frame_at(e.position.x, cx),
                at: e.position,
                moved: false,
            },
        });
    }

    fn moved(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.hover = Some(e.position);
        cx.notify();
        // Let go outside the window.
        if e.pressed_button.is_none() {
            self.drag = None;
        }
        let frame = self.frame_at(e.position.x, cx);
        match &mut self.drag {
            Some(Drag::Select { from, at, moved }) => {
                *moved |= f32::from(e.position.x - at.x).abs() > CLICK;
                if *moved {
                    let from = *from;
                    self.player.update(cx, |p, cx| {
                        p.select(from, frame);
                        cx.notify();
                    });
                }
            }
            Some(Drag::Pan(last)) => {
                let by = *last - e.position.x;
                *last = e.position.x;
                self.pan(by, cx);
            }
            Some(Drag::Overview) => self.centre(e.position.x, cx),
            // Wherever the pointer goes: `follow`.
            Some(Drag::Knob(..) | Drag::Band(..)) => {}
            None => self.pulling(e, cx),
        }
    }

    /// A knob or a band goes with the pointer in whatever window it is, over
    /// anything and out of its edges.
    fn follow(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !matches!(self.drag, Some(Drag::Knob(..) | Drag::Band(..))) {
            return;
        }
        // Let go where nobody saw it.
        if e.pressed_button.is_none() {
            self.drag = None;
            return;
        }
        match &self.drag {
            Some(Drag::Knob(held, lane)) => {
                let (held, lane) = (held.clone(), lane.clone());
                self.turn(&held, &lane, e.position, cx);
            }
            Some(Drag::Band(of, band, lane, off)) => {
                let at = (
                    f32::from(e.position.x) - off.0,
                    f32::from(e.position.y) - off.1,
                );
                let (of, band, to) = (of.clone(), *band, views::eq_at(lane.get(), at));
                self.put_band(&of, band, to, cx);
            }
            _ => {}
        }
    }

    pub fn hold_knob(&mut self, held: Held, lane: Lane, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.turn(&held, &lane, at, cx);
        self.drag = Some(Drag::Knob(held, lane));
    }

    /// A knob that is turned goes on from where it is: up is more, and this far
    /// is all the way.
    pub fn hold_dial(&mut self, held: Held, place: f64, at: Point<Pixels>) {
        const ALL: f32 = 160.0;
        let top = at.y - px(ALL * (1.0 - place.clamp(0.0, 1.0) as f32));
        let lane = Bounds::new(gpui_kit::point(at.x, top), gpui_kit::size(px(1.0), px(ALL)));
        self.drag = Some(Drag::Knob(held, Lane::new(lane.into())));
    }

    /// A fader taken by its cap does not move until the pointer does.
    pub fn hold_fader(
        &mut self,
        (track, db): (String, f32),
        lane: &Lane,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut b = lane.get();
        let place = crate::stage::fader(db).place() as f32;
        let off = at.y - (b.origin.y + b.size.height * (1.0 - place));
        let held = Held::Fader(track);
        if f32::from(off).abs() > views::CAP / 2.0 {
            return self.hold_knob(held, lane.clone(), at, cx);
        }
        b.origin.y += off;
        self.drag = Some(Drag::Knob(held, Lane::new(b.into())));
    }

    fn turn(&self, held: &Held, lane: &Lane, at: Point<Pixels>, cx: &mut Context<Self>) {
        let b = lane.get();
        let off = at - b.origin;
        // A fader goes up, all the others to the right.
        let place = match held {
            Held::Fader(_) | Held::Dial(..) => {
                1.0 - f32::from(off.y) / f32::from(b.size.height).max(1.0)
            }
            _ => f32::from(off.x) / f32::from(b.size.width).max(1.0),
        };
        let place = f64::from(place);
        let command = match held {
            Held::View(slide) => {
                let drawing = &self.player.read(cx).drawing;
                let value = slide.knob(drawing).at(place);
                Some(slide.command(value, drawing))
            }
            Held::Effect(of, key) | Held::Dial(of, key) => {
                let all = self.effect(of, cx).map(|e| knobs(&e));
                let all = all.unwrap_or_default();
                all.iter().find(|k| k.key == *key).map(|k| {
                    of.command(Command::Knob {
                        number: of.number,
                        key: key.clone(),
                        value: k.at(place),
                    })
                })
            }
            Held::Fader(track) => Some(Command::Fader {
                // Near nothing it stops on nothing.
                db: match crate::stage::fader(0.0).at(place) as f32 {
                    db if db.abs() < 0.6 => 0.0,
                    db => (db * 10.0).round() / 10.0,
                },
                track: Some(track.clone()),
            }),
            Held::Pan(track) => Some(Command::Pan {
                to: match crate::stage::pan(0.0).at(place) as f32 {
                    to if to.abs() < 0.04 => 0.0,
                    to => (to * 100.0).round() / 100.0,
                },
                track: Some(track.clone()),
            }),
            Held::Export(word) => Some(Command::ExportOptions {
                words: vec![mixdown::slid_to(word, place)],
            }),
        };
        if let Some(command) = command {
            self.run(command, cx);
        }
    }

    pub fn effect(&self, at: &At, cx: &App) -> Option<Effect> {
        if let Some(whose) = &at.whose {
            return self.studio.read(cx).effect_of(whose, at.number).cloned();
        }
        let i = at.number.checked_sub(1)?;
        match self.suite.part(cx) {
            Part::Player => self.player.read(cx).effects.get(i).cloned(),
            Part::Studio => self.studio.read(cx).racked()?.1.get(i).cloned(),
        }
    }

    // ---- the equaliser -----------------------------------------------------

    /// On the curve: takes the point under the pointer; twice, where there is
    /// none, makes one.
    pub fn eq_down(&mut self, of: &At, lane: Lane, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let at = (f32::from(e.position.x), f32::from(e.position.y));
        let bands = |cx: &App| {
            let effect = self.effect(of, cx);
            effect.map(|e| e.bands).unwrap_or_default()
        };
        let mut hit = views::eq_hit(&bands(cx), lane.get(), at);
        if hit.is_none() && e.click_count == 2 {
            let kind = BandKind::Bell;
            let number = of.number;
            self.run(of.command(Command::AddBand { number, kind }), cx);
            let last = bands(cx).len();
            self.put_band(of, last, views::eq_at(lane.get(), at), cx);
            hit = last.checked_sub(1).map(|i| (i, (0.0, 0.0)));
        }
        if let Some((i, off)) = hit {
            self.band = Some((of.clone(), i + 1));
            self.drag = Some(Drag::Band(of.clone(), i + 1, lane, off));
            cx.notify();
        }
    }

    fn put_band(&self, of: &At, band: usize, (hz, db): (f64, f64), cx: &mut Context<Self>) {
        let turn = |key: &str, value| {
            of.command(Command::Knob {
                number: of.number,
                key: format!("{band}.{key}"),
                value,
            })
        };
        let bands = self.effect(of, cx).map_or(Vec::new(), |e| e.bands);
        let Some(cut) = bands.get(band - 1).map(|b| is_cut(b.kind)) else {
            return;
        };
        self.run(turn("hz", hz), cx);
        if !cut {
            self.run(turn("db", db), cx);
        }
    }

    /// Over a point the wheel makes its band wider or narrower. False when
    /// it is over none, and the wheel is for the panel.
    pub fn eq_wheel(
        &mut self,
        of: &At,
        lane: &Lane,
        e: &ScrollEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let at = (f32::from(e.position.x), f32::from(e.position.y));
        let bands = self.effect(of, cx).map_or(Vec::new(), |e| e.bands);
        let Some((i, _)) = views::eq_hit(&bands, lane.get(), at) else {
            return false;
        };
        let by = f64::from(f32::from(e.delta.pixel_delta(px(40.0)).y));
        let command = of.command(Command::Knob {
            number: of.number,
            key: format!("{}.q", i + 1),
            value: bands[i].q * (by * 0.004).exp(),
        });
        self.band = Some((of.clone(), i + 1));
        self.run(command, cx);
        true
    }

    /// One of the four colours was picked.
    fn paint_with(&self, i: usize, colour: Rgb, cx: &mut Context<Self>) {
        let mut all = drawn_with(self.player.read(cx));
        if all[i] == colour {
            return;
        }
        all[i] = colour;
        let [quiet, medium, loud, wave] = all;
        let command = match i {
            3 => Command::WaveColour { colour: wave },
            _ => Command::Colours {
                quiet,
                medium,
                loud,
            },
        };
        self.run(command, cx);
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        self.let_go(cx);
        if let Some(Drag::Select {
            from, moved: false, ..
        }) = self.drag.take()
        {
            self.player.update(cx, |p, cx| {
                p.run(Command::Unselect, cx).ok();
                p.seek(from);
                cx.notify();
            });
        }
    }

    fn pan(&self, by: Pixels, cx: &mut Context<Self>) {
        let wide = f32::from(self.wave.get().size.width) - views::GUTTER;
        self.player.update(cx, |p, cx| {
            let frames = f64::from(f32::from(by) / wide.max(1.0)) * p.view.len();
            p.view = p.view.moved(frames, p.total());
            cx.notify();
        });
    }

    /// Puts what the overview has under the pointer in the middle.
    fn centre(&self, x: Pixels, cx: &mut Context<Self>) {
        let b = self.whole.get();
        let t = f64::from(f32::from(x - b.origin.x) / f32::from(b.size.width).max(1.0));
        self.player.update(cx, |p, cx| {
            let total = p.total();
            p.view = p
                .view
                .moved(t * total - p.view.start - p.view.len() / 2.0, total);
            cx.notify();
        });
    }

    fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        if self.player.read(cx).audio.is_none() {
            return;
        }
        let d = e.delta.pixel_delta(px(40.0));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if e.modifiers.secondary(cx) || dx.abs() > dy.abs() {
            let by = if dx.abs() > dy.abs() { dx } else { dy };
            return self.pan(px(-by), cx);
        }
        let b = self.wave.get();
        let wide = f32::from(b.size.width) - views::GUTTER;
        let at = f64::from(f32::from(e.position.x - b.origin.x) / wide.max(1.0)).clamp(0.0, 1.0);
        self.player.update(cx, |p, cx| {
            p.view = p.view.zoomed(f64::from(-dy * 0.005).exp(), at, p.total());
            cx.notify();
        });
    }

    /// Time under the pointer, and frequency when it is over the spectrogram.
    fn readout(&self, cx: &App) -> Option<String> {
        let at = self.hover?;
        let p = self.player.read(cx);
        p.audio.as_ref()?;
        let inside = |b: Bounds<Pixels>| {
            b.contains(&at) && at.x < b.origin.x + b.size.width - px(views::GUTTER)
        };
        let time = views::clock(self.frame_at(at.x, cx) / p.rate());
        if inside(self.wave.get()) && !p.drawing.merged {
            return Some(time);
        }
        let b = self.spec.get();
        if !inside(b) {
            return None;
        }
        let tall = f32::from(b.size.height) / p.channels.len().max(1) as f32;
        let up = 1.0 - (f32::from(at.y - b.origin.y) % tall) / tall;
        let hz = views::place_hz(up, p.rate() as f32 / 2.0, p.drawing.look.log);
        Some(format!("{time}   {hz:.0} Hz"))
    }

    /// If files let go now would be clips, and not a sound or a project to open.
    fn onto(&self, paths: &[PathBuf], cx: &App) -> bool {
        self.suite.part(cx) == Part::Studio
            && self.studio.read(cx).session.is_some()
            && !paths
                .iter()
                .any(|p| studio::opens(p) || auriscope::effects::is_preset(p))
    }

    /// The track and the time under the pointer; away from the tracks, the
    /// chosen one at the playhead.
    fn place(&self, at: Point<Pixels>, cx: &App) -> (usize, f64) {
        let (s, b) = (self.studio.read(cx), self.track.get());
        match b.contains(&at) {
            true => {
                let t = crate::stage::near_stop(s, b, track::time_at(s.view, b, at.x));
                (track::lane_at(s, b, at.y).unwrap_or(s.track), t.max(0.0))
            }
            false => (s.track, s.head.max(0.0)),
        }
    }

    /// Files are dragged over the window: it is shown where they would go.
    fn dragged(&mut self, paths: &[PathBuf], at: Point<Pixels>, cx: &mut Context<Self>) {
        let onto = self.onto(paths, cx);
        let (lane, at) = self.place(at, cx);
        let fresh = self.studio.update(cx, |s, cx| {
            cx.notify();
            if !onto {
                s.landing = None;
                return false;
            }
            match &mut s.landing {
                Some(l) if l.paths == paths => {
                    (l.lane, l.at) = (lane, at);
                    false
                }
                other => {
                    *other = Some(Landing {
                        paths: paths.to_vec(),
                        secs: vec![None; paths.len()],
                        lane,
                        at,
                    });
                    true
                }
            }
        });
        cx.notify();
        if !fresh {
            return;
        }
        let paths = paths.to_vec();
        let work = cx.background_spawn(async move {
            let secs: Vec<_> = paths.iter().map(|p| length_secs(p)).collect();
            (paths, secs)
        });
        cx.spawn(async move |this, cx| {
            let (paths, secs) = work.await;
            this.update(cx, |this, cx| {
                this.studio.update(cx, |s, cx| {
                    if let Some(l) = s.landing.as_mut().filter(|l| l.paths == paths) {
                        l.secs = secs;
                        cx.notify();
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// Sounds let go over the tracks go where they were shown.
    fn dropped(&mut self, paths: Vec<PathBuf>, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.studio.update(cx, |s, _| s.landing = None);
        if paths.iter().all(|p| auriscope::effects::is_preset(p)) {
            return self.import_presets(paths, cx);
        }
        if !self.onto(&paths, cx) {
            if let Some(path) = paths.into_iter().next() {
                self.run(Command::Open { path }, cx);
            }
            return;
        }
        let (lane, t) = self.place(at, cx);
        self.import(paths, Some(lane), t, cx);
    }

    /// One after the other, on a track; in a folder each on its own, together.
    pub fn import(
        &mut self,
        paths: Vec<PathBuf>,
        lane: Option<usize>,
        mut at: f64,
        cx: &mut Context<Self>,
    ) {
        let name = |cx: &App| {
            let s = self.studio.read(cx);
            let project = s.project()?;
            Some(project.tracks.get(lane.unwrap_or(s.track))?.name.clone())
        };
        let track = name(cx);
        let folder = {
            let s = self.studio.read(cx);
            let of = s
                .project()
                .and_then(|p| p.tracks.get(lane.unwrap_or(s.track)));
            of.is_some_and(|t| t.folder)
        };
        for path in paths {
            let (track, from) = (track.clone(), Some(at));
            self.run(
                Command::Import {
                    path,
                    track,
                    at: from,
                },
                cx,
            );
            let end = self.studio.read(cx).clip().map(|c| c.end());
            at = end.filter(|_| !folder).map_or(at, |e| e + GAP);
        }
    }

    /// `there`: on this track, at this time; or on the chosen one, at the playhead.
    pub fn ask_sounds(&mut self, there: Option<(usize, f64)>, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                this.update(cx, |this, cx| {
                    let at = there.map_or(this.studio.read(cx).head, |p| p.1);
                    this.import(paths, there.map(|p| p.0), at, cx);
                })
                .ok();
            }
            Ok(Err(e)) => no_dialog(&this, &e, cx),
            _ => {}
        })
        .detach();
    }

    pub fn import_presets(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            self.run(Command::ImportPreset { path }, cx);
        }
    }

    pub fn ask_presets(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                this.update(cx, |this, cx| this.import_presets(paths, cx))
                    .ok();
            }
            Ok(Err(e)) => no_dialog(&this, &e, cx),
            _ => {}
        })
        .detach();
    }

    pub fn ask_folder(
        &mut self,
        cx: &mut Context<Self>,
        make: impl FnOnce(PathBuf) -> Command + 'static,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                let Some(folder) = paths.into_iter().next() else {
                    return;
                };
                this.update(cx, |this, cx| this.run(make(folder), cx)).ok();
            }
            Ok(Err(e)) => no_dialog(&this, &e, cx),
            _ => {}
        })
        .detach();
    }

    // ---- parts ---------------------------------------------------------------

    /// The projects that were open last, but the one that is.
    fn recent(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        let now = s.session.as_ref().map(|s| s.file.clone());
        let all = s.prefs.recent.iter();
        let all: Vec<_> = all
            .filter(|p| Some(*p) != now.as_ref() && p.exists())
            .cloned()
            .collect();
        if all.is_empty() {
            return None;
        }
        let suite = self.suite.clone();
        let button = press::button("recent-projects")
            .ghost()
            .small()
            .label(text::RECENT)
            .dropdown_caret(true)
            .tooltip(text::RECENT_HINT);
        Some(press::menu(button, Side::Left, move |menu, _, _| {
            all.iter().fold(menu, |menu, path| {
                let (suite, path) = (suite.clone(), path.clone());
                let item = press::item(text::project_in(&path), true);
                menu.item(item.on_click(move |_, _, cx| {
                    let path = path.clone();
                    suite.press(Command::Open { path }, cx);
                }))
            })
        }))
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.player.read(cx);
        let part = p.part;
        let name = match part {
            Part::Player => p.audio.as_ref().map(|a| a.info.file_name()),
            Part::Studio => self.studio.read(cx).name(),
        };
        let studio = part == Part::Studio;
        let newer = self.newer.clone();
        let kept = studio && self.studio.read(cx).session.is_some();
        let left = h_flex()
            .gap_1()
            .child(clicked(self.parts(part)))
            .child(clicked(
                press::button("open-other")
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .label(text::OPEN)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_file(cx))),
            ))
            .children(self.recent(cx).map(clicked))
            .when(kept, |h| {
                let suite = self.suite.clone();
                let history = press::button("history-open")
                    .ghost()
                    .small()
                    .label(text::HISTORY)
                    .tooltip(text::HISTORY_TIP)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.run(Command::HistoryPanel { on: true }, cx);
                    }));
                h.child(clicked(history)).child(clicked(
                    press::button("close-project")
                        .ghost()
                        .small()
                        .label(text::CLOSE)
                        .on_click(move |_, _, cx| suite.press(Command::Close, cx)),
                ))
            });
        let right = h_flex()
            .justify_end()
            .gap_4()
            .children(newer.map(|r| {
                let label = match self.updating {
                    Updating::Getting => text::getting(&r.version),
                    Updating::Done => text::restart_for(&r.version),
                    Updating::No | Updating::Failed => text::newer(&r.version),
                };
                clicked(
                    press::button("newer")
                        .ghost()
                        .small()
                        .label(label)
                        .text_color(theme::accent())
                        .on_click(cx.listener(move |this, _, _, cx| this.update_to(&r, cx))),
                )
            }))
            .when(studio, |h| {
                h.children(self.studio_bar(cx).into_iter().map(clicked))
            })
            .child(clicked(
                self.key(
                    "settings-open",
                    IconName::Settings,
                    keys::tip(text::SETTINGS, "settings"),
                    false,
                    Command::Settings {
                        page: Some(Page::Audio),
                    },
                )
                .small(),
            ));
        // As much at the left as at the right, and the name is in the middle; a
        // long one is cut before the buttons are.
        TitleBar::new().child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_4()
                .pr_3()
                .child(left.flex_1().flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(theme::soft())
                        .children(name),
                )
                .child(right.flex_1().flex_shrink_0()),
        )
    }

    /// The name of the program: a press on it, and one goes to the other part.
    fn parts(&self, now: Part) -> impl IntoElement + use<> {
        let suite = self.suite.clone();
        let logo = press::button("part")
            .ghost()
            .icon(Icon::new(IconName::AudioLines).text_color(theme::accent()))
            .label(text::APP)
            .font_weight(FontWeight::SEMIBOLD)
            .dropdown_caret(true);
        press::menu(logo, Side::Left, move |menu, _, _| {
            let all = [(Part::Studio, text::STUDIO), (Part::Player, text::PLAYER)];
            all.into_iter().fold(menu, |menu, (part, name)| {
                let suite = suite.clone();
                let item = press::item(name, true).checked(part == now);
                menu.item(item.on_click(move |_, _, cx| {
                    suite.press(Command::Show { part }, cx);
                }))
            })
        })
    }

    fn sound(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let spectrum = self.player.read(cx).drawing.spectrum;
        let merged = self.player.read(cx).drawing.merged;
        let hover = self.hover.filter(|_| self.readout(cx).is_some());
        let readout = self.readout(cx);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .id("overview")
                    .h(px(38.))
                    .flex_none()
                    .border_b_1()
                    .border_color(theme::line())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            this.drag = Some(Drag::Overview);
                            this.centre(e.position.x, cx);
                        }),
                    )
                    .child(views::overview(&self.player, self.whole.clone())),
            )
            .child(
                v_flex()
                    .id("sound")
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
                    .on_mouse_down(MouseButton::Middle, cx.listener(Self::down))
                    .on_scroll(cx.listener(|this, e, _, cx| this.wheel(e, cx)))
                    .child(
                        div()
                            .relative()
                            .h(px(26.))
                            .flex_none()
                            .bg(theme::panel())
                            .child(views::ruler(&self.player, hover))
                            .children(readout.map(|r| {
                                div()
                                    .absolute()
                                    .top(px(3.))
                                    .right(px(views::GUTTER + 6.))
                                    .px_2()
                                    .rounded(px(4.))
                                    .bg(theme::raised())
                                    .font_family(theme::MONO)
                                    .text_size(px(12.))
                                    .child(r)
                            })),
                    )
                    .child(div().flex_1().min_h_0().map(|d| {
                        if merged {
                            let lanes = (self.wave.clone(), self.spec.clone());
                            return d.child(views::merged(&self.player, lanes, hover));
                        }
                        d.child(
                            v_resizable("views")
                                .child(
                                    resizable_panel()
                                        .size(px(200.))
                                        .size_range(px(60.)..px(2000.))
                                        .child(views::waveform(
                                            &self.player,
                                            self.wave.clone(),
                                            hover,
                                        )),
                                )
                                .child(
                                    resizable_panel()
                                        .size(px(330.))
                                        .size_range(px(60.)..px(2000.))
                                        .child(views::spectrogram(
                                            &self.player,
                                            self.spec.clone(),
                                            hover,
                                        )),
                                ),
                        )
                    })),
            )
            .when(spectrum, |v| {
                v.child(
                    div()
                        .h(px(120.))
                        .flex_none()
                        .border_t_1()
                        .border_color(theme::line())
                        .child(views::spectrum(&self.player)),
                )
            })
    }

    fn side(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let panel = self.player.read(cx).panel;
        let index = TABS.iter().position(|(t, _)| *t == panel).unwrap_or(0);
        v_flex()
            .w(px(if self.studio.read(cx).tight() {
                260.
            } else {
                300.
            }))
            .h_full()
            .flex_none()
            .bg(theme::panel())
            .border_l_1()
            .border_color(theme::line())
            .child(
                div().p_2().child(
                    TabBar::new("side")
                        .segmented()
                        .small()
                        .w_full()
                        .selected_index(index)
                        .children(TABS.map(|(_, name)| TabItem::new().flex_1().label(name)))
                        .on_click(cx.listener(|this, i: &usize, _, cx| {
                            this.run(Command::Panel { show: TABS[*i].0 }, cx);
                        })),
                ),
            )
            .child(
                div()
                    .id("side-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .child(side::content(panel, self, cx)),
            )
    }

    /// A key was pressed that has this command.
    pub fn pressed(&mut self, id: &str, cx: &mut Context<Self>) {
        match keys::does(id, &self.suite, cx) {
            Does::Run(command) => self.run(command, cx),
            Does::Open => self.ask_file(cx),
            Does::Import => self.ask_sounds(None, cx),
            Does::Nothing => {}
        }
    }

    /// A button of the transport; its icon is lit when what it switches is on.
    pub fn key(
        &self,
        id: &'static str,
        icon: IconName,
        tip: impl Into<SharedString>,
        on: bool,
        command: Command,
    ) -> Button {
        let suite = self.suite.clone();
        let colour = if on { theme::accent() } else { theme::soft() };
        press::button(id)
            .ghost()
            .icon(Icon::new(icon).text_color(colour))
            .tooltip(tip)
            .when(on, |b| b.bg(theme::raised()))
            .on_click(move |_, _, cx| {
                suite.press(command.clone(), cx);
            })
    }

    fn transport(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.player.read(cx);
        let (rate, playing) = (p.rate(), p.playing());
        let tight = self.studio.read(cx).tight();
        let note = p
            .error
            .clone()
            .map(|e| (e, theme::red()))
            .or(p.busy.map(|b| (format!("{b}…"), theme::dim())))
            .or(p.said.clone().map(|s| (s, theme::soft())));
        let range = p.selection.map(|(a, b)| {
            let (a, b) = (a / rate, b / rate);
            let span = format!("{} – {}", views::clock(a), views::clock(b));
            match tight {
                true => span,
                false => format!("{span}  ({:.3} s)", b - a),
            }
        });
        let play = if playing {
            IconName::Pause
        } else {
            IconName::Play
        };
        let total = p.audio.as_ref().map_or(0.0, |a| a.info.duration_secs());
        let (looping, spectrum, meter) = (p.looping, p.drawing.spectrum, p.meter);
        let head = p.head() / rate;
        let mono = || div().font_family(theme::MONO).flex_none();
        h_flex()
            .h(px(60.))
            .flex_none()
            .px_4()
            .map(|h| if tight { h.gap_2() } else { h.gap_4() })
            .bg(theme::panel())
            .border_t_1()
            .border_color(theme::line())
            .child(
                h_flex()
                    .gap_1()
                    .child(self.key(
                        "start",
                        IconName::SkipBack,
                        text::TO_START,
                        false,
                        Command::Seek { at: 0.0 },
                    ))
                    .child(
                        self.key(
                            "play",
                            play,
                            keys::tip(text::PLAY, "play"),
                            false,
                            Command::Toggle,
                        )
                        .icon(Icon::new(play).text_color(theme::on_accent()))
                        .primary()
                        .large()
                        .rounded(px(20.)),
                    )
                    .child(self.key(
                        "loop",
                        IconName::Repeat,
                        keys::tip(text::LOOP, "loop"),
                        looping,
                        Command::Loop { on: !looping },
                    )),
            )
            .child(
                h_flex()
                    .items_end()
                    .gap_2()
                    .child(mono().text_size(px(22.)).child(views::clock(head)))
                    .child(
                        mono()
                            .pb(px(3.))
                            .text_size(px(13.))
                            .text_color(theme::dim())
                            .child(views::clock(total)),
                    ),
            )
            .child(
                mono()
                    .text_size(px(12.5))
                    .text_color(theme::accent_soft())
                    .children(range),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .children(note.map(|(s, colour)| div().truncate().text_color(colour).child(s))),
            )
            .child(self.key(
                "fit",
                IconName::Maximize,
                keys::tip(text::FIT, "zoom_all"),
                false,
                Command::Fit,
            ))
            .child(self.key(
                "spectrum",
                IconName::AudioWaveform,
                text::SPECTRUM,
                spectrum,
                Command::Spectrum { on: !spectrum },
            ))
            .child(
                press::button("picture")
                    .ghost()
                    .icon(Icon::new(IconName::Camera).text_color(theme::soft()))
                    .tooltip(text::PICTURE)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ask_new(".png", cx, |path| Command::Picture { path });
                    })),
            )
            .child(
                div()
                    .w(px(if tight { 60. } else { 110. }))
                    .flex_none()
                    .h(px(13.))
                    .child(views::meter(meter)),
            )
            .child(self.loudness(cx))
    }

    /// The volume, for both parts.
    pub fn loudness(&self, cx: &App) -> impl IntoElement + use<> {
        let gain = match self.player.read(cx).gain_db {
            db if db <= -60.0 => "−∞ dB".into(),
            db => format!("{db:+.1} dB").replace('-', "−"),
        };
        let tight = self.studio.read(cx).tight();
        h_flex()
            .gap_2()
            .flex_none()
            .child(Icon::new(IconName::Volume2).text_color(theme::dim()))
            .child(
                div()
                    .w(px(if tight { 70. } else { 100. }))
                    .child(Slider::new(&self.volume).accessibility_label(text::VOLUME)),
            )
            .when(!tight, |h| {
                let gain = div().text_size(px(12.5)).child(gain);
                h.child(gain.font_family(theme::MONO).w(px(66.)))
            })
    }

    /// Asks where to put something made from the open file, beside it and
    /// called like it.
    pub fn ask_new(
        &self,
        end: &str,
        cx: &mut Context<Self>,
        make: impl FnOnce(PathBuf) -> Command + 'static,
    ) {
        let Some(audio) = &self.player.read(cx).audio else {
            return;
        };
        let path = &audio.info.path;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
        self.ask_path(&folder, &format!("{stem}{end}"), cx, make);
    }

    pub fn ask_path(
        &self,
        folder: &Path,
        name: &str,
        cx: &mut Context<Self>,
        make: impl FnOnce(PathBuf) -> Command + 'static,
    ) {
        let path = cx.prompt_for_new_path(folder, Some(name));
        cx.spawn(async move |this, cx| match path.await {
            Ok(Ok(Some(path))) => {
                this.update(cx, |this, cx| this.run(make(path), cx)).ok();
            }
            Ok(Err(e)) => no_dialog(&this, &e, cx),
            _ => {}
        })
        .detach();
    }

    /// Asks where to put a script to fill in.
    pub fn ask_template(&self, cx: &mut Context<Self>) {
        let folder = self.studio.read(cx).prefs.projects();
        std::fs::create_dir_all(&folder).ok();
        self.ask_path(&folder, text::TEMPLATE_NAME, cx, |path| Command::Template {
            path,
        });
    }

    /// Nothing here yet: what to do about it.
    fn blank(&self, hint: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                Icon::new(IconName::AudioLines)
                    .with_size(px(44.))
                    .text_color(theme::accent()),
            )
            .child(div().text_size(px(22.)).child(text::EMPTY_TITLE))
            .child(div().text_color(theme::dim()).child(hint))
            .child(
                press::button("open")
                    .primary()
                    .label(text::OPEN)
                    .icon(IconName::FolderOpen)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_file(cx))),
            )
    }
}

/// Where an update is.
#[derive(Clone, Copy, PartialEq)]
enum Updating {
    No,
    Getting,
    /// In place: it is there at the next start.
    Done,
    /// It opens the release's page instead.
    Failed,
}

impl Shell {
    /// The notice was pressed: the release is put in place of this one, or,
    /// when it can't be, its page opens.
    fn update_to(&mut self, release: &Release, cx: &mut Context<Self>) {
        match self.updating {
            Updating::Getting => {}
            Updating::Done => {
                if let Err(e) = update::restart() {
                    return self.suite.complain(&format!("{e:#}"), cx);
                }
                // As when the window is closed.
                self.suite.leave(cx);
                cx.quit();
            }
            Updating::Failed => cx.open_url(&release.url),
            Updating::No if release.archive.is_none() => cx.open_url(&release.url),
            Updating::No => {
                self.updating = Updating::Getting;
                cx.notify();
                let release = release.clone();
                let work = cx.background_spawn(async move { update::put(&release) });
                cx.spawn(async move |this, cx| {
                    let done = work.await;
                    this.update(cx, |this, cx| {
                        this.updating = match done {
                            Ok(()) => Updating::Done,
                            Err(e) => {
                                this.suite.complain(&format!("{e:#}"), cx);
                                Updating::Failed
                            }
                        };
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
    }
}

/// Once a day, and nothing is said when it fails: it is only a convenience.
fn look_for_newer(cx: &mut Context<Shell>) {
    let prefs = Prefs::load();
    if !prefs.look_for_newer || !update::due(prefs.update_checked) {
        return;
    }
    let work = cx.background_spawn(async { update::newer() });
    cx.spawn(async move |this, cx| {
        let newer = match work.await {
            Ok(newer) => newer,
            Err(e) => return log::warn!("update check: {e:#}"),
        };
        this.update(cx, |this, cx| {
            // A newer one is told every time, until it is there.
            if newer.is_none() {
                this.studio.update(cx, |s, _| {
                    s.prefs.update_checked = update::now();
                    s.prefs.save();
                });
            }
            this.newer = newer;
            cx.notify();
        })
        .ok();
    })
    .detach();
}

/// The colours a person may choose: the palette's three, and the waveform's.
fn drawn_with(p: &Player) -> [Rgb; 4] {
    let [quiet, medium, loud] = p.drawing.look.custom;
    [quiet, medium, loud, p.drawing.wave]
}

fn rgb_of(c: Hsla) -> Rgb {
    let c = c.to_rgb();
    [c.r, c.g, c.b].map(|v| (v * 255.0).round() as u8)
}

/// Something to press in the title bar. Windows moves the window by all of the
/// bar that nothing covers, and a button alone does not count as covering it.
pub fn clicked(what: impl IntoElement) -> impl IntoElement {
    div().flex_none().occlude().child(what)
}

/// The system's own window for files did not open.
fn no_dialog(shell: &WeakEntity<Shell>, e: &anyhow::Error, cx: &mut AsyncApp) {
    let e = format!("{}: {e:#}", text::NO_DIALOG);
    shell
        .update(cx, |this, cx| this.suite.complain(&e, cx))
        .ok();
}

/// The Studio lives between one drawing and the next: the microphone's level,
/// the spreadsheet that is saved.
fn keep_time(studio: &Entity<Studio>, cx: &mut Context<Shell>) {
    let studio = studio.downgrade();
    cx.spawn(async move |_, cx| {
        loop {
            cx.background_executor().timer(BEAT).await;
            let going = studio.update(cx, |s, cx| {
                if s.tick(cx) {
                    cx.notify();
                }
            });
            if going.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::front::set_scale(window.scale_factor());
        if self.player.update(cx, |p, _| p.tick()) {
            window.request_animation_frame();
        }
        // Dragged out again.
        if self.studio.read(cx).landing.is_some() && !cx.has_active_drag() {
            self.studio.update(cx, |s, _| s.landing = None);
        }
        if self.studio.read(cx).sliding() {
            window.request_animation_frame();
        }
        let wide = f32::from(window.viewport_size().width);
        self.studio.update(cx, |s, _| s.fit_in(wide));
        let moving = self.studio.read(cx).moving();
        if moving {
            self.studio.update(cx, |s, cx| s.tick(cx));
            window.request_animation_frame();
        }
        let p = self.player.read(cx);
        let (part, open) = (p.part, p.audio.is_some());
        let hint = match (p.busy, &p.error) {
            (_, Some(e)) => e.clone(),
            (Some(b), _) => format!("{b}…"),
            _ => keys::first("open").map_or(String::new(), |k| text::or_open(&k)),
        };
        let root = v_flex()
            .id("auriscope")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(theme::back())
            .text_color(theme::ink())
            .on_action(cx.listener(|this, p: &Press, _, cx| this.pressed(p.id, cx)));
        let studio = part == Part::Studio;
        root.on_mouse_move(cx.listener(|this, e, _, cx| this.moved(e, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.up(cx)))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let paths = e.drag(cx).paths().to_vec();
                    this.dragged(&paths, e.event.position, cx);
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let paths = paths.paths().to_vec();
                this.dropped(paths, window.mouse_position(), cx);
            }))
            .child(self.title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .map(|h| match (part, open) {
                        (Part::Studio, _) => h.child(self.stage(cx)),
                        (_, false) => h.child(self.blank(hint, cx)),
                        _ => h.child(self.sound(cx)).child(self.side(cx)),
                    }),
            )
            .map(|v| match part {
                Part::Player => v.child(self.transport(cx)),
                Part::Studio => v.children(self.deck(cx)),
            })
            .when(studio, |v| v.children(performance::panel(self, cx)))
            .when(studio, |v| v.children(mixdown::panel(self, cx)))
            .when(studio, |v| v.children(history::panel(self, cx)))
            .when(studio, |v| {
                v.children(incoming::panel(self.studio.read(cx), &self.suite))
            })
            .children(settings::panel(self, cx))
            .children(adding::panel(self, cx))
            .children(menus::panel(self, window))
            .child(follower(cx.entity()))
    }
}
