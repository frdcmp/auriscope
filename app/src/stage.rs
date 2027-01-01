//! The Studio in the window: the effects at the left, the tracks and their
//! clips under the pointer, and the deck at the bottom.

use auriscope::analysis::amp_to_db;
use auriscope::audio::input;
use auriscope::project::{Loop, MASTER, Marker, Project, Rack, Track, VOLUME, bare, pair};
use auriscope::tempo::{Grid, Ruler, Signature};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Selectable as _, Side, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, CursorStyle, Div, DragMoveEvent, Entity,
    Focusable as _, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, Render, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, linear_color_stop,
    linear_gradient, px,
};

use crate::control::{Command, Page, Said, Tool};
use crate::floating::power;
use crate::menus;
use crate::rack::Knob;
use crate::side::{adds, asks, chain_menu, chain_name, choice, heading};
use crate::studio::{Clip, Grip, Phase, RATE, Studio, pulled};
use crate::suite::Suite;
use crate::track::{
    self, Edge, Hold, flag_at, hold, lane_at, lanes, loop_at, on_master, reference_at, secs,
    section_at, time_at,
};
use crate::window::{CLICK, Held, Shell};
use crate::{keys, press, text, theme, views};

/// One ring or two: how many channels a track has.
fn channels(suite: &Suite, i: usize, t: &Track) -> impl IntoElement + use<> {
    let suite = suite.clone();
    let stereo = t.stereo;
    let tip = match (i == OUT || t.group, stereo) {
        (false, true) => text::STEREO,
        (false, false) => text::MONO,
        (true, true) => text::MASTER_STEREO,
        (true, false) => text::MASTER_MONO,
    };
    let command = Command::TrackStereo {
        on: !stereo,
        track: Some(t.name.clone()),
    };
    let ring = || {
        div()
            .size(px(9.))
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(theme::soft())
    };
    h_flex()
        // Another one when it changes: what it said before goes away.
        .id((if stereo { "stereo" } else { "mono" }, i))
        .h(px(20.))
        .px_1()
        .flex_none()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|d| d.bg(theme::card()))
        .child(ring())
        .when(stereo, |h| h.child(ring().ml(px(-4.))))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            suite.press(command.clone(), cx);
        })
}

/// Takes the track out, but asks first.
fn remove_track(
    suite: &Suite,
    t: &Track,
    inside: (usize, usize),
    open: bool,
    cx: &Context<Shell>,
) -> impl IntoElement + use<> {
    let (suite, name) = (suite.clone(), t.name.clone());
    let says = match (t.group, t.folder) {
        (true, _) => text::REMOVE_GROUP_IS.to_owned(),
        (_, true) => text::REMOVE_FOLDER_IS.to_owned(),
        _ => text::goes_with_it(inside),
    };
    // Of this track: of another it is not open any more.
    let (shell, asked) = (cx.entity().downgrade(), Some(t.name.clone()));
    Popover::new(SharedString::from(format!("remove-track {name}")))
        .open(open)
        .on_open_change(move |open, _, cx| {
            let (open, asked) = (*open, asked.clone());
            let set = move |this: &mut Shell, cx: &mut Context<Shell>| {
                this.removing = asked.clone().filter(|_| open);
                cx.notify();
            };
            shell.update(cx, set).ok();
        })
        .trigger(
            press::button("remove-track")
                .ghost()
                .xsmall()
                .icon(IconName::Trash)
                .tooltip(text::REMOVE_TRACK),
        )
        .content(move |_, _, cx| {
            let suite = suite.clone();
            v_flex()
                .w(px(250.))
                .gap_2()
                .text_size(px(13.))
                .font_weight(FontWeight::NORMAL)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text::remove_track(&name)),
                )
                .child(div().text_color(theme::soft()).child(says.clone()))
                .child(
                    h_flex()
                        .mt_1()
                        .gap_2()
                        .justify_end()
                        .child(
                            press::button("keep-track")
                                .small()
                                .label(text::CANCEL)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.dismiss(window, cx);
                                })),
                        )
                        .child(
                            press::button("remove-track-yes")
                                .small()
                                .danger()
                                .label(text::REMOVE)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dismiss(window, cx);
                                    suite.press(Command::RemoveTrack, cx);
                                })),
                        ),
                )
        })
}

fn number(ink: gpui_kit::Hsla) -> gpui_kit::Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(ink)
}

/// Of what a track goes from and to: how wide.
const LABEL: f32 = 64.0;

/// What a track records from and where it goes, to be chosen; of a group what goes
/// to it.
fn route(
    suite: &Suite,
    s: &Studio,
    p: &Project,
    track: usize,
    shell: WeakEntity<Shell>,
) -> impl IntoElement + use<> {
    let (suite, plays) = (suite.clone(), suite.clone());
    let Some(t) = p.tracks.get(track) else {
        return v_flex();
    };
    if t.folder {
        let own = p.within(track).into_iter().filter(|i| !p.tracks[*i].folder);
        let own: Vec<_> = own.map(|i| p.tracks[i].name.clone()).collect();
        let says = match own.is_empty() {
            true => div().text_color(theme::dim()).child(text::FOLDER_EMPTY),
            false => div().child(own.join(", ")),
        };
        return v_flex().text_size(px(12.5)).child(says);
    }
    let now = p.output(track);
    let now = now.map_or(MASTER, |g| &p.tracks[g].name).to_owned();
    let (outputs, to) = (menus::Outputs::of(p, track), suite.clone());
    let from: Vec<_> = (0..p.tracks.len())
        .filter(|i| p.output(*i) == Some(track))
        .map(|i| p.tracks[i].name.clone())
        .collect();
    let line = |what: &'static str| {
        h_flex().gap_2().text_size(px(12.5)).child(
            div()
                .w(px(LABEL))
                .flex_none()
                .text_color(theme::dim())
                .child(what),
        )
    };
    let menu = press::select(
        "track-output",
        now,
        px(RACK - 24. - LABEL - 8.),
        move |menu, _, _| match &outputs {
            Some(o) => o.menu(&suite, menu),
            None => menu,
        },
    );
    v_flex()
        .gap_1p5()
        .when(!t.group, |v| {
            let wide = px(RACK - 24. - LABEL - 8.);
            let usual = text::usual_inputs(s.usual_inputs(t.stereo).as_deref());
            let chosen = t.inputs();
            let now = chosen.as_deref().map_or(usual.clone(), text::inputs);
            let has = s.mic.as_ref().map_or(0, |m| m.channels);
            let mut all: Vec<_> = match t.stereo {
                true => (1..has).step_by(2).map(pair).collect(),
                false => (1..=has).map(|n| vec![n]).collect(),
            };
            // Of another microphone: it is still what it says.
            all.extend(chosen.clone().filter(|c| !all.contains(c)));
            let (suite, track) = (to, Some(t.name.clone()));
            let menu = press::select("track-input", now, wide, move |menu, _, _| {
                let item = |label, on, number| {
                    let track = track.clone();
                    pick(&suite, label, on, Command::TrackInput { number, track })
                };
                let menu = menu.item(item(usual.clone(), chosen.is_none(), None));
                all.iter().fold(menu, |menu, of| {
                    let on = chosen.as_ref() == Some(of);
                    menu.item(item(text::inputs(of), on, of.first().copied()))
                })
            });
            v.child(line(text::INPUT).child(menu))
        })
        .when(!t.group, |v| {
            let menu = instrument(&plays, t, shell);
            v.child(line(text::INSTRUMENT).child(menu))
        })
        .when(t.group, |v| {
            let from = match from.is_empty() {
                true => div().text_color(theme::dim()).child(text::NO_INPUT),
                false => div().child(from.join(", ")),
            };
            v.child(
                line(text::INPUT)
                    .items_start()
                    .child(from.flex_1().min_w_0()),
            )
        })
        .child(line(text::OUTPUT).child(menu))
}

/// What plays the notes of a track, and its window.
fn instrument(suite: &Suite, t: &Track, shell: WeakEntity<Shell>) -> impl IntoElement + use<> {
    let track = t.name.clone();
    let now = t.instrument.as_ref();
    let edit = Command::ShowInstrument {
        on: true,
        track: Some(track.clone()),
    };
    let edit = now.is_some().then(|| {
        act(suite, "track-instrument-edit", "", "", edit)
            .small()
            .icon(IconName::Piano)
            .tooltip(text::EDIT_INSTRUMENT)
    });
    let beside = if edit.is_some() { 32. } else { 0. };
    let label = now.map_or(text::NONE.into(), ToString::to_string);
    let button = press::button("track-instrument")
        .small()
        .w(px(RACK - 24. - LABEL - 8. - beside))
        .label(label)
        .dropdown_caret(true);
    let button = asks(button, shell, move |this, at, window, cx| {
        this.ask_instrument(at, track.clone(), window, cx);
    });
    h_flex().gap_1().child(button).children(edit)
}

/// What goes to the master, and what plays it.
fn into_master(s: &Studio, p: &Project) -> gpui_kit::Div {
    let from = (0..p.tracks.len()).filter(|i| p.output(*i).is_none());
    let from: Vec<_> = from.map(|i| p.tracks[i].name.clone()).collect();
    let out = s.prefs.speakers.as_deref().unwrap_or(text::SYSTEM_OUTPUT);
    let line = |what: &'static str, says: String| {
        h_flex()
            .gap_2()
            .items_start()
            .text_size(px(12.5))
            .child(
                div()
                    .w(px(LABEL))
                    .flex_none()
                    .text_color(theme::dim())
                    .child(what),
            )
            .child(div().flex_1().min_w_0().child(says))
    };
    v_flex()
        .gap_1p5()
        .child(line(text::INPUT, from.join(", ")))
        .child(line(text::OUTPUT, out.to_owned()))
}

/// The bar that scrolls the tracks: how wide.
const BAR: f32 = 12.0;

/// How tall it is, and its handle.
fn bar(lanes: &track::Lanes, high: f32) -> (f32, f32) {
    let room = high.max(1.0);
    let part = room / (room + lanes.over());
    (room, (room * part).max(32.0).min(room))
}

/// The track under the pointer, when a clip or a marker can be on it.
fn audio_at(s: &Studio, b: gpui_kit::Bounds<Pixels>, y: Pixels) -> Option<usize> {
    let lane = lane_at(s, b, y)?;
    s.project()
        .is_some_and(|p| p.tracks[lane].holds())
        .then_some(lane)
}

/// How near a snap is felt, in pixels.
const PULL: f32 = 8.0;
/// The column of the effects, and that of the tracks' names.
const RACK: f32 = 244.0;
const NAMES: f32 = 168.0;
/// How far to the right what is in a folder is.
const DEEP: f32 = 8.0;

/// What is being pulled about on the timeline.
pub enum Pull {
    /// The playhead, by the times.
    Head,
    /// Where a part of the song starts.
    Section {
        key: String,
        of: usize,
        at: Point<Pixels>,
        moved: bool,
        edge: bool,
    },
    /// The loop, or a new one from here.
    Loop {
        was: Option<Loop>,
        edge: Option<Edge>,
        from: f64,
        at: Point<Pixels>,
        moved: bool,
    },
    /// The lower edge of a track, by its number: how tall it was, and where the
    /// pointer took it. `all`: the others are made as tall.
    Height {
        lane: usize,
        high: f32,
        at: Pixels,
        all: bool,
    },
    /// Of a clip as it was, and the key its changes go by.
    Piece {
        was: Box<Clip>,
        key: String,
        piece: usize,
        grip: Grip,
        at: Point<Pixels>,
        moved: bool,
    },
    Marker {
        was: Box<Marker>,
        key: String,
        of: usize,
        edge: Edge,
        at: Point<Pixels>,
        moved: bool,
    },
    Clip {
        was: Box<Clip>,
        key: String,
        /// How far from its start it was taken.
        into: f64,
        at: Point<Pixels>,
        moved: bool,
    },
    Select {
        from: f64,
        at: Point<Pixels>,
        moved: bool,
    },
    Pan(Pixels),
    /// The bar at the right: where the pointer took it, and how far down it was.
    Scroll {
        at: Pixels,
        was: f32,
    },
}

