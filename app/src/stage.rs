//! The Studio in the window: the effects at the left, the tracks and their
//! clips under the pointer, and the deck at the bottom.

use auriscope::analysis::amp_to_db;
use auriscope::audio::input;
use auriscope::project::{MASTER, Marker, Project, Rack, Track, VOLUME, bare, pair};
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
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use crate::control::{Command, Page, Said, Tool};
use crate::floating::power;
use crate::menus;
use crate::rack::Knob;
use crate::side::{adds, chain_menu, chain_name, choice, heading};
use crate::studio::{Clip, Grip, Level, Phase, RATE, Studio, pulled};
use crate::suite::Suite;
use crate::track::{
    self, Edge, Hold, RULER, flag_at, hold, lane_at, lanes, reference_at, secs, time_at,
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
    let says = match t.group {
        true => text::REMOVE_GROUP_IS.to_owned(),
        false => text::goes_with_it(inside),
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

/// The meter of the master or of a group, with the most it has been.
fn meter_row(level: Level, stereo: bool) -> gpui_kit::Div {
    let top = amp_to_db(level.top);
    let over = match top > 0.0 {
        true => theme::red(),
        false => theme::dim(),
    };
    h_flex()
        .min_w_0()
        .px_3()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(36.))
                .child(views::out(level, stereo)),
        )
        .child(
            number(over)
                .w(px(48.))
                .text_right()
                .child(text::decibels(top)),
        )
}