/// A track lower than this has no room for its buttons.
pub const LOW: f32 = 60.0;
/// The master among the tracks: after all of them, and always there.
const OUT: usize = usize::MAX - 1;
/// So many places for effects are shown at least.
const SLOTS: usize = 6;
/// How tall the channel is, at the bottom of the panel.
const STRIP: f32 = 250.0;
/// How wide the name of something is at least, while it is typed.
const NAMED: f32 = 110.0;
/// What there is of a track to take it by, to make it taller.
const EDGE: f32 = 6.0;

/// What is being called something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Marker,
    Section,
    Clip,
    Track,
    Preset,
    ExportName,
    Direction,
    Seconds,
    Bpm,
}

impl What {
    /// There is no Enter to wait for: leaving it is enough.
    fn stays(self) -> bool {
        matches!(self, Self::ExportName | Self::Direction | Self::Seconds)
    }
}

pub struct Typing {
    pub what: What,
    /// The marker that was chosen then.
    of: Option<String>,
    pub input: Entity<InputState>,
    _heard: Subscription,
}

/// An effect that is being carried to another place of the list.
#[derive(Clone)]
struct Carried {
    /// Its number, from 1.
    number: usize,
}

/// A track that is being carried up or down the list.
#[derive(Clone)]
struct CarriedTrack {
    /// Its place, from 0.
    from: usize,
}

/// Under the pointer while something is dragged there is nothing: where it goes is
/// shown in the list itself.
struct Unseen;

impl Render for Unseen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub fn fader(db: f32) -> Knob {
    Knob {
        key: "fader".into(),
        label: text::VOLUME.into(),
        min: VOLUME.0.into(),
        max: VOLUME.1.into(),
        value: db.into(),
        unit: "dB",
    }
}

pub fn pan(to: f32) -> Knob {
    Knob {
        key: "pan".into(),
        label: text::PAN.into(),
        min: -1.0,
        max: 1.0,
        value: to.into(),
        unit: "",
    }
}

pub fn key_cap(s: impl Into<SharedString>) -> impl IntoElement {
    div()
        .px_1p5()
        .rounded(px(4.))
        .border_1()
        .border_color(theme::ink().opacity(0.18))
        .font_family(theme::MONO)
        .text_size(px(11.))
        .child(s.into())
}

/// A button with the key of its command on it.
pub fn act(
    suite: &Suite,
    id: &'static str,
    label: impl Into<SharedString>,
    key: &'static str,
    command: Command,
) -> Button {
    let suite = suite.clone();
    press::button(id)
        .label(label)
        .children(keys::first(key).map(key_cap))
        .on_click(move |_, _, cx| suite.press(command.clone(), cx))
}

/// The round button, and its key.
pub fn start_or_stop(recording: bool) -> Command {
    match recording {
        true => Command::Pause,
        false => Command::Record { again: false },
    }
}

/// M, S, FX: on, it has its colour, and the pointer over it only makes that a
/// little brighter or fainter.
fn switch(
    suite: &Suite,
    id: (&'static str, usize),
    label: &'static str,
    on: bool,
    colour: gpui_kit::Hsla,
    command: Command,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    drawn(suite, id, label, on, colour, command)
}

/// The same, with a drawing for its name.
fn drawn(
    suite: &Suite,
    id: (&'static str, usize),
    label: impl IntoElement,
    on: bool,
    colour: gpui_kit::Hsla,
    command: Command,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let suite = suite.clone();
    div()
        .id(id)
        .h(px(18.))
        .min_w(px(18.))
        .px_1()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| match on {
            true => d
                .bg(colour)
                .text_color(theme::on_accent())
                .hover(|d| d.bg(colour.opacity(0.85))),
            false => d
                .bg(theme::ink().opacity(0.07))
                .text_color(theme::ink())
                .hover(|d| d.bg(theme::ink().opacity(0.16))),
        })
        .child(label)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            suite.press(command.clone(), cx);
        })
}

pub fn lit(b: Button, on: bool) -> Button {
    if on {
        // Selected, the pointer over it does not take its colour away.
        b.selected(true)
            .bg(theme::accent().opacity(0.16))
            .text_color(theme::accent())
    } else {
        b
    }
}

impl Shell {
    // ---- the pointer -------------------------------------------------------

    fn track_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.typing = None;
        if e.button == MouseButton::Middle {
            self.pull = Some(Pull::Pan(e.position.x));
            return;
        }
        let b = self.track.get();
        let s = self.studio.read(cx);
        if s.recording() {
            return;
        }
        let t = time_at(s.view, b, e.position.x);
        let line = s.on_line(t);
        // Of this pull, and of no other.
        self.pulls += 1;
        let key = format!("pull {}", self.pulls);
        if let Some((of, edge)) = flag_at(s, b, e.position, e.click_count > 1) {
            let Some(was) = s.project().map(|p| p.markers[of].clone()) else {
                return;
            };
            self.studio.update(cx, |s, cx| {
                s.choose_marker(of);
                cx.notify();
            });
            if e.click_count > 1 {
                let name = bare(&was.track, &was.file).to_owned();
                self.start_typing(What::Marker, name, window, cx);
                return;
            }
            self.pull = Some(Pull::Marker {
                was: Box::new(was),
                key,
                of,
                edge,
                at: e.position,
                moved: false,
            });
            return;
        }
        if e.button == MouseButton::Left
            && let Some(of) = reference_at(s, b, e.position)
        {
            let which = s.project().and_then(|p| p.reference(of));
            self.studio.update(cx, |s, _| s.choose_marker(of));
            self.run(Command::PlayClip { which }, cx);
            return;
        }
        if let Some((of, edge)) = section_at(s, b, e.position) {
            let name = s.project().map(|p| p.sections[of].name.clone());
            if e.click_count > 1 {
                self.studio.update(cx, |s, _| s.section = Some(of));
                self.start_typing(What::Section, name.unwrap_or_default(), window, cx);
                return;
            }
            self.pull = Some(Pull::Section {
                key,
                of,
                at: e.position,
                moved: false,
                edge,
            });
            return;
        }
        if e.button == MouseButton::Left
            && let Some(edge) = loop_at(s, b, e.position)
        {
            self.pull = Some(Pull::Loop {
                was: s.loop_now(),
                edge,
                from: t,
                at: e.position,
                moved: false,
            });
            return;
        }
        // On the times: the playhead.
        let master = on_master(s, b, e.position.y);
        let Some(lane) = lane_at(s, b, e.position.y) else {
            // Or on the master: there is nothing on it.
            self.studio.update(cx, |s, cx| {
                if master {
                    s.rack = Rack::Master;
                }
                (s.selection, s.section, s.picked) = (None, None, false);
                s.seek(line);
                cx.notify();
            });
            self.pull = Some(Pull::Head);
            return;
        };
        let held = hold(s, b, e.position).map(|(i, h)| (s.clips[i].clone(), h));
        let tool = s.tool;
        self.studio.update(cx, |s, cx| {
            s.track = lane;
            s.off_master();
            (s.picked, s.section) = (held.is_some(), None);
            if let Some((c, h)) = &held {
                let piece = match h {
                    Hold::Piece(p, _) => *p,
                    Hold::Clip => 0,
                };
                s.choose(c.of, piece);
            }
            cx.notify();
        });
        match (tool, held) {
            (Tool::Split, Some(_)) => {
                self.studio.update(cx, |s, _| s.seek(line));
                self.run(Command::Split, cx);
            }
            (Tool::Move, Some((was, Hold::Clip))) => {
                if e.click_count > 1 {
                    let name = self.studio.read(cx).sheet().map(|c| c.name.clone());
                    self.start_typing(What::Clip, name.unwrap_or_default(), window, cx);
                    return;
                }
                self.pull = Some(Pull::Clip {
                    into: t - was.start(),
                    was: Box::new(was),
                    key,
                    at: e.position,
                    moved: false,
                });
            }
            (Tool::Move, Some((was, Hold::Piece(piece, grip)))) => {
                self.pull = Some(Pull::Piece {
                    was: Box::new(was),
                    key,
                    piece,
                    grip,
                    at: e.position,
                    moved: false,
                });
            }
            _ => {
                self.pull = Some(Pull::Select {
                    from: t,
                    at: e.position,
                    moved: false,
                });
            }
        }
    }

    pub fn pulling(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button.is_none() && self.pull.is_some() {
            self.let_go(cx);
        }
        let b = self.track.get();
        let s = self.studio.read(cx);
        let t = time_at(s.view, b, e.position.x);
        let far = |at: &Point<Pixels>| {
            let d = e.position - *at;
            f32::from(d.x).abs().max(f32::from(d.y).abs()) > CLICK
        };
        let near = if s.snap { secs(s.view, b, PULL) } else { 0.0 };
        // A piece is moved inside its clip; to another track the clip goes, with
        // all its pieces as they were.
        if let Some(Pull::Piece {
            was,
            key,
            grip: Grip::Body(_),
            at,
            ..
        }) = &self.pull
            && audio_at(s, b, e.position.y).is_some_and(|lane| lane != was.lane)
        {
            self.pull = Some(Pull::Clip {
                into: time_at(s.view, b, at.x) - was.start(),
                was: was.clone(),
                key: key.clone(),
                at: *at,
                moved: true,
            });
        }
        match &mut self.pull {
            Some(Pull::Height {
                lane,
                high,
                at,
                all,
            }) => {
                // With all of them, those over it get taller as well.
                let s = self.studio.read(cx);
                let own = lanes(s, f32::from(self.track.get().size.height)).listed(*lane);
                let of = if *all { own + 1 } else { 1 };
                let to = *high + f32::from(e.position.y - *at) / of as f32;
                let (lane, all) = (*lane, *all);
                self.studio.update(cx, |s, cx| {
                    s.set_heights(|i, _| (all || i == lane).then_some(Some(to)));
                    cx.notify();
                });
            }
            Some(Pull::Piece {
                was,
                key,
                piece,
                grip,
                at,
                moved,
            }) => {
                *moved |= far(at);
                if !*moved {
                    return;
                }
                let t = snapped(t, *grip, *piece, was, s, near);
                let long = was.sound.audio.info.duration_secs();
                let edit = pulled(&was.edit, *piece, *grip, was.within(t), long);
                self.studio.update(cx, |s, cx| {
                    if let Err(e) = s.put_edit(key, was, &edit) {
                        s.say(e);
                    }
                    cx.notify();
                });
            }
            Some(Pull::Marker {
                was,
                key,
                of,
                edge,
                at,
                moved,
            }) => {
                *moved |= far(at);
                if !*moved {
                    return;
                }
                let (a, z) = (was.start, was.end);
                let stops = stops(s, None);
                let (to, carry) = match edge {
                    Edge::Body(into) => {
                        let to = settled(t - *into, &[0.0, z - a], &stops, near);
                        let to = lined(s, t - *into).unwrap_or(to).max(0.0);
                        ((to, to + z - a), true)
                    }
                    edge => {
                        let to = settled(t, &[0.0], &stops, near);
                        let to = lined(s, t).unwrap_or(to).max(0.0);
                        let from = matches!(edge, Edge::From);
                        (if from { (to, z) } else { (a, to) }, false)
                    }
                };
                // By its body, to another track as well.
                let lane = audio_at(s, b, e.position.y).filter(|_| carry);
                self.studio.update(cx, |s, cx| {
                    if let Err(e) = s.place_marker(key, *of, to, carry, lane) {
                        s.say(e);
                    }
                    cx.notify();
                });
            }
            Some(Pull::Clip {
                was,
                key,
                into,
                at,
                moved,
            }) => {
                *moved |= far(at);
                if !*moved {
                    return;
                }
                let long = was.end() - was.start();
                let to = settled(t - *into, &[0.0, long], &stops(s, Some(was.of)), near);
                let to = lined(s, t - *into).unwrap_or(to);
                // A line stays on its row while the pointer is off the tracks.
                let lane = audio_at(s, b, e.position.y).unwrap_or(was.lane);
                self.studio.update(cx, |s, cx| {
                    if let Err(e) = s.move_clip(key, was.of, to, Some(lane)) {
                        s.say(e);
                    }
                    cx.notify();
                });
            }
            Some(Pull::Select { from, at, moved }) => {
                *moved |= far(at);
                if *moved {
                    let from = *from;
                    self.studio.update(cx, |s, cx| {
                        s.select(s.on_line(from), s.on_line(t));
                        cx.notify();
                    });
                }
            }
            Some(Pull::Section {
                key,
                of,
                at,
                moved,
                edge,
            }) => {
                *moved |= *edge && far(at);
                if !*moved {
                    return;
                }
                let to = settled(t, &[0.0], &stops(s, None), near);
                let to = lined(s, t).unwrap_or(to).max(0.0);
                let (key, of) = (key.clone(), *of);
                self.studio.update(cx, |s, cx| {
                    let moved = |s: &mut auriscope::project::Session| {
                        s.project.move_section(of, to);
                        Ok(())
                    };
                    s.change(&key, moved).ok();
                    cx.notify();
                });
            }
            Some(Pull::Loop {
                was,
                edge,
                from,
                at,
                moved,
            }) => {
                *moved |= far(at);
                if !*moved {
                    return;
                }
                let stops = stops(s, None);
                let free = |t: f64| settled(t, &[0.0], &stops, near);
                let place = |t: f64| lined(s, t).unwrap_or_else(|| free(t)).max(0.0);
                let (a, z, on) = match (*was, *edge) {
                    (Some(l), Some(Edge::From)) => (place(t), l.to, l.on),
                    (Some(l), Some(Edge::To)) => (l.from, place(t), l.on),
                    (Some(l), Some(Edge::Body(into))) => {
                        let to = place(t - into);
                        (to, to + l.to - l.from, l.on)
                    }
                    _ => (place(*from), place(t), true),
                };
                self.studio.update(cx, |s, cx| {
                    s.set_loop(a, z, on);
                    cx.notify();
                });
            }
            Some(Pull::Head) => {
                let t = time_at(self.studio.read(cx).view, b, e.position.x);
                self.studio.update(cx, |s, cx| {
                    s.seek(s.on_line(t));
                    cx.notify();
                });
            }
            Some(Pull::Scroll { at, was }) => {
                let high = f32::from(b.size.height);
                let (at, was) = (*at, *was);
                self.studio.update(cx, |s, cx| {
                    let lanes = lanes(s, high);
                    let (room, thumb) = bar(&lanes, high - track::ruler(s));
                    let by = f32::from(e.position.y - at) * lanes.over() / (room - thumb).max(1.0);
                    s.scroll = (was + by).clamp(0.0, lanes.over());
                    cx.notify();
                });
            }
            Some(Pull::Pan(last)) => {
                let by = *last - e.position.x;
                *last = e.position.x;
                self.studio.update(cx, |s, cx| {
                    let by = secs(s.view, b, by.into()) * RATE;
                    s.along(by);
                    cx.notify();
                });
            }
            None => {}
        }
    }

    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        let b = self.track.get();
        // A click: the playhead goes there.
        let pull = self.pull.take();
        if let Some(Pull::Section { of, moved, .. }) = pull {
            if !moved {
                self.studio.update(cx, |s, cx| {
                    s.go_section(of);
                    cx.notify();
                });
            }
            return;
        }
        // On its bar: on or off. Beside it, as on the times.
        if let Some(Pull::Loop {
            was,
            edge,
            from,
            moved: false,
            ..
        }) = pull
        {
            self.studio.update(cx, |s, cx| {
                match was.filter(|_| edge.is_some()) {
                    Some(l) => s.set_loop(l.from, l.to, !l.on),
                    None => s.seek(s.on_line(from)),
                }
                cx.notify();
            });
            return;
        }
        // The one that was pressed, and not another at the same time.
        let marker = match &pull {
            Some(Pull::Marker { of, .. }) => Some(*of),
            _ => None,
        };
        if let Some(
            Pull::Piece {
                at, moved: false, ..
            }
            | Pull::Marker {
                at, moved: false, ..
            }
            | Pull::Clip {
                at, moved: false, ..
            }
            | Pull::Select {
                at, moved: false, ..
            },
        ) = pull
        {
            self.studio.update(cx, |s, cx| {
                s.selection = None;
                s.seek(s.on_line(time_at(s.view, b, at.x)));
                if let Some(of) = marker {
                    s.choose_marker(of);
                }
                cx.notify();
            });
        }
    }

    /// Twice, and it is as tall as it was at first.
    fn hold_edge(&mut self, lane: usize, high: f32, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let all = e.modifiers.control || e.modifiers.platform;
        if e.click_count > 1 {
            self.studio.update(cx, |s, cx| {
                s.set_heights(|i, _| (all || i == lane).then_some(None));
                cx.notify();
            });
            return;
        }
        self.pull = Some(Pull::Height {
            lane,
            high,
            at: e.position.y,
            all,
        });
    }

    /// Up and down the tracks.
    fn scroll_tracks(&mut self, by: f32, cx: &mut Context<Self>) {
        let space = f32::from(self.track.get().size.height);
        self.studio.update(cx, |s, cx| {
            s.scroll = (s.scroll - by).clamp(0.0, lanes(s, space).over());
            cx.notify();
        });
    }

    /// How far down the tracks are, at their right; none when all are in sight.
    fn scroller(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        let high = f32::from(self.track.get().size.height);
        let lanes = lanes(s, high);
        let over = lanes.over();
        if over < 1.0 {
            return None;
        }
        let above = track::ruler(s);
        let (room, thumb) = bar(&lanes, high - above);
        let top = s.scroll / over * (room - thumb);
        let held = matches!(self.pull, Some(Pull::Scroll { .. }));
        Some(
            div()
                .id("tracks-bar")
                .group("tracks-bar")
                .absolute()
                .top(px(above))
                .bottom_0()
                .right_0()
                .w(px(BAR))
                .occlude()
                .cursor_default()
                .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                    let by = f32::from(e.delta.pixel_delta(px(40.0)).y);
                    this.scroll_tracks(by, cx);
                }))
                // Over it nothing else hears the pointer.
                .on_mouse_move(cx.listener(|this, e, _, cx| this.pulling(e, cx)))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.let_go(cx);
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        let at = f32::from(e.position.y - this.track.get().top()) - above;
                        // Beside the handle, that comes under the pointer first.
                        if !(top..=top + thumb).contains(&at) {
                            let to = (at - thumb / 2.0) / (room - thumb).max(1.0) * over;
                            let was = this.studio.read(cx).scroll;
                            this.scroll_tracks(was - to, cx);
                        }
                        let was = this.studio.read(cx).scroll;
                        this.pull = Some(Pull::Scroll {
                            at: e.position.y,
                            was,
                        });
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .right(px(2.))
                        .w(px(BAR - 4.))
                        .h(px(thumb))
                        .rounded_full()
                        .bg(theme::ink().opacity(if held { 0.45 } else { 0.22 }))
                        .group_hover("tracks-bar", |d| d.bg(theme::ink().opacity(0.4))),
                ),
        )
    }

    /// Up and down the tracks, as in Cubase; with Ctrl closer and further, with
    /// Shift, or sideways, along.
    fn track_wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let b = self.track.get();
        let d = e.delta.pixel_delta(px(40.0));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let sideways = dx.abs() > dy.abs();
        let closer = e.modifiers.secondary(cx);
        if !closer && !sideways && !e.modifiers.shift {
            return self.scroll_tracks(dy, cx);
        }
        self.studio.update(cx, |s, cx| {
            if closer {
                let t = time_at(s.view, b, e.position.x) * RATE;
                let at = ((t - s.view.start) / s.view.len()).clamp(0.0, 1.0);
                s.zoom(f64::from(-dy * 0.005).exp(), at);
            } else {
                let by = if sideways { dx } else { dy };
                s.along(secs(s.view, b, -by) * RATE);
            }
            cx.notify();
        });
    }

    fn pointer(&self, s: &Studio) -> CursorStyle {
        let held = match &self.pull {
            Some(Pull::Pan(_)) => return CursorStyle::ClosedHand,
            Some(Pull::Height { .. }) => return CursorStyle::ResizeRow,
            Some(Pull::Marker { edge, .. }) => {
                return match edge {
                    Edge::Body(_) => CursorStyle::ClosedHand,
                    _ => CursorStyle::ResizeLeftRight,
                };
            }
            Some(Pull::Section { edge: true, .. }) => return CursorStyle::ResizeLeftRight,
            Some(Pull::Loop { edge, .. }) => {
                return match edge {
                    Some(Edge::Body(_)) => CursorStyle::ClosedHand,
                    _ => CursorStyle::ResizeLeftRight,
                };
            }
            Some(Pull::Clip { moved: true, .. }) => return CursorStyle::ClosedHand,
            Some(Pull::Select { .. }) => return CursorStyle::IBeam,
            Some(Pull::Piece { piece, grip, .. }) => Some(Hold::Piece(*piece, *grip)),
            _ => self
                .hover
                .filter(|_| s.tool == Tool::Move)
                .and_then(|at| hold(s, self.track.get(), at))
                .map(|h| h.1),
        };
        let part = self
            .hover
            .and_then(|at| section_at(s, self.track.get(), at));
        if let Some((_, edge)) = part {
            return match edge {
                true => CursorStyle::ResizeLeftRight,
                false => CursorStyle::PointingHand,
            };
        }
        let around = self.hover.and_then(|at| loop_at(s, self.track.get(), at));
        match around {
            Some(Some(Edge::Body(_))) => return CursorStyle::OpenHand,
            Some(Some(_)) => return CursorStyle::ResizeLeftRight,
            Some(None) => return CursorStyle::Crosshair,
            None => {}
        }
        let flag = self
            .hover
            .and_then(|at| flag_at(s, self.track.get(), at, false));
        match flag {
            Some((_, Edge::Body(_))) => return CursorStyle::OpenHand,
            Some(_) => return CursorStyle::ResizeLeftRight,
            None => {}
        }
        let name = self
            .hover
            .and_then(|at| reference_at(s, self.track.get(), at));
        if name.is_some() {
            return CursorStyle::PointingHand;
        }
        match (held, s.tool) {
            (Some(Hold::Piece(_, Grip::From | Grip::To)), _) => CursorStyle::ResizeLeftRight,
            (Some(Hold::Piece(_, Grip::FadeIn | Grip::FadeOut)), _) => CursorStyle::PointingHand,
            (Some(_), _) => CursorStyle::OpenHand,
            (None, Tool::Select) => CursorStyle::IBeam,
            (None, Tool::Split) => CursorStyle::Crosshair,
            _ => CursorStyle::Arrow,
        }
    }

    // ---- names ---------------------------------------------------------------

    pub fn start_typing(
        &mut self,
        what: What,
        now: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let new = InputState::new(window, cx).default_value(now);
            match what {
                What::Preset => new.placeholder(text::CHAIN_NAME),
                _ => new,
            }
        });
        input.update(cx, |i, cx| i.select_all(window, cx));
        // Or the press that opened it gives the keys back to what was pressed.
        window.prevent_default();
        input.focus_handle(cx).focus(window, cx);
        let heard = cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
            let done = match e {
                InputEvent::PressEnter { .. } => true,
                InputEvent::Blur => false,
                _ => return,
            };
            let Some(typing) = this.typing.take() else {
                return;
            };
            let name = input.read(cx).value().trim().to_string();
            if done || typing.what.stays() {
                let command = match typing.what {
                    What::Marker => Command::RenameMarker {
                        name: this.in_folder(name, cx),
                    },
                    What::Section => Command::RenameSection { name },
                    What::Clip => Command::Rename { name },
                    What::Track => Command::RenameTrack { name },
                    What::Preset => Command::SavePreset { name },
                    What::ExportName => Command::ExportOptions {
                        words: vec![format!("name={name}")],
                    },
                    What::Direction => Command::Line {
                        line: typing.of,
                        what: Said::Direction(name),
                    },
                    What::Seconds => match Said::seconds(&name) {
                        Ok(what) => Command::Line {
                            line: typing.of,
                            what,
                        },
                        Err(e) => return this.suite.complain(&e, cx),
                    },
                    What::Bpm => Command::Bpm {
                        // What is no number is refused with the limits.
                        bpm: name.replace(',', ".").parse().unwrap_or(0.0),
                    },
                };
                this.run(command, cx);
            }
            this.done_typing(window, cx);
            cx.notify();
        });
        self.typing = Some(Typing {
            what,
            of: self.line_now(cx),
            input,
            _heard: heard,
        });
        cx.notify();
    }

    /// The new name of the chosen marker, in the folder it had, that is not shown
    /// when it is called as the track.
    fn in_folder(&self, name: String, cx: &App) -> String {
        let marker = self.studio.read(cx).marker();
        let was = marker.map(|m| m.file.strip_suffix(bare(&m.track, &m.file)).unwrap_or(""));
        match name.contains('/') || name.is_empty() {
            true => name,
            false => format!("{}{name}", was.unwrap_or("")),
        }
    }

    /// What finds the chosen marker again.
    pub fn line_now(&self, cx: &App) -> Option<String> {
        let s = self.studio.read(cx);
        s.project()
            .zip(s.mark)
            .filter(|(p, m)| *m < p.markers.len())
            .map(|(p, m)| p.called(m))
    }

    /// A name that can be changed: pressing it, it is typed.
    pub fn typed(&self, what: What, now: String, cx: &Context<Self>) -> AnyElement {
        if let Some(t) = self.typing.as_ref().filter(|t| t.what == what) {
            return div()
                .w_full()
                .max_w(px(320.))
                .child(Input::new(&t.input).small())
                .into_any_element();
        }
        let shown = now.clone();
        div()
            .id(SharedString::from(format!("type-{what:?}")))
            .min_w_0()
            .truncate()
            .px_1p5()
            .py_0p5()
            .rounded(px(4.))
            .cursor_text()
            .hover(|d| d.bg(theme::raised()))
            .child(shown)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_typing(what, now.clone(), window, cx);
            }))
            .into_any_element()
    }

    // ---- parts ---------------------------------------------------------------

    /// What the Studio adds to the bar at the top.
    pub fn studio_bar(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = self.studio.read(cx);
        if s.session.is_none() {
            return Vec::new();
        }
        let mic = match &s.mic {
            Ok(_) => mic_name(s),
            Err(_) => text::NO_MIC.into(),
        };
        let rate = s.project().map_or(0, |p| p.sample_rate);
        // Only said here: they are chosen in the settings.
        let audio = Command::Settings {
            page: Some(Page::Audio),
        };
        let says = text::audio(&mic, rate);
        let audio = match s.tight() {
            true => act(&self.suite, "audio", "", "", audio).tooltip(says),
            false => act(&self.suite, "audio", says, "", audio).tooltip(text::AUDIO_SETTINGS),
        };
        let audio = audio.ghost().small().icon(IconName::Mic).max_w(px(320.));
        let export = Command::ExportPanel { on: true };
        let export = act(&self.suite, "export", text::EXPORT, "", export)
            .small()
            .primary()
            .tooltip(keys::tip(text::EXPORT_HINT, "export"));
        vec![audio.into_any_element(), export.into_any_element()]
    }

    pub fn stage(&self, cx: &mut Context<Self>) -> AnyElement {
        // In a taller window there is less of them to scroll.
        let high = f32::from(self.track.get().size.height);
        let dragged = cx.has_active_drag();
        self.studio.update(cx, |s, _| {
            s.scroll = s.scroll.min(lanes(s, high).over());
            // Let go where nothing takes it.
            if !dragged {
                s.let_go();
            }
        });
        let s = self.studio.read(cx);
        if s.session.is_none() {
            return self.welcome(cx).into_any_element();
        }
        let pointer = self.pointer(s);

        h_flex()
            .flex_1()
            .min_w_0()
            .items_stretch()
            .when(s.inspects(), |h| h.child(self.inspector(cx)))
            .child(
                v_flex().flex_1().min_w_0().child(self.tools(cx)).child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .relative()
                        .on_drag_move(cx.listener(Self::carry))
                        .on_drop(cx.listener(|this, _: &CarriedTrack, _, cx| this.put(cx)))
                        .child(self.names(cx))
                        .child(
                            div()
                                .id("track")
                                .flex_1()
                                .min_w_0()
                                .cursor(pointer)
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::track_down))
                                .on_mouse_down(MouseButton::Middle, cx.listener(Self::track_down))
                                .on_mouse_down(MouseButton::Right, cx.listener(Self::timeline_menu))
                                .on_scroll(cx.listener(|this, e, _, cx| this.track_wheel(e, cx)))
                                .relative()
                                .child(track::track(&self.studio, self.track.clone()))
                                .children(self.naming(cx))
                                .children(self.scroller(cx)),
                        )
                        .children(self.lifted(cx)),
                ),
            )
            .into_any_element()
    }

    /// A track is dragged: which two it would go between.
    fn carry(
        &mut self,
        e: &DragMoveEvent<CarriedTrack>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const NEAR: f32 = 24.0;
        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
        let from = e.drag(cx).from;
        let above = track::ruler(self.studio.read(cx));
        let down = f32::from(e.event.position.y - e.bounds.top()) - above;
        let high = f32::from(e.bounds.size.height) - above;
        // At the ends it goes on to those that are out of sight.
        if down < NEAR {
            self.scroll_tracks(NEAR - down.max(0.0), cx);
        } else if down > high - NEAR {
            self.scroll_tracks(high - NEAR - down.min(high), cx);
        }
        self.studio.update(cx, |s, cx| {
            s.carry(from, down);
            cx.notify();
        });
    }

    /// It stays under the pointer where it was taken.
    fn lifts(
        &self,
    ) -> impl Fn(&CarriedTrack, Point<Pixels>, &mut Window, &mut App) -> Entity<Unseen> + use<>
    {
        let studio = self.studio.clone();
        move |_, held, _, cx| {
            studio.update(cx, |s, _| s.grab = f32::from(held.y));
            cx.new(|_| Unseen)
        }
    }

    /// And let go.
    fn put(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.studio.update(cx, |s, _| s.let_go()) else {
            return;
        };
        let s = self.studio.read(cx);
        let listed = s.project().map_or(Vec::new(), Project::listed);
        if listed.get(c.to) != Some(&c.lane) {
            let which = match c.lane + 1 == listed.len() {
                true => MASTER.to_owned(),
                false => (c.lane + 1).to_string(),
            };
            self.run(Command::Track { which }, cx);
            self.run(Command::MoveTrack { to: c.to + 1 }, cx);
        }
        cx.notify();
    }

    /// The edges of a track that is held, and its shadow on those it is over: along
    /// the names and the timeline, for it is one thing.
    fn lifted(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        const SHADOW: f32 = 18.0;
        let s = self.studio.read(cx);
        let lanes = lanes(s, f32::from(self.track.get().size.height));
        let (lane, much) = lanes.lifted?;
        let (top, high) = (lanes.top(lane) - s.scroll, lanes.high(lane));
        let along = |top: f32, high: f32| {
            let along = div().absolute().left_0().right_0();
            along.top(px(top)).h(px(high))
        };
        let shadow = |angle: f32, dark: f32| {
            let from = linear_color_stop(theme::shade(dark * much), 0.0);
            linear_gradient(angle, from, linear_color_stop(theme::shade(0.0), 1.0))
        };
        let edge = theme::ink().opacity(0.22 * much);
        let over = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(track::ruler(s)))
            .bottom_0()
            .overflow_hidden()
            .child(along(top + high, SHADOW).bg(shadow(180.0, 0.55)))
            .child(along(top - SHADOW / 2.0, SHADOW / 2.0).bg(shadow(0.0, 0.35)))
            .child(along(top, 1.0).bg(edge))
            .child(along(top + high - 1.0, 1.0).bg(edge));
        let all = div().id("lifted").absolute().inset_0().child(over);
        // It is let go over itself: its name and its switches are not pressed.
        let held = s.carrying.is_some();
        Some(all.when(held, |d| {
            d.occlude()
                .cursor(CursorStyle::ClosedHand)
                .on_drop(cx.listener(|this, _: &CarriedTrack, _, cx| this.put(cx)))
        }))
    }

    /// The name of a marker or of a clip, while it is typed, where it is.
    fn naming(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let typing = self.typing.as_ref()?;
        let (s, b) = (self.studio.read(cx), self.track.get());
        let lanes = lanes(s, f32::from(b.size.height));
        let parts = |lane| track::parts(s, &lanes, lane);
        let own = |lane: usize| track::colour(s.project().and_then(|p| p.tracks.get(lane)));
        let top = |lane: usize, down: f32| track::lane_top(s, b, lane) + down;
        let (colour, from, to, (down, tall)) = match typing.what {
            What::Section => {
                let (a, z) = s.project()?.section(s.section?)?;
                (theme::accent(), a, z, (0.0, track::SECTIONS))
            }
            What::Marker => {
                let m = s.marker()?;
                let lane = s.project()?.track(&m.track)?;
                let row = track::flag_row(&lanes, parts(lane), s.mark?);
                (own(lane), m.start, m.end, (top(lane, row.0), row.1))
            }
            What::Clip => {
                let c = s.clip()?;
                let (from, _) = parts(c.lane).clips;
                let row = (top(c.lane, from), track::NAME);
                (own(c.lane), c.start(), c.end(), row)
            }
            _ => return None,
        };
        // Where the name is: as wide as what has it, but for a very short one.
        let all = f32::from(b.size.width) - views::GUTTER;
        let x = track::x_of(s.view, b, from).clamp(0.0, (all - NAMED).max(0.0));
        let wide = (track::x_of(s.view, b, to).min(all) - x).max(NAMED);
        Some(
            h_flex()
                .absolute()
                .left(px(x))
                .top(px(down))
                .w(px(wide))
                .h(px(tall.max(track::NAME)))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .bg(theme::back())
                .border_1()
                .border_color(colour)
                .rounded(px(4.))
                .overflow_hidden()
                .child(
                    Input::new(&typing.input)
                        .xsmall()
                        .appearance(false)
                        .px(px(6.))
                        .font_family(theme::MONO)
                        .text_size(px(views::SMALL)),
                ),
        )
    }

    /// The effects of the track, the clip or the master, and its volume.
    fn inspector(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let suite = &self.suite;
        let rack = s.rack.clone();
        let (on, effects) = match s.racked() {
            Some((on, e)) => (on, e.to_vec()),
            None => (true, Vec::new()),
        };
        let project = s.project();
        let folder = rack == Rack::Track && s.track_now().is_some_and(|t| t.folder);
        let there = s.racked().is_some() && !folder;
        let open: Vec<_> = (1..=effects.len()).map(|n| s.floats(n)).collect();
        let channel: Option<Track> = match rack {
            Rack::Track => s.track_now().cloned(),
            Rack::Master => project.map(|p| p.master.clone()),
            Rack::Clip => None,
        };
        let whose = match &rack {
            Rack::Clip => s.sheet().map(|c| c.shown()),
            _ => channel.as_ref().map(|t| t.name.clone()),
        };
        let colour = match rack {
            Rack::Master => theme::ink(),
            _ => track::colour(s.track_now()),
        };
        let clip = (rack == Rack::Clip).then(|| self.clip_card(s));
        let racks = [(Rack::Track, text::TRACK), (Rack::Clip, text::CLIP)].map(|(of, name)| {
            let is = of == rack;
            choice(
                suite,
                format!("rack-{name}"),
                name,
                is,
                Command::Rack { of },
            )
            .flex_1()
        });
        let any = !effects.is_empty();
        let flows = s.flows();
        let route = match rack {
            Rack::Track => project.map(|p| {
                let shell = cx.entity().downgrade();
                route(suite, s, p, s.track, shell).into_any_element()
            }),
            Rack::Master => project.map(|p| into_master(s, p).into_any_element()),
            Rack::Clip => None,
        };
        let inserts: Vec<_> = effects
            .iter()
            .enumerate()
            .map(|(i, e)| insert(suite, i + 1, e, open[i], on, cx))
            .collect();
        let free = (effects.len() + 1..=SLOTS.max(effects.len() + 1))
            .map(|n| slot(n, n == effects.len() + 1, flows, cx));
        let free: Vec<_> = free.collect();
        let strip = channel
            .filter(|_| !folder)
            .map(|t| self.channel(&t, colour, cx));
        let chains = chain_menu(suite, "rack-chains", any, flows, cx);
        let part = || {
            v_flex()
                .px_3()
                .py_3()
                .gap_2()
                .border_b_1()
                .border_color(theme::line())
        };
        v_flex()
            .w(px(RACK))
            .flex_none()
            .min_h_0()
            .bg(theme::panel())
            .border_r_1()
            .border_color(theme::line())
            .child(
                part()
                    .child(h_flex().gap_1().children(racks))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().w(px(4.)).h(px(18.)).rounded(px(2.)).bg(colour))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(whose.unwrap_or_else(|| text::NO_CLIP.into())),
                            ),
                    )
                    .children(route),
            )
            .child(
                v_flex()
                    .id("inspector")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(there, |v| {
                        v.child(
                            part()
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .child(heading(text::INSERTS))
                                        .child(h_flex().child(chains).child(power(
                                            suite,
                                            "rack-on",
                                            on,
                                            Command::EffectsOn { on: !on },
                                        ))),
                                )
                                .children(chain_name(self))
                                .child(v_flex().gap(px(2.)).children(inserts).children(free)),
                        )
                    })
                    .children(clip.map(|c| part().child(c))),
            )
            .children(strip.map(|c| {
                let part = div().flex_none().p_3().border_t_1();
                part.border_color(theme::line()).child(c)
            }))
    }

    /// Pan, switches, the fader with its meter, and what they say, as on a mixer.
    fn channel(
        &self,
        t: &Track,
        colour: gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let level = self.studio.read(cx).loud();
        let (who, db) = (t.name.clone(), t.volume_db);
        let (pans, up) = (views::Lane::default(), views::Lane::default());
        let (pan_to, up_to) = (pans.clone(), up.clone());
        let (panned, faded, wheeled) = (who.clone(), who.clone(), who);
        let says = |id: &'static str, s: String, ink| {
            div()
                .id(id)
                .h(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .bg(theme::back())
                .font_family(theme::MONO)
                .text_size(px(12.))
                .text_color(ink)
                .child(s)
        };
        let top = amp_to_db(level.top);
        let over = if top > 0.0 {
            theme::red()
        } else {
            theme::dim()
        };
        let pan = div()
            .id("channel-pan")
            .h(px(18.))
            .cursor_pointer()
            .child(views::pan(t.pan, colour, pans))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let track = panned.clone();
                    if e.click_count > 1 {
                        let track = Some(track);
                        return this.run(Command::Pan { to: 0.0, track }, cx);
                    }
                    this.hold_knob(Held::Pan(track), pan_to.clone(), e.position, cx);
                }),
            );
        let fader = div()
            .id("channel-fader")
            .flex_1()
            .cursor_pointer()
            .child(views::fader(db, colour, up))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let track = faded.clone();
                    if e.click_count > 1 {
                        let track = Some(track);
                        return this.run(Command::Fader { db: 0.0, track }, cx);
                    }
                    this.hold_fader((track, db), &up_to, e.position, cx);
                }),
            )
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let by = f32::from(e.delta.pixel_delta(px(40.0)).y);
                if by != 0.0 {
                    let (low, high) = VOLUME;
                    let db = (db + 0.5 * by.signum()).clamp(low, high);
                    let track = Some(wheeled.clone());
                    this.run(Command::Fader { db, track }, cx);
                }
            }));
        let peak = says("channel-peak", text::decibels(top), over)
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new(text::PEAK_HINT).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.studio.update(cx, |s, cx| {
                    s.levels.clear();
                    cx.notify();
                });
            }));
        let named = |name: &'static str, what: AnyElement| {
            v_flex()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::dim())
                        .child(name),
                )
                .child(what)
        };
        let each = self.switches(usize::MAX, t).map(|b| b.h(px(24.)));
        let side = v_flex()
            .w(px(72.))
            .flex_none()
            .gap_1()
            .child(named(text::PAN, pan.into_any_element()))
            .child(says("channel-panned", text::panned(t.pan), theme::ink()))
            .child(v_flex().mt_1().gap_1().children(each))
            .child(div().flex_1())
            .child(named(text::PEAK, peak.into_any_element()))
            .child(named(
                text::VOLUME,
                says("channel-db", text::decibels(db), theme::ink()).into_any_element(),
            ));
        h_flex()
            .h(px(STRIP))
            .items_stretch()
            .gap_2()
            .child(side)
            .child(fader)
            .child(div().w(px(44.)).child(views::levels(level)))
    }

    /// What there is to do to the clip as a whole.
    fn clip_card(&self, s: &Studio) -> AnyElement {
        let (Some(c), Some(there)) = (s.sheet(), s.clip()) else {
            return div()
                .text_size(px(13.))
                .text_color(theme::dim())
                .child(text::NO_RECORDING)
                .into_any_element();
        };
        let suite = &self.suite;
        let small = |id: &'static str, label, on, command| choice(suite, id, label, on, command);
        let fact = |name: &'static str, value: String| {
            h_flex()
                .justify_between()
                .text_size(px(13.))
                .child(div().text_color(theme::dim()).child(name))
                .child(div().font_family(theme::MONO).child(value))
        };
        v_flex()
            .gap_2()
            .child(fact(text::STARTS, views::clock(there.start())))
            .child(fact(
                text::DURATION,
                format!("{:.2} s", there.end() - there.start()),
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .child(small(
                        "clip-mute",
                        text::MUTED,
                        c.mute,
                        Command::MuteClip { on: !c.mute },
                    ))
                    .child(small(
                        "clip-twice",
                        text::DUPLICATE,
                        false,
                        Command::Duplicate,
                    ))
                    .child(small("clip-whole", text::WHOLE, false, Command::Whole))
                    .child(
                        small("clip-gone", text::REMOVE, false, Command::RemoveClip)
                            .tooltip(text::REMOVE_CLIP),
                    ),
            )
            .into_any_element()
    }

    /// The tracks' names, beside their lanes.
    fn names(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let over = track::ruler(s);
        let tracks = s.project().map_or(Vec::new(), |p| p.tracks.clone());
        let space = f32::from(self.track.get().size.height);
        s.space.set(space);
        let lanes = lanes(s, space);
        // The master is chosen instead of it.
        let now = (s.rack != Rack::Master).then_some(s.track);
        let scroll = s.scroll;
        let lifted = lanes.lifted.map(|l| l.0);
        // The one that is held is over the others.
        let mut order = lanes.order().to_vec();
        order.sort_by_key(|i| Some(*i) == lifted);
        let each: Vec<_> = order
            .into_iter()
            .filter(|i| lanes.high(*i) > 0.0)
            .filter_map(|i| {
                let high = lanes.high(i);
                let name = match tracks.get(i) {
                    Some(t) => self.name(i, t, now == Some(i), high, cx),
                    None => self.master(i, high, cx)?,
                };
                let at = div().absolute().left_0().right_0();
                let at = at.top(px(lanes.top(i) - scroll));
                let up = Some(i) == lifted;
                Some(at.when(up, |d| d.bg(theme::raised())).child(name))
            })
            .collect();
        let free = lanes.free.map(|(top, high)| {
            let at = div().absolute().left_0().right_0();
            at.top(px(top - scroll)).h(px(high)).bg(theme::shade(0.4))
        });
        let suite = self.suite.clone();
        let shell = cx.entity().downgrade();
        let add = press::button("add-track")
            .ghost()
            .xsmall()
            .icon(IconName::Plus)
            .tooltip(keys::tip(text::ADD_KIND, "add_track"));
        let add = press::menu(add, Side::Left, move |menu, _, _| {
            menus::add(&suite, shell.clone(), menu)
        });
        let ruler = self.studio.read(cx).project().map(|p| {
            let (says, to) = match p.tempo.ruler {
                Ruler::Time => (text::RULER_TIME, Ruler::Bars),
                Ruler::Bars => (text::RULER_BARS, Ruler::Time),
            };
            let suite = self.suite.clone();
            press::button("ruler")
                .ghost()
                .xsmall()
                .label(says)
                .tooltip(text::RULER)
                .on_click(move |_, _, cx| suite.press(Command::Ruler { to }, cx))
        });
        v_flex()
            .id("names")
            .w(px(NAMES))
            .flex_none()
            .min_h_0()
            .overflow_hidden()
            .border_r_1()
            .border_color(theme::line())
            .bg(theme::panel())
            .on_mouse_down(MouseButton::Right, cx.listener(Self::add_menu))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let by = f32::from(e.delta.pixel_delta(px(40.0)).y);
                this.scroll_tracks(by, cx);
            }))
            .child(
                h_flex()
                    .h(px(over))
                    .flex_none()
                    .px_2()
                    .gap_1()
                    .child(heading(text::TRACKS))
                    .child(div().flex_1())
                    .children(ruler)
                    .child(add),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .children(free)
                    .children(each),
            )
    }

    /// The group all the tracks go to, listed with them.
    fn master(&self, lane: usize, high: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.studio.read(cx);
        let t = &s.project()?.master;
        let now = s.rack == Rack::Master;
        let suite = self.suite.clone();
        let name = v_flex()
            .id("master-name")
            .h(px(high))
            .overflow_hidden()
            .flex_none()
            .relative()
            .border_b_1()
            .border_color(theme::line())
            .cursor_pointer()
            .when(now, |d| d.bg(theme::raised()))
            .when(!now, |d| d.hover(|d| d.bg(theme::card())))
            .pl_3()
            .pr_2()
            .py_1p5()
            .gap_1p5()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(3.))
                    .bg(theme::ink()),
            )
            .child(
                h_flex()
                    .gap_1()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().px_1p5().py_0p5().child(MASTER))
                    .child(
                        Icon::new(IconName::Layers)
                            .size(px(13.))
                            .flex_none()
                            .text_color(theme::ink()),
                    )
                    .child(div().flex_1())
                    .child(channels(&self.suite, OUT, t)),
            )
            .when(high >= LOW, |v| {
                v.child(
                    h_flex()
                        .justify_between()
                        .child(h_flex().gap_1().children(self.switches(OUT, t)))
                        .child(number(theme::dim()).child(text::signed(t.volume_db))),
                )
            })
            .child(self.edge(lane, high, cx))
            .on_drag(CarriedTrack { from: lane }, self.lifts())
            .on_click(move |_, _, cx| {
                let of = Rack::Master;
                suite.press(Command::Rack { of }, cx);
            })
            .on_mouse_down(MouseButton::Right, cx.listener(Self::master_menu));
        Some(name.into_any_element())
    }

    /// The lower edge of a track, to pull.
    fn edge(&self, lane: usize, high: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .id(("track-edge", lane))
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(EDGE))
            .occlude()
            .cursor_row_resize()
            .hover(|d| d.bg(theme::accent().opacity(0.6)))
            .tooltip(|window, cx| Tooltip::new(text::TRACK_EDGE).build(window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.hold_edge(lane, high, e, cx);
                }),
            )
    }

    /// Mute, solo and effects of a track, and its volume.
    fn switches(&self, of: usize, t: &Track) -> [gpui_kit::Stateful<gpui_kit::Div>; 3] {
        let track = || Some(t.name.clone());
        let small = |id, label, on, colour, command| {
            switch(&self.suite, (id, of), label, on, colour, command)
        };
        [
            small(
                "mute",
                "M",
                t.mute,
                theme::warn(),
                Command::MuteTrack {
                    on: !t.mute,
                    track: track(),
                },
            ),
            small(
                "solo",
                "S",
                t.solo,
                theme::good(),
                Command::Solo {
                    on: !t.solo,
                    track: track(),
                },
            ),
            small(
                "fx",
                "FX",
                t.effects_on && !t.effects.is_empty(),
                theme::accent(),
                Command::TrackEffects {
                    on: !t.effects_on,
                    track: track(),
                },
            ),
        ]
    }

    fn name(
        &self,
        i: usize,
        t: &Track,
        now: bool,
        high: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let suite = self.suite.clone();
        let lifts = self.lifts();
        let which = (i + 1).to_string();
        let typing = self.typing.as_ref().is_some_and(|t| t.what == What::Track);
        let name = match now {
            true => self.typed(What::Track, t.name.clone(), cx),
            false => div()
                .px_1p5()
                .py_0p5()
                .min_w_0()
                .truncate()
                .child(t.name.clone())
                .into_any_element(),
        };
        let s = self.studio.read(cx);
        let only = s.project().is_none_or(|p| p.only_track(i));
        // The folders it is in, or would be where it is held, the outermost first.
        let around = s.project().map_or(Vec::new(), |p| {
            let held = s.carrying.filter(|c| c.lane == i);
            let mut all = match held {
                Some(c) => {
                    let into = p.inside_there(i, c.to);
                    into.map_or(Vec::new(), |f| [vec![f], p.folders(f)].concat())
                }
                None => p.folders(i),
            };
            all.reverse();
            all.iter()
                .map(|f| track::colour(p.tracks.get(*f)))
                .collect()
        });
        let deep = around.len() as f32 * DEEP;
        let into = s.project().and_then(|p| p.tracks.get(p.output(i)?));
        let into = into.map(|g| (g.name.clone(), track::colour(Some(g))));
        let outputs = s.project().and_then(|p| menus::Outputs::of(p, i));
        let has = s.references.iter().any(|r| r.1.lane == i);
        let monitored = s.monitored() == Some(t.name.as_str());
        let late = s.latency().filter(|_| monitored);
        let track = Some(t.name.clone());
        let inside = s.project().map_or((0, 0), |p| {
            let clips = p.clips.iter().filter(|c| p.track(&c.track) == Some(i));
            let markers = p.markers.iter().filter(|m| p.track(&m.track) == Some(i));
            (clips.count(), markers.count())
        });
        v_flex()
            .id(("track-name", i))
            .h(px(high))
            .flex_none()
            .border_b_1()
            .border_color(theme::line())
            .relative()
            .when(now, |d| d.bg(theme::raised()))
            .pl(px(12. + deep))
            .pr_2()
            .py_1p5()
            .gap_1p5()
            .children(
                around
                    .into_iter()
                    .chain([track::colour(Some(t))])
                    .enumerate()
                    .map(|(n, colour)| {
                        let line = div().absolute().top_0().bottom_0();
                        line.left(px(n as f32 * DEEP)).w(px(3.)).bg(colour)
                    }),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_1()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .when(t.folder, |h| {
                        let (on, tip, icon) = match t.closed {
                            true => (false, text::OPEN_FOLDER, IconName::ChevronRight),
                            false => (true, text::CLOSE_FOLDER, IconName::ChevronDown),
                        };
                        let (suite, track) = (self.suite.clone(), track.clone());
                        h.child(
                            press::button(("fold", i))
                                .ghost()
                                .xsmall()
                                .ml(px(-6.))
                                .icon(icon)
                                .tooltip(tip)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let track = track.clone();
                                    suite.press(Command::Fold { on, track }, cx);
                                }),
                        )
                    })
                    .child(name)
                    .when(t.group, |h| {
                        h.child(
                            Icon::new(IconName::Layers)
                                .size(px(13.))
                                .flex_none()
                                .text_color(track::colour(Some(t))),
                        )
                    })
                    .child(div().flex_1())
                    .children(late.map(|parts| {
                        let all = format!("{:.0} ms", parts.iter().sum::<f64>());
                        let hint = text::latency_hint(parts);
                        div()
                            .id(("late", i))
                            .flex_none()
                            .font_family(theme::MONO)
                            .text_size(px(11.))
                            .text_color(theme::accent_soft())
                            .child(all)
                            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                    }))
                    .when(now && !only, |h| {
                        h.child(remove_track(
                            &self.suite,
                            t,
                            inside,
                            self.removing.as_ref() == Some(&t.name),
                            cx,
                        ))
                    })
                    .when(!t.folder, |h| h.child(channels(&self.suite, i, t)))
                    .when(t.folder, |h| {
                        let [mute, solo, _] = self.switches(i, t);
                        h.child(mute).child(solo)
                    }),
            )
            // A low one has only its name. Then what it records and what is heard
            // of it; with more room, its effects and where it goes.
            .when(high >= LOW && !t.folder, |v| {
                let [mute, solo, effects] = self.switches(i, t);
                // A group records nothing: its three are in one row, as the master's.
                let (beside, under) = match t.group {
                    true => (Some(effects), None),
                    false => (None, Some(effects)),
                };
                let records = (!t.group).then(|| {
                    // The red dot of a recorder.
                    let (on, red) = (t.armed, theme::red());
                    let command = Command::Arm {
                        on: !on,
                        track: track.clone(),
                    };
                    let dot = match on {
                        true => theme::on_accent(),
                        false => red,
                    };
                    let dot = div().size(px(9.)).rounded_full().bg(dot);
                    let arm = drawn(&suite, ("arm", i), dot, on, red, command);
                    let (on, accent) = (monitored, theme::accent());
                    let command = Command::Monitor {
                        on: !on,
                        track: track.clone(),
                    };
                    let ink = match on {
                        true => theme::on_accent(),
                        false => theme::ink(),
                    };
                    let speaker = Icon::new(IconName::Volume2).size(px(13.)).text_color(ink);
                    let monitor = drawn(&suite, ("monitor", i), speaker, on, accent, command);
                    h_flex().gap_1().mr_1p5().child(arm).child(monitor)
                });
                let shows = has.then(|| {
                    let shown = !t.references_folded;
                    let command = Command::ShowReferences {
                        on: !shown,
                        track: track.clone(),
                    };
                    let (id, accent) = (("references", i), theme::accent());
                    switch(&suite, id, text::REF, shown, accent, command)
                });
                // Where it goes, from its effects to the end of the row above.
                let goes = outputs.map(|outputs| {
                    let (now, colour) = match &into {
                        Some((name, colour)) => (name.clone(), *colour),
                        None => (MASTER.to_owned(), theme::ink()),
                    };
                    let button = press::button(("track-output", i))
                        .xsmall()
                        .h(px(18.))
                        .w_full()
                        .text_color(colour)
                        .label(now)
                        .dropdown_caret(true);
                    let suite = suite.clone();
                    let menu = press::menu(button, Side::Left, move |menu, _, _| {
                        outputs.menu(&suite, menu)
                    });
                    div().flex_1().w_0().child(menu)
                });
                let number = div()
                    .h(px(18.))
                    .flex()
                    .items_center()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(theme::dim())
                    .child(text::signed(t.volume_db));
                let more = high >= LOW + 24.0;
                let first = h_flex()
                    .gap_1()
                    .children(records)
                    .child(mute)
                    .child(solo)
                    .children(beside);
                let second = h_flex().gap_1().children(under).children(goes);
                v.child(
                    h_flex()
                        .items_start()
                        .child(
                            v_flex()
                                .flex_none()
                                .gap_1p5()
                                .child(first)
                                .when(more, |v| v.child(second)),
                        )
                        .child(div().flex_1())
                        .child(
                            v_flex()
                                .flex_none()
                                .items_end()
                                .gap_1p5()
                                .child(number)
                                .when(more, |v| v.children(shows)),
                        ),
                )
            })
            .overflow_hidden()
            .child(self.edge(i, high, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e, window, cx| this.track_menu(i, e, window, cx)),
            )
            // While its name is typed, the pointer chooses letters.
            .when(!typing, |d| d.on_drag(CarriedTrack { from: i }, lifts))
            .on_click(move |_, _, cx| {
                let which = which.clone();
                suite.press(Command::Track { which }, cx);
            })
            .into_any_element()
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let note = match (&s.error, &s.said, s.busy) {
            (Some(e), _, _) => Some((e.clone(), theme::red())),
            (_, Some((s, _)), _) => Some((s.clone(), theme::accent())),
            (_, _, Some(b)) => Some((format!("{b}…"), theme::dim())),
            _ => None,
        };
        let recent = s.prefs.recent.iter().filter(|p| p.exists()).take(6);
        let recent: Vec<_> = recent
            .enumerate()
            .map(|(i, path)| {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let folder = path.parent().and_then(|p| p.parent());
                let folder = folder.map(|p| p.display().to_string()).unwrap_or_default();
                let (suite, path) = (self.suite.clone(), path.clone());
                h_flex()
                    .id(("recent", i))
                    .w(px(460.))
                    .px_3()
                    .py_2()
                    .gap_3()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::raised()))
                    .child(div().flex_none().child(name.into_owned()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::dim())
                            .child(folder),
                    )
                    .on_click(move |_, _, cx| {
                        let path = path.clone();
                        suite.press(Command::Open { path }, cx);
                    })
            })
            .collect();
        v_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                Icon::new(IconName::Mic)
                    .with_size(px(44.))
                    .text_color(theme::accent()),
            )
            .child(div().text_size(px(22.)).child(text::STUDIO_TITLE))
            .child(div().text_color(theme::dim()).child(text::STUDIO_HINT))
            .child(
                h_flex()
                    .gap_2()
                    .mt_2()
                    .child(
                        press::button("open-script")
                            .primary()
                            .icon(IconName::FolderOpen)
                            .label(text::OPEN_SCRIPT)
                            .on_click(cx.listener(|this, _, _, cx| this.ask_file(cx))),
                    )
                    .child(act(
                        &self.suite,
                        "new-project",
                        text::NEW_PROJECT,
                        "",
                        Command::NewProject {
                            name: None,
                            rate: None,
                        },
                    ))
                    .child(
                        press::button("template")
                            .ghost()
                            .label(text::SAVE_TEMPLATE)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let folder = this.studio.read(cx).prefs.projects();
                                std::fs::create_dir_all(&folder).ok();
                                this.ask_path(&folder, text::TEMPLATE_NAME, cx, |path| {
                                    Command::Template { path }
                                });
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .mr_1p5()
                            .text_size(px(13.))
                            .text_color(theme::dim())
                            .child(text::NEW_RATE),
                    )
                    .children(rates(s.prefs.rate).into_iter().map(|hz| {
                        let on = hz == s.prefs.rate;
                        let id = format!("new-rate-{hz}");
                        choice(
                            &self.suite,
                            id,
                            text::khz(hz),
                            on,
                            Command::SampleRate { hz },
                        )
                    })),
            )
            .children(note.map(|(s, c)| div().max_w(px(760.)).text_color(c).child(s)))
            .when(!recent.is_empty(), |v| {
                v.child(
                    div()
                        .mt_4()
                        .text_size(px(12.))
                        .text_color(theme::dim())
                        .child(text::RECENT),
                )
                .children(recent)
            })
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let tool = |id, icon, name, key, is: Tool| {
            let on = s.tool == is;
            let command = Command::Tool { name: is };
            lit(
                self.key(id, icon, keys::tip(name, key), on, command)
                    .small(),
                on,
            )
        };
        let line = || div().w(px(1.)).h(px(20.)).mx_1p5().bg(theme::line());
        // On or off until it is pressed again.
        let mode = |id, icon, tip, on: bool, command| {
            lit(self.key(id, icon, tip, on, command).small(), on)
        };
        // Faint when there is nothing to do it to.
        let does = |id, icon, tip, can: bool, command| {
            self.key(id, icon, tip, false, command)
                .small()
                .when(!can, |b| b.opacity(0.35))
        };
        let ripple = s.project().is_some_and(|p| p.ripple);
        let clip = s.clip().is_some();
        // Its name too, where there is room.
        let words = !s.tight();
        let inspects = s.inspects();
        let tools = h_flex()
            .gap_0p5()
            .p_0p5()
            .rounded(px(7.))
            .bg(theme::back())
            .border_1()
            .border_color(theme::line())
            .child(tool(
                "move",
                IconName::MousePointer2,
                text::MOVE,
                "tool_move",
                Tool::Move,
            ))
            .child(tool(
                "select",
                IconName::TextCursor,
                text::SELECT,
                "tool_select",
                Tool::Select,
            ))
            .child(tool(
                "split",
                IconName::Scissors,
                text::SPLIT,
                "tool_split",
                Tool::Split,
            ));
        h_flex()
            .flex_none()
            .px_3()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(theme::line())
            .child(mode(
                "inspector-open",
                IconName::PanelLeft,
                keys::tip(text::INSPECTOR, "inspector"),
                inspects,
                Command::Inspector { on: !inspects },
            ))
            .child(line())
            .child(does(
                "undo",
                IconName::Undo2,
                keys::tip(text::UNDO, "undo"),
                s.can_undo(),
                Command::Undo,
            ))
            .child(does(
                "redo",
                IconName::Redo2,
                keys::tip(text::REDO, "redo"),
                s.can_redo(),
                Command::Redo,
            ))
            .child(line())
            .child(tools)
            .child(line())
            .child(mode(
                "snap",
                IconName::Magnet,
                keys::tip(text::SNAP_HINT, "snap"),
                s.snap,
                Command::Snap { on: !s.snap },
            ))
            .child(self.grid(s))
            .child(mode(
                "ripple",
                IconName::ChevronsRight,
                keys::tip(text::RIPPLE_HINT, "ripple"),
                ripple,
                Command::Ripple { on: !ripple },
            ))
            .child(line())
            .child(does(
                "trim",
                IconName::Crop,
                keys::tip(text::TRIM_HINT, "trim"),
                clip,
                Command::Trim,
            ))
            .child(does(
                "pauses",
                IconName::FoldHorizontal,
                keys::tip(text::PAUSES_HINT, "pauses"),
                clip,
                Command::Pauses,
            ))
            .child(div().flex_1())
            .child(
                self.key(
                    "marker",
                    IconName::BookmarkPlus,
                    keys::tip(text::ADD_MARKER_HINT, "add_marker"),
                    false,
                    Command::AddMarker { name: None },
                )
                .when(words, |b| b.label(text::ADD_MARKER))
                .small(),
            )
            .child(lit(
                self.key(
                    "script",
                    IconName::ScrollText,
                    keys::tip(text::RECORDER, "script_window"),
                    false,
                    Command::ScriptPanel { on: !s.script_open },
                )
                .when(words, |b| b.label(text::RECORDER))
                .small(),
                s.script_open,
            ))
            .child(
                press::button("import")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Import).text_color(theme::soft()))
                    .when(words, |b| b.label(text::IMPORT))
                    .tooltip(keys::tip(text::IMPORT_HINT, "import"))
                    .on_click(cx.listener(|this, _, _, cx| this.ask_sounds(None, cx))),
            )
            .child(line())
            .child(
                self.key(
                    "further",
                    IconName::ZoomOut,
                    keys::tip(text::FURTHER, "zoom_out"),
                    false,
                    Command::Zoom { by: 1.4 },
                )
                .small(),
            )
            .child(
                self.key(
                    "closer",
                    IconName::ZoomIn,
                    keys::tip(text::CLOSER, "zoom_in"),
                    false,
                    Command::Zoom { by: 1.0 / 1.4 },
                )
                .small(),
            )
            .child(
                self.key(
                    "fit-all",
                    IconName::MoveHorizontal,
                    keys::tip(text::FIT, "zoom_all"),
                    false,
                    Command::Fit,
                )
                .small(),
            )
    }

    /// The lines things go on.
    fn grid(&self, s: &Studio) -> impl IntoElement + use<> {
        let now = s.project().and_then(|p| p.tempo.grid);
        let name = |grid: Option<Grid>| match grid {
            None => text::NO_GRID,
            Some(Grid::Bar) => text::GRID_BAR,
            Some(grid) => grid.name(),
        };
        let button = press::button("grid")
            .ghost()
            .small()
            .label(name(now))
            .dropdown_caret(true)
            .tooltip(text::GRID);
        let suite = self.suite.clone();
        press::menu(button, Side::Left, move |menu, _, _| {
            let all = std::iter::once(None).chain(Grid::ALL.map(Some));
            all.fold(menu, |menu, to| {
                let row = pick(&suite, name(to).into(), to == now, Command::Grid { to });
                menu.item(row)
            })
        })
    }

    /// The metronome, the tempo and the time signature.
    fn tempo(&self, s: &Studio, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let tempo = s.project()?.tempo;
        let suite = self.suite.clone();
        let now = tempo.signature;
        let signature = press::button("signature")
            .ghost()
            .small()
            .label(now.to_string())
            .dropdown_caret(true)
            .tooltip(text::SIGNATURE);
        let signature = press::menu(signature, Side::Left, move |menu, _, _| {
            Signature::ALL.into_iter().fold(menu, |menu, of| {
                let command = Command::Signature { of };
                menu.item(pick(&suite, of.to_string(), of == now, command))
            })
        });
        let metronome = self.key(
            "metronome",
            IconName::Metronome,
            keys::tip(text::METRONOME, "metronome"),
            s.metronome,
            Command::Metronome { on: !s.metronome },
        );
        // Two decimals are enough, and only when there are.
        let bpm = (tempo.bpm * 100.0).round() / 100.0;
        let typing = self.typing.as_ref().is_some_and(|t| t.what == What::Bpm);
        Some(
            h_flex()
                .flex_none()
                .gap_1()
                .child(metronome)
                .child(
                    div()
                        .text_size(px(14.))
                        .when(typing, |d| d.w(px(72.)))
                        .child(self.typed(What::Bpm, bpm.to_string(), cx)),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::dim())
                        .child(text::BPM),
                )
                .child(signature),
        )
    }

    /// How much of its time the sound takes: pressed, all about it.
    fn performance(&self, s: &Studio) -> impl IntoElement + use<> {
        let loads = s.loads().map(|l| l.and_then(|l| l.now()));
        let most = loads.iter().flatten().map(|l| l.mean).reduce(f64::max);
        let ink = match (s.dropouts.is_empty(), most.unwrap_or(0.0)) {
            (false, _) => theme::red(),
            (_, l) if l > 0.7 => theme::warn(),
            _ => theme::soft(),
        };
        let says = most.map_or("–".into(), |l| format!("{:.0}%", l * 100.0));
        let (suite, on) = (self.suite.clone(), !s.load_open);
        press::button("performance-open")
            .ghost()
            .small()
            .when(s.load_open, |b| b.bg(theme::raised()))
            .child(
                h_flex()
                    .gap_1p5()
                    .text_color(ink)
                    .child(Icon::new(IconName::Gauge).size(px(15.)))
                    .when(!s.tight(), |h| {
                        let says = div().w(px(30.)).text_size(px(11.5)).child(says);
                        h.child(says.font_family(theme::MONO))
                    }),
            )
            .tooltip(keys::tip(text::PERFORMANCE_HINT, "performance"))
            .on_click(move |_, _, cx| suite.press(Command::LoadPanel { on }, cx))
    }

    /// The bottom bar of the Studio.
    pub fn deck(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        s.session.as_ref()?;
        let suite = &self.suite;
        let recording = s.recording();
        let busy = !s.idle();
        let tight = s.tight();
        // In a narrow window there is one meter: what comes in while that matters.
        let hears = recording || matches!(s.phase, Phase::Testing(_));
        let id = match s.room.and_then(|r| r.marker) {
            Some(_) => s.marker().map(|m| m.id().to_owned()),
            None => s.project().map(|p| {
                let names = s.armed().into_iter().map(|i| p.tracks[i].name.as_str());
                names.collect::<Vec<_>>().join(", ")
            }),
        };
        let id = id.unwrap_or_default();
        let (note, colour) = match (&s.phase, &s.error, &s.said) {
            (Phase::Recording { .. }, _, _) => (text::recording(&id), theme::red()),
            (Phase::Testing(_), _, _) => (text::TESTING.to_owned(), theme::accent()),
            (_, Some(e), _) => (e.clone(), theme::red()),
            (_, _, Some((said, _))) => (said.clone(), theme::soft()),
            _ => match (&s.mic, s.busy.or(s.waits())) {
                (_, Some(b)) => (format!("{b}…"), theme::dim()),
                (Err(e), _) if !e.is_empty() => (format!("{}: {e}", text::NO_MIC), theme::warn()),
                _ => (String::new(), theme::dim()),
            },
        };
        let sheet = s.sheet();
        let returns = s.prefs.stop_returns;
        let takes = sheet.map_or(0, |c| c.takes.len());
        let take = sheet.and_then(|c| c.take).unwrap_or(0);
        let has = s.recorded().is_some();
        let playing = s.is_playing();
        let play = if playing {
            IconName::Pause
        } else {
            IconName::Play
        };
        let clock = match recording {
            true => s.live_secs(),
            false => s.head,
        };
        let round = {
            let suite = suite.clone();
            div()
                .id("record")
                .size(px(44.))
                .flex_none()
                .rounded_full()
                .bg(theme::red())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|d| d.opacity(0.88))
                .child(
                    div()
                        .size(px(15.))
                        .bg(theme::ink())
                        .rounded(px(if recording { 3. } else { 8. })),
                )
                .on_click(move |_, _, cx| suite.press(start_or_stop(recording), cx))
        };
        let meter = |level| {
            let meter = div().w(px(if tight { 60. } else { 90. })).h(px(13.));
            meter.flex_none().child(views::meter(level))
        };
        let other_take = |id, icon, tip, number: usize| {
            self.key(id, icon, tip, false, Command::Take { number })
                .small()
                .when(number == 0 || number > takes, |b| b.opacity(0.35))
        };
        Some(
            h_flex()
                .h(px(72.))
                .flex_none()
                .px_4()
                .map(|h| if tight { h.gap_1p5() } else { h.gap_3() })
                .bg(theme::panel())
                .border_t_1()
                .border_color(theme::line())
                .child(round)
                .child(
                    div()
                        .flex_none()
                        .w(px(if tight { 108. } else { 132. }))
                        .font_family(theme::MONO)
                        .text_size(px(if tight { 18. } else { 22. }))
                        .child(format!(
                            "{}{}",
                            if clock < 0.0 { "−" } else { "" },
                            views::clock(clock.abs())
                        )),
                )
                .when(!tight || hears, |h| h.child(meter([s.level, s.level])))
                .child(self.key(
                    "play",
                    play,
                    keys::tip(text::PLAY, "play"),
                    false,
                    Command::Toggle,
                ))
                .child(self.key(
                    "play-clip",
                    IconName::SquarePlay,
                    keys::tip(text::PLAY_CLIP, "play_clip"),
                    false,
                    Command::PlayClip { which: None },
                ))
                .child(self.key(
                    "loop-tracks",
                    IconName::Repeat,
                    keys::tip(text::LOOP, "loop"),
                    s.looping(),
                    Command::Loop { on: s.loop_next() },
                ))
                .child(self.key(
                    "stop-returns",
                    IconName::CornerDownLeft,
                    keys::tip(text::STOP_RETURNS_HINT, "stop_returns"),
                    returns,
                    Command::StopReturns { on: !returns },
                ))
                .children(self.tempo(s, cx))
                .child(
                    div()
                        .id("deck-note")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(colour)
                        .when(!note.is_empty(), |d| {
                            // It may be cut.
                            let all = SharedString::from(note.clone());
                            d.tooltip(move |w, cx| Tooltip::new(all.clone()).build(w, cx))
                        })
                        .child(note),
                )
                .when(!recording && takes > 1, |h| {
                    h.child(
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .child(other_take(
                                "take-before",
                                IconName::ChevronLeft,
                                text::PREVIOUS_TAKE,
                                take.wrapping_sub(1),
                            ))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(theme::dim())
                                    .child(text::take(take, takes)),
                            )
                            .child(other_take(
                                "take-after",
                                IconName::ChevronRight,
                                text::NEXT_TAKE,
                                take + 1,
                            )),
                    )
                })
                .map(|h| match busy {
                    true => h.child(act(suite, "stop", text::STOP, "record", Command::Pause)),
                    false => h.when(has, |h| {
                        let again = Command::Record { again: true };
                        h.child(match tight {
                            true => self.key(
                                "again",
                                IconName::RotateCcw,
                                text::RECORD_AGAIN,
                                false,
                                again,
                            ),
                            false => act(suite, "again", text::RECORD_AGAIN, "", again).ghost(),
                        })
                    }),
                })
                .child(self.performance(s))
                .when(!tight || !hears, |h| h.child(meter(s.meter)))
                .child(self.loudness(cx)),
        )
    }
}