/// What a track records from and where it goes, to be chosen; of a group what goes
/// to it.
fn route(suite: &Suite, s: &Studio, p: &Project, track: usize) -> impl IntoElement + use<> {
    let suite = suite.clone();
    let Some(t) = p.tracks.get(track) else {
        return v_flex();
    };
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
                .w(px(48.))
                .flex_none()
                .text_color(theme::dim())
                .child(what),
        )
    };
    let menu = press::select(
        "track-output",
        now,
        px(RACK - 24. - 56.),
        move |menu, _, _| match &outputs {
            Some(o) => o.menu(&suite, menu),
            None => menu,
        },
    );
    v_flex()
        .gap_1p5()
        .when(!t.group, |v| {
            let wide = px(RACK - 24. - 56.);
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

/// The bar that scrolls the tracks: how wide.
const BAR: f32 = 12.0;

/// How tall it is, and its handle.
fn bar(lanes: &track::Lanes, high: f32) -> (f32, f32) {
    let room = (high - track::RULER).max(1.0);
    let part = room / (room + lanes.over());
    (room, (room * part).max(32.0).min(room))
}

/// The track under the pointer, when a clip or a marker can be on it.
fn audio_at(s: &Studio, b: gpui_kit::Bounds<Pixels>, y: Pixels) -> Option<usize> {
    let lane = lane_at(s, b, y)?;
    s.project()
        .is_some_and(|p| !p.tracks[lane].group)
        .then_some(lane)
}

/// How near a snap is felt, in pixels.
const PULL: f32 = 8.0;
/// The column of the effects, and that of the tracks' names.
const RACK: f32 = 244.0;
const NAMES: f32 = 168.0;

/// What is being pulled about on the timeline.
pub enum Pull {
    /// The playhead, by the times.
    Head,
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
const MASTER_HIGH: f32 = 58.0;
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
    Clip,
    Track,
    Preset,
    ExportName,
    Direction,
    Seconds,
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
        // On the times: the playhead.
        let Some(lane) = lane_at(s, b, e.position.y) else {
            self.studio.update(cx, |s, cx| {
                s.selection = None;
                s.seek(t);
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
                self.studio.update(cx, |s, _| s.seek(t));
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
                let of = if *all { *lane + 1 } else { 1 };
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
                        let to = settled(t - *into, &[0.0, z - a], &stops, near).max(0.0);
                        ((to, to + z - a), true)
                    }
                    Edge::From => ((settled(t, &[0.0], &stops, near).max(0.0), z), false),
                    Edge::To => ((a, settled(t, &[0.0], &stops, near)), false),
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
                        s.select(from, t);
                        cx.notify();
                    });
                }
            }
            Some(Pull::Head) => {
                let t = time_at(self.studio.read(cx).view, b, e.position.x);
                self.studio.update(cx, |s, cx| {
                    s.seek(t);
                    cx.notify();
                });
            }
            Some(Pull::Scroll { at, was }) => {
                let high = f32::from(b.size.height);
                let (at, was) = (*at, *was);
                self.studio.update(cx, |s, cx| {
                    let lanes = lanes(s, high);
                    let (room, thumb) = bar(&lanes, high);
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
                s.seek(time_at(s.view, b, at.x));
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

    /// In the lanes of the groups: how loud what goes through them is.
    fn meters(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        let tracks = &s.project()?.tracks;
        if !tracks.iter().any(|t| t.group) {
            return None;
        }
        let lanes = lanes(s, f32::from(self.track.get().size.height));
        let each = tracks.iter().enumerate().filter(|(_, t)| t.group);
        let each = each.map(|(i, t)| {
            let level = s.level_of(Some(i));
            meter_row(level, t.stereo)
                .absolute()
                .left_0()
                .right_0()
                .top(px(lanes.top(i) - s.scroll))
                .h(px(lanes.high(i).min(track::GROUP) - 1.0))
        });
        let each: Vec<_> = each.collect();
        Some(
            div()
                .absolute()
                .top(px(RULER))
                .bottom_0()
                .left_0()
                .right_0()
                .overflow_hidden()
                .children(each),
        )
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
        let (room, thumb) = bar(&lanes, high);
        let top = s.scroll / over * (room - thumb);
        let held = matches!(self.pull, Some(Pull::Scroll { .. }));
        Some(
            div()
                .id("tracks-bar")
                .group("tracks-bar")
                .absolute()
                .top(px(track::RULER))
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
                        let at = f32::from(e.position.y - this.track.get().top()) - track::RULER;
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
            Some(Pull::Clip { moved: true, .. }) => return CursorStyle::ClosedHand,
            Some(Pull::Select { .. }) => return CursorStyle::IBeam,
            Some(Pull::Piece { piece, grip, .. }) => Some(Hold::Piece(*piece, *grip)),
            _ => self
                .hover
                .filter(|_| s.tool == Tool::Move)
                .and_then(|at| hold(s, self.track.get(), at))
                .map(|h| h.1),
        };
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
                };
                this.run(command, cx);
            }
            this.focus.focus(window, cx);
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
            Ok(m) => m.device_name.clone(),
            Err(_) => text::NO_MIC.into(),
        };
        let suite = self.suite.clone();
        let mic = press::button("mic")
            .ghost()
            .small()
            .icon(IconName::Mic)
            .label(mic)
            .max_w(px(260.))
            .dropdown_caret(true);
        let mic = press::menu(mic, Side::Right, move |menu, _, cx| {
            mic_menu(&suite, menu, cx)
        });
        let now = s.project().map_or(0, |p| p.sample_rate);
        let suite = self.suite.clone();
        let rate = press::button("sample-rate")
            .ghost()
            .small()
            .label(text::khz(now))
            .tooltip(text::RATE_HINT)
            .dropdown_caret(true);
        let rate = press::menu(rate, Side::Right, move |menu, _, _| {
            rate_menu(&suite, menu, now, |hz| Command::SampleRate { hz })
        });
        let export = Command::ExportPanel { on: true };
        let export = act(&self.suite, "export", text::EXPORT, "", export)
            .small()
            .primary()
            .tooltip(keys::tip(text::EXPORT_HINT, "export"));
        std::iter::once(mic.into_any_element())
            .chain([rate.into_any_element()])
            .chain([export.into_any_element()])
            .collect()
    }

    pub fn stage(&self, cx: &mut Context<Self>) -> AnyElement {
        // In a taller window there is less of them to scroll.
        let high = f32::from(self.track.get().size.height);
        self.studio.update(cx, |s, _| {
            s.scroll = s.scroll.min(lanes(s, high).over());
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
            .child(self.inspector(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.tools(cx))
                    .child(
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
                                    .on_mouse_down(
                                        MouseButton::Middle,
                                        cx.listener(Self::track_down),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(Self::timeline_menu),
                                    )
                                    .on_scroll(
                                        cx.listener(|this, e, _, cx| this.track_wheel(e, cx)),
                                    )
                                    .relative()
                                    .child(track::track(&self.studio, self.track.clone()))
                                    .children(self.meters(cx))
                                    .children(self.naming(cx))
                                    .children(self.scroller(cx)),
                            )
                            .children(self.carried(cx)),
                    )
                    .children(self.master(cx)),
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
        let down = f32::from(e.event.position.y - e.bounds.top()) - RULER;
        let high = f32::from(e.bounds.size.height) - RULER;
        // At the ends it goes on to those that are out of sight.
        if down < NEAR {
            self.scroll_tracks(NEAR - down.max(0.0), cx);
        } else if down > high - NEAR {
            self.scroll_tracks(high - NEAR - down.min(high), cx);
        }
        let s = self.studio.read(cx);
        let lanes = lanes(s, high + RULER);
        let at = down + s.scroll;
        let over = |i: &usize| lanes.top(*i) + lanes.high(*i) / 2.0 < at;
        let before = (0..lanes.len()).filter(over).count();
        self.carrying = Some((from, before));
        cx.notify();
    }

    /// And let go.
    fn put(&mut self, cx: &mut Context<Self>) {
        let Some((from, before)) = self.carrying.take() else {
            return;
        };
        if before != from && before != from + 1 {
            let which = (from + 1).to_string();
            self.run(Command::Track { which }, cx);
            // Its own place is free by then.
            let to = if before > from { before } else { before + 1 };
            self.run(Command::MoveTrack { to }, cx);
        }
        cx.notify();
    }

    /// The track that is dragged is faint, and a line is where it would go.
    fn carried(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (from, before) = self.carrying.filter(|_| cx.has_active_drag())?;
        let s = self.studio.read(cx);
        let lanes = lanes(s, f32::from(self.track.get().size.height));
        let moves = before != from && before != from + 1;
        let y = (lanes.top(before) - s.scroll - 1.5).max(0.0);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(RULER))
                .bottom_0()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(lanes.top(from) - s.scroll))
                        .h(px(lanes.high(from)))
                        .bg(theme::back().opacity(0.6)),
                )
                .when(moves, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .w(px(NAMES))
                            .top(px(y))
                            .h(px(3.))
                            .bg(theme::accent()),
                    )
                }),
        )
    }

    /// The name of a marker or of a clip, while it is typed, where it is.
    fn naming(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let typing = self.typing.as_ref()?;
        let (s, b) = (self.studio.read(cx), self.track.get());
        let lanes = lanes(s, f32::from(b.size.height));
        let parts = |lane| track::parts(s, &lanes, lane);
        let (lane, from, to, (down, tall)) = match typing.what {
            What::Marker => {
                let m = s.marker()?;
                let lane = s.project()?.track(&m.track)?;
                let row = track::flag_row(&lanes, parts(lane), s.mark?);
                (lane, m.start, m.end, row)
            }
            What::Clip => {
                let c = s.clip()?;
                let (from, _) = parts(c.lane).clips;
                (c.lane, c.start(), c.end(), (from, track::NAME))
            }
            _ => return None,
        };
        // Where the name is: as wide as what has it, but for a very short one.
        let all = f32::from(b.size.width) - views::GUTTER;
        let x = track::x_of(s.view, b, from).clamp(0.0, (all - NAMED).max(0.0));
        let wide = (track::x_of(s.view, b, to).min(all) - x).max(NAMED);
        let colour = track::colour(s.project()?.tracks.get(lane));
        Some(
            h_flex()
                .absolute()
                .left(px(x))
                .top(px(track::lane_top(s, b, lane) + down))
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
        let there = s.racked().is_some();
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
        let master = rack == Rack::Master;
        let flows = s.flows();
        let route = match rack {
            Rack::Track => project.map(|p| route(suite, s, p, s.track)),
            _ => None,
        };
        let inserts: Vec<_> = effects
            .iter()
            .enumerate()
            .map(|(i, e)| insert(suite, i + 1, e, open[i], on, cx))
            .collect();
        let free = (effects.len() + 1..=SLOTS.max(effects.len() + 1))
            .map(|n| slot(n, n == effects.len() + 1, flows, cx));
        let free: Vec<_> = free.collect();
        let strip = channel.map(|t| self.channel(&t, master, colour, cx));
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
        master: bool,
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
        let side = v_flex()
            .w(px(72.))
            .flex_none()
            .gap_1()
            .child(named(text::PAN, pan.into_any_element()))
            .child(says("channel-panned", text::panned(t.pan), theme::ink()))
            .when(!master, |v| {
                let each = self.switches(usize::MAX, t).map(|b| b.h(px(24.)));
                v.child(v_flex().mt_1().gap_1().children(each))
            })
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
        let tracks = s.project().map_or(Vec::new(), |p| p.tracks.clone());
        let space = f32::from(self.track.get().size.height);
        s.space.set(space);
        let lanes = lanes(s, space);
        // The master is chosen instead of it.
        let now = (s.rack != Rack::Master).then_some(s.track);
        let scroll = s.scroll;
        let each: Vec<_> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| self.name(i, t, now == Some(i), lanes.high(i), cx))
            .collect();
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
                    .h(px(RULER))
                    .flex_none()
                    .px_2()
                    .justify_between()
                    .child(heading(text::TRACKS))
                    .child(add),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(v_flex().mt(px(-scroll)).children(each)),
            )
    }

    /// Where all the tracks go: under them, and it does not scroll away.
    fn master(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        let t = &s.project()?.master;
        let (now, level) = (s.rack == Rack::Master, s.level_of(None));
        let suite = self.suite.clone();
        let [_, _, effects] = self.switches(OUT, t);
        let name = v_flex()
            .id("master-name")
            .w(px(NAMES))
            .h_full()
            .flex_none()
            .relative()
            .border_r_1()
            .border_color(theme::line())
            .cursor_pointer()
            .when(now, |d| d.bg(theme::raised()))
            .when(!now, |d| d.hover(|d| d.bg(theme::card())))
            .pl_3()
            .pr_2()
            .justify_center()
            .gap_1()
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
                    .justify_between()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().px_1p5().child(MASTER))
                    .child(channels(&self.suite, OUT, t)),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(effects)
                    .child(number(theme::dim()).child(text::signed(t.volume_db))),
            )
            .on_click(move |_, _, cx| {
                let of = Rack::Master;
                suite.press(Command::Rack { of }, cx);
            });
        let meter = meter_row(level, t.stereo).flex_1().h_full();
        Some(
            h_flex()
                .h(px(MASTER_HIGH))
                .flex_none()
                .items_stretch()
                .bg(theme::panel())
                .border_t_1()
                .border_color(theme::line())
                .child(name)
                .child(meter),
        )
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
        let into = s.project().and_then(|p| p.tracks.get(p.output(i)?));
        let into = into.map(|g| (g.name.clone(), track::colour(Some(g))));
        let has = s.references.iter().any(|r| r.1.lane == i);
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
                    .bg(track::colour(Some(t))),
            )
            .child(
                h_flex()
                    .justify_between()
                    .gap_1()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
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
                    .when(now && !only, |h| {
                        h.child(remove_track(
                            &self.suite,
                            t,
                            inside,
                            self.removing.as_ref() == Some(&t.name),
                            cx,
                        ))
                    })
                    .child(channels(&self.suite, i, t)),
            )
            // A low one has only its name.
            .when(high >= LOW, |v| {
                v.child(
                    h_flex()
                        .child(
                            h_flex()
                                .gap_1()
                                .children(self.switches(i, t))
                                .when(has, |h| {
                                    let shown = !t.references_folded;
                                    let command = Command::ShowReferences {
                                        on: !shown,
                                        track: track.clone(),
                                    };
                                    let id = ("references", i);
                                    let accent = theme::accent();
                                    h.child(switch(&suite, id, "REF", shown, accent, command))
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .font_family(theme::MONO)
                                .text_size(px(11.))
                                .text_color(theme::dim())
                                .child(text::signed(t.volume_db)),
                        ),
                )
            })
            .children(into.filter(|_| high >= LOW + 22.0).map(|(name, colour)| {
                div()
                    .text_size(px(11.5))
                    .text_color(colour)
                    .truncate()
                    .child(text::goes_to(&name))
            }))
            .overflow_hidden()
            .child(self.edge(i, high, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e, window, cx| this.track_menu(i, e, window, cx)),
            )
            // While its name is typed, the pointer chooses letters.
            .when(!typing, |d| {
                d.on_drag(CarriedTrack { from: i }, |_, _, _, cx| cx.new(|_| Unseen))
            })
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
                .label(text::ADD_MARKER)
                .small(),
            )
            .child(lit(
                self.key(
                    "script",
                    IconName::ScrollText,
                    keys::tip(text::SCRIPT_HINT, "script_window"),
                    false,
                    Command::ScriptPanel { on: !s.script_open },
                )
                .label(text::SCRIPT)
                .small(),
                s.script_open,
            ))
            .child(
                press::button("import")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Import).text_color(theme::soft()))
                    .label(text::IMPORT)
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

    /// The bottom bar of the Studio.
    pub fn deck(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        s.session.as_ref()?;
        let suite = &self.suite;
        let recording = s.recording();
        let busy = !s.idle();
        let id = match s.room.and_then(|r| r.marker) {
            Some(_) => s.marker().map(|m| m.id().to_owned()),
            None => s.track_now().map(|t| t.name.clone()),
        };
        let id = id.unwrap_or_default();
        let (note, colour) = match (&s.phase, &s.error, &s.said) {
            (Phase::Recording { .. }, _, _) => (text::recording(&id), theme::red()),
            (Phase::Testing(_), _, _) => (text::TESTING.to_owned(), theme::accent()),
            (_, Some(e), _) => (e.clone(), theme::red()),
            (_, _, Some((said, _))) => (said.clone(), theme::soft()),
            _ => match (&s.mic, s.busy) {
                (Err(e), _) if !e.is_empty() => (format!("{}: {e}", text::NO_MIC), theme::warn()),
                (_, Some(b)) => (format!("{b}…"), theme::dim()),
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
                .gap_3()
                .bg(theme::panel())
                .border_t_1()
                .border_color(theme::line())
                .child(round)
                .child(
                    div()
                        .flex_none()
                        .w(px(132.))
                        .font_family(theme::MONO)
                        .text_size(px(22.))
                        .child(format!(
                            "{}{}",
                            if clock < 0.0 { "−" } else { "" },
                            views::clock(clock.abs())
                        )),
                )
                .child(
                    div()
                        .w(px(90.))
                        .h(px(13.))
                        .flex_none()
                        .child(views::meter([s.level, s.level])),
                )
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
                    s.looping,
                    Command::Loop { on: !s.looping },
                ))
                .child(self.key(
                    "stop-returns",
                    IconName::CornerDownLeft,
                    keys::tip(text::STOP_RETURNS_HINT, "stop_returns"),
                    returns,
                    Command::StopReturns { on: !returns },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(colour)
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
                        h.child(
                            act(
                                suite,
                                "again",
                                text::RECORD_AGAIN,
                                "",
                                Command::Record { again: true },
                            )
                            .ghost(),
                        )
                    }),
                })
                .child(
                    div()
                        .w(px(90.))
                        .h(px(13.))
                        .flex_none()
                        .child(views::meter(s.meter)),
                )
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
fn pick(suite: &Suite, label: String, on: bool, command: Command) -> PopupMenuItem {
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

fn mic_menu(suite: &Suite, menu: Menu, cx: &App) -> Menu {
    let s = suite.studio.read(cx);
    let mut menu = mics(suite, menu, cx);
    if s.mic.as_ref().is_ok_and(|m| m.channels > 1) {
        menu = mic_inputs(suite, menu.separator(), cx);
    }
    let others = s.prefs.hear_others;
    let hear = Command::HearOthers { on: !others };
    let audio = Command::Settings {
        page: Some(Page::Audio),
    };
    menu.separator()
        .item(pick(suite, text::HEAR_OTHERS.into(), others, hear))
        .item(pick(suite, text::MIC_TEST.into(), false, Command::MicTest))
        .item(pick(suite, text::AUDIO_SETTINGS.into(), false, audio))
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
    all.extend(s.selection.into_iter().flat_map(|(a, b)| [a, b]));
    all
}

/// Where something let go at `t` starts.
pub fn near_stop(s: &Studio, b: gpui_kit::Bounds<Pixels>, t: f64) -> f64 {
    match s.snap {
        true => settled(t, &[0.0], &stops(s, None), secs(s.view, b, PULL)),
        false => t,
    }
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