/// A place for an effect, still free: pressed, it asks which. The first says so.
fn slot(number: usize, first: bool, master: bool, cx: &mut Context<Shell>) -> Div {
    let free = press::button(("slot", number))
        .ghost()
        .small()
        .w_full()
        .h(px(24.))
        .justify_start()
        .bg(theme::back())
        .rounded(px(4.))
        .child(
            div()
                .w_full()
                .text_size(px(12.))
                .text_color(theme::dim())
                .when(first, |d| d.child(text::ADD_INSERT)),
        );
    adds(free, master, cx)
}

/// One effect of the list: whether it is heard, its name, and the way out.
fn insert(
    suite: &Suite,
    number: usize,
    e: &auriscope::effects::Effect,
    open: bool,
    heard: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let press = |command: Command| {
        let suite = suite.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            suite.press(command.clone(), cx);
        }
    };
    let on = e.on && heard;
    let to = suite.clone();
    h_flex()
        .id(("insert", number))
        .group("insert")
        .h(px(24.))
        .pl_1p5()
        .pr_0p5()
        .gap_2()
        .rounded(px(4.))
        .bg(match on {
            true => theme::accent().opacity(0.20),
            false => theme::card(),
        })
        .border_1()
        .border_color(match (open, on) {
            (true, _) => theme::accent(),
            (_, true) => theme::accent().opacity(0.05),
            _ => theme::line(),
        })
        .cursor_pointer()
        .hover(|d| d.bg(theme::hover()))
        .child(
            div()
                .id(("power", number))
                .flex_none()
                .child(
                    Icon::new(IconName::Power)
                        .size(px(13.))
                        .text_color(match on {
                            true => theme::accent(),
                            false => theme::dim(),
                        }),
                )
                .on_click(press(Command::SwitchEffect { number, on: !e.on })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .when(!on, |d| d.text_color(theme::dim()))
                .child(e.kind.label),
        )
        .child(
            div()
                .invisible()
                .group_hover("insert", |d| d.visible())
                .child(
                    press::button(("insert-gone", number))
                        .ghost()
                        .xsmall()
                        .label("✕")
                        .tooltip(text::REMOVE_EFFECT)
                        .on_click(press(Command::RemoveEffect { number })),
                ),
        )
        .on_click(press(match open {
            true => Command::HideEffect { number },
            false => Command::ShowEffect {
                number: Some(number),
            },
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e, window, cx| this.insert_menu(number, e, window, cx)),
        )
        .active(|d| d.opacity(0.5))
        .on_drag(Carried { number }, |_, _, _, cx| cx.new(|_| Unseen))
        .drag_over::<Carried>(move |d, c, _, _| match c.number {
            // Where it would be: under this one, or over it.
            from if from < number => d.border_b_2().border_color(theme::accent()),
            from if from > number => d.border_t_2().border_color(theme::accent()),
            _ => d,
        })
        .on_drop(move |c: &Carried, _, cx| {
            let number_to = number;
            let command = Command::MoveEffect {
                number: c.number,
                to: number_to,
            };
            to.press(command, cx);
        })
        .into_any_element()
}

/// Those there are to choose, and the one it has.
fn rates(now: u32) -> Vec<u32> {
    let mut all = auriscope::export::RATES.to_vec();
    if !all.contains(&now) {
        all.push(now);
        all.sort_unstable();
    }
    all
}

type Menu = gpui_kit::component::menu::PopupMenu;

/// Something to choose, with a tick when it is.
pub fn pick(suite: &Suite, label: String, on: bool, command: Command) -> PopupMenuItem {
    let suite = suite.clone();
    press::item(label, true)
        .checked(on)
        .on_click(move |_, _, cx| suite.press(command.clone(), cx))
}

/// The devices there are, after the system's own.
pub fn devices(
    suite: &Suite,
    menu: Menu,
    usual: &str,
    all: Vec<String>,
    wanted: Option<&str>,
    make: impl Fn(Option<String>) -> Command,
) -> Menu {
    let menu = menu.scrollable(true).max_h(px(460.)).item(pick(
        suite,
        usual.into(),
        wanted.is_none(),
        make(None),
    ));
    all.into_iter().fold(menu, |menu, name| {
        let on = wanted.is_some_and(|w| name.contains(w));
        menu.item(pick(suite, name.clone(), on, make(Some(name))))
    })
}

/// The microphone as it is chosen: said the same at the top and in the settings.
pub fn mic_name(s: &Studio) -> String {
    let chosen = s.prefs.mic.clone();
    chosen.unwrap_or(text::SYSTEM_MIC.into())
}

pub fn mics(suite: &Suite, menu: Menu, cx: &App) -> Menu {
    let wanted = suite.studio.read(cx).prefs.mic.as_deref();
    let all = input::devices().unwrap_or_default();
    devices(suite, menu, text::SYSTEM_MIC, all, wanted, |name| {
        Command::Mic { name }
    })
}

/// The inputs of the microphone, when it has more than one.
pub fn mic_inputs(suite: &Suite, menu: Menu, cx: &App) -> Menu {
    let s = suite.studio.read(cx);
    let chosen = s.prefs.channel;
    let auto = Command::MicChannel { number: None };
    let menu = menu.item(pick(
        suite,
        text::VOICE_INPUT.into(),
        chosen.is_none(),
        auto,
    ));
    (1..=s.mic.as_ref().map_or(0, |m| m.channels)).fold(menu, |menu, n| {
        let command = Command::MicChannel { number: Some(n) };
        menu.item(pick(
            suite,
            text::mic_input(n),
            chosen == Some(n - 1),
            command,
        ))
    })
}

/// The sample rates, the one of `now` ticked.
pub fn rate_menu(suite: &Suite, menu: Menu, now: u32, make: impl Fn(u32) -> Command) -> Menu {
    rates(now).into_iter().fold(menu, |menu, hz| {
        menu.item(pick(suite, text::khz(hz), hz == now, make(hz)))
    })
}

/// Times worth stopping at: the start, the playhead, the selection, the ends of
/// the other clips.
fn stops(s: &Studio, but: Option<usize>) -> Vec<f64> {
    let others = s.clips.iter().filter(|c| Some(c.of) != but);
    let mut all: Vec<f64> = others.flat_map(|c| [c.start(), c.end()]).collect();
    all.extend([0.0, s.head]);
    all.extend(s.loop_now().into_iter().flat_map(|l| [l.from, l.to]));
    all.extend(s.selection.into_iter().flat_map(|(a, b)| [a, b]));
    all
}

/// Where something let go at `t` starts.
pub fn near_stop(s: &Studio, b: gpui_kit::Bounds<Pixels>, t: f64) -> f64 {
    if let Some(to) = lined(s, t) {
        return to;
    }
    match s.snap {
        true => settled(t, &[0.0], &stops(s, None), secs(s.view, b, PULL)),
        false => t,
    }
}

/// On the nearest line of the grid, however far it is; none when there is no grid.
fn lined(s: &Studio, t: f64) -> Option<f64> {
    s.snaps().map(|tempo| tempo.nearest(t))
}

/// Where something at `t` goes, when one of its `points` is near a stop.
fn settled(t: f64, points: &[f64], stops: &[f64], near: f64) -> f64 {
    let ways = points
        .iter()
        .flat_map(|p| stops.iter().map(move |stop| stop - (t + p)));
    ways.filter(|by| by.abs() <= near)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .map_or(t, |by| t + by)
}

/// The same for a piece of a clip, that stops at the other pieces too.
fn snapped(t: f64, grip: Grip, piece: usize, was: &Clip, s: &Studio, near: f64) -> f64 {
    // On the grid its start goes, or the edge that is held; a fade is free.
    let into = match grip {
        Grip::Body(into) => Some(into * was.times),
        Grip::From | Grip::To => Some(0.0),
        Grip::FadeIn | Grip::FadeOut => None,
    };
    if let Some((into, to)) = into.and_then(|into| Some((into, lined(s, t - into)?))) {
        return to + into;
    }
    let pieces = was.edit.pieces.iter().enumerate();
    let mut stops = stops(s, Some(was.of));
    stops.extend(
        pieces
            .filter(|(i, _)| *i != piece)
            .flat_map(|(_, p)| [was.place(p.at), was.place(p.end())]),
    );
    let points = match grip {
        Grip::Body(into) => vec![
            -into * was.times,
            (was.edit.pieces[piece].secs() - into) * was.times,
        ],
        _ => vec![0.0],
    };
    settled(t, &points, &stops, near)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_stop_is_felt_and_no_other() {
        assert_eq!(settled(1.03, &[0.0, 2.0], &[1.0, 5.0], 0.05), 1.0);
        assert_eq!(settled(3.25, &[0.0, 2.0], &[1.0, 5.0], 0.5), 3.0);
        assert_eq!(settled(1.2, &[0.0, 2.0], &[1.0, 5.0], 0.05), 1.2);
        assert_eq!(settled(1.0, &[0.0], &[1.01], 0.0), 1.0);
    }
}
