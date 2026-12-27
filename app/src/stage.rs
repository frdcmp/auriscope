//! The Studio in the window: the effects at the left, the tracks and their
//! clips under the pointer, the effect that is open under them, the script at
//! the right, and the deck at the bottom.

use auriscope::audio::input;
use auriscope::project::{MASTER, Marker, Rack, Status, Track, VOLUME};
use auriscope::sheet;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, CursorStyle, Entity, Focusable as _, FontWeight,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement,
    Pixels, Point, Render, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px, uniform_list,
};

use crate::control::{Command, Tool};
use crate::rack::Knob;
use crate::side::{add_menu, choice, editor, heading, preset_menu, slid};
use crate::studio::{Clip, Grip, Phase, RATE, Studio, problem_text, pulled};
use crate::suite::Suite;
use crate::track::{self, Edge, Hold, TOP, flag_at, hold, lane_at, lanes, secs, time_at};
use crate::window::{CLICK, Held, Shell};
use crate::{text, theme, views};

const ROW: f32 = 46.0;
/// How near a snap is felt, in pixels.
const PULL: f32 = 8.0;
/// The column of the effects, and that of the tracks' names.
const RACK: f32 = 244.0;
const NAMES: f32 = 168.0;

/// What is being pulled about on the timeline.
pub enum Pull {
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
}

/// What is being called something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Marker,
    Clip,
    Track,
    Preset,
    ExportName,
}

pub struct Typing {
    what: What,
    input: Entity<InputState>,
    _heard: Subscription,
}

/// An effect that is being carried to another place of the list.
#[derive(Clone)]
struct Carried {
    number: usize,
    name: &'static str,
}

impl Render for Carried {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded(px(6.))
            .bg(theme::raised())
            .text_size(px(13.))
            .child(self.name)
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

fn key_cap(s: &'static str) -> impl IntoElement {
    div()
        .px_1p5()
        .rounded(px(4.))
        .border_1()
        .border_color(theme::ink().opacity(0.18))
        .font_family(theme::MONO)
        .text_size(px(11.))
        .child(s)
}

/// A button with its key on it.
fn act(
    suite: &Suite,
    id: &'static str,
    label: impl Into<SharedString>,
    key: &'static str,
    command: Command,
) -> Button {
    let suite = suite.clone();
    Button::new(id)
        .label(label)
        .when(!key.is_empty(), |b| b.child(key_cap(key)))
        .on_click(move |_, _, cx| suite.press(command.clone(), cx))
}

fn lit(b: Button, on: bool) -> Button {
    if on {
        b.bg(theme::accent().opacity(0.16))
            .text_color(theme::accent())
    } else {
        b
    }
}

fn dot(status: Status, recorded: bool) -> impl IntoElement {
    let colour = match status {
        Status::Kept => Some(theme::good()),
        Status::Waiting if recorded => Some(theme::warn()),
        _ => None,
    };
    div()
        .size(px(9.))
        .mt(px(5.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(colour.unwrap_or(theme::dim()))
        .when_some(colour, |d, c| d.bg(c))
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
        if let Some((of, edge)) = flag_at(s, b, e.position) {
            let Some(was) = s.project().map(|p| p.markers[of].clone()) else {
                return;
            };
            self.studio.update(cx, |s, cx| {
                s.choose_marker(of);
                cx.notify();
            });
            if e.click_count > 1 {
                self.start_typing(What::Marker, was.file, window, cx);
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
        // On the times: the playhead.
        let Some(lane) = lane_at(s, b, e.position.y) else {
            self.studio.update(cx, |s, cx| {
                s.selection = None;
                s.seek(t);
                cx.notify();
            });
            return;
        };
        let held = hold(s, b, e.position).map(|(i, h)| (s.clips[i].clone(), h));
        let tool = s.tool;
        self.studio.update(cx, |s, cx| {
            s.track = lane;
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
        match &mut self.pull {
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
                let (a, b) = (was.start, was.end);
                let stops = stops(s, None);
                let (to, carry) = match edge {
                    Edge::Body(into) => {
                        let to = settled(t - *into, &[0.0, b - a], &stops, near).max(0.0);
                        ((to, to + b - a), true)
                    }
                    Edge::From => ((settled(t, &[0.0], &stops, near), b), false),
                    Edge::To => ((a, settled(t, &[0.0], &stops, near)), false),
                };
                self.studio.update(cx, |s, cx| {
                    if let Err(e) = s.place_marker(key, *of, to, carry) {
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
                let lane = lane_at(s, b, e.position.y).unwrap_or(was.lane);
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
            Some(Pull::Pan(last)) => {
                let by = *last - e.position.x;
                *last = e.position.x;
                self.studio.update(cx, |s, cx| {
                    let by = secs(s.view, b, by.into()) * RATE;
                    s.view = s.view.moved(by, s.total * RATE);
                    cx.notify();
                });
            }
            None => {}
        }
    }

    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        let b = self.track.get();
        // A click: the playhead goes there.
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
        ) = self.pull.take()
        {
            self.studio.update(cx, |s, cx| {
                s.selection = None;
                s.seek(time_at(s.view, b, at.x));
                cx.notify();
            });
        }
    }

    /// Up and down the tracks.
    fn scroll_tracks(&mut self, by: f32, cx: &mut Context<Self>) {
        let space = f32::from(self.track.get().size.height);
        self.studio.update(cx, |s, cx| {
            let of = s.project().map_or(1, |p| p.tracks.len());
            s.scroll = (s.scroll - by).clamp(0.0, lanes(space, of).1);
            cx.notify();
        });
    }

    fn track_wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let b = self.track.get();
        let d = e.delta.pixel_delta(px(40.0));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        if e.modifiers.control || e.modifiers.platform {
            return self.scroll_tracks(dy, cx);
        }
        self.studio.update(cx, |s, cx| {
            let total = s.total * RATE;
            if e.modifiers.shift || dx.abs() > dy.abs() {
                let by = if dx.abs() > dy.abs() { dx } else { dy };
                s.view = s.view.moved(secs(s.view, b, -by) * RATE, total);
            } else {
                let t = time_at(s.view, b, e.position.x) * RATE;
                let at = ((t - s.view.start) / s.view.len()).clamp(0.0, 1.0);
                s.view = s.view.zoomed(f64::from(-dy * 0.005).exp(), at, total);
            }
            cx.notify();
        });
    }

    fn pointer(&self, s: &Studio) -> CursorStyle {
        let held = match &self.pull {
            Some(Pull::Pan(_)) => return CursorStyle::ClosedHand,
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
        let flag = self.hover.and_then(|at| flag_at(s, self.track.get(), at));
        match flag {
            Some((_, Edge::Body(_))) => return CursorStyle::OpenHand,
            Some(_) => return CursorStyle::ResizeLeftRight,
            None => {}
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
        let input = cx.new(|cx| InputState::new(window, cx).default_value(now));
        input.update(cx, |i, cx| i.select_all(window, cx));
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
            // In the window of the export there is nothing to press Enter for.
            if done || typing.what == What::ExportName {
                let command = match typing.what {
                    What::Marker => Command::RenameMarker { name },
                    What::Clip => Command::Rename { name },
                    What::Track => Command::RenameTrack { name },
                    What::Preset => Command::KeepPreset { name },
                    What::ExportName => Command::ExportOptions {
                        words: vec![format!("name={name}")],
                    },
                };
                this.run(command, cx);
            }
            this.focus.focus(window, cx);
            cx.notify();
        });
        self.typing = Some(Typing {
            what,
            input,
            _heard: heard,
        });
        cx.notify();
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
        let mic = Button::new("mic")
            .ghost()
            .small()
            .icon(IconName::Mic)
            .label(mic)
            .max_w(px(260.))
            .dropdown_menu(move |menu, _, cx| mic_menu(&suite, menu, cx));
        let script = act(
            &self.suite,
            "script",
            text::SCRIPT,
            "",
            Command::ScriptPanel { on: !s.script_open },
        );
        let script = lit(script.small(), s.script_open).into_any_element();
        let export = Command::ExportPanel { on: true };
        let export = act(&self.suite, "export", text::EXPORT, "", export)
            .small()
            .primary()
            .tooltip(text::EXPORT_HINT);
        std::iter::once(mic.into_any_element())
            .chain([script])
            .chain([export.into_any_element()])
            .collect()
    }

    pub fn stage(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.studio.read(cx);
        if s.session.is_none() {
            return self.welcome(cx).into_any_element();
        }
        let pointer = self.pointer(s);
        let script = s.script_open;
        let line = s.line();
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
                    .when(line, |v| v.child(self.prompt(cx)))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .items_stretch()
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
                                    .on_scroll(
                                        cx.listener(|this, e, _, cx| this.track_wheel(e, cx)),
                                    )
                                    .relative()
                                    .child(track::track(&self.studio, self.track.clone()))
                                    .children(self.naming(cx)),
                            ),
                    )
                    .children(self.opened(cx)),
            )
            .when(script, |h| h.child(self.script(cx)))
            .into_any_element()
    }

    /// The name of a marker or of a clip, while it is typed, where it is.
    fn naming(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let typing = self.typing.as_ref()?;
        let (s, b) = (self.studio.read(cx), self.track.get());
        let (t, y) = match typing.what {
            What::Marker => (s.marker()?.start, track::flag_top()),
            What::Clip => {
                let c = s.clip()?;
                (c.start(), track::lane_top(s, b, c.lane))
            }
            _ => return None,
        };
        let x = track::x_of(s.view, b, t);
        let x = x.min(f32::from(b.size.width) - 260.).max(0.);
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(240.))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .bg(theme::panel())
                .rounded(px(5.))
                .child(Input::new(&typing.input).small()),
        )
    }

    /// The effects of the track, the clip or the master, and its volume.
    fn inspector(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let suite = &self.suite;
        let rack = s.rack.clone();
        let (preset, on, effects) = match s.racked() {
            Some((p, on, e)) => (p.to_owned(), on, e.to_vec()),
            None => (String::new(), true, Vec::new()),
        };
        let project = s.project();
        let own = project.map_or(Vec::new(), |p| {
            p.presets.iter().map(|p| p.name.clone()).collect()
        });
        let (open, there) = (s.effect, s.racked().is_some());
        let channel: Option<Track> = match rack {
            Rack::Track => s.track_now().cloned(),
            Rack::Master => project.map(|p| p.master.clone()),
            Rack::Clip => None,
        };
        let whose = match &rack {
            Rack::Clip => s.sheet().map(|c| c.name.clone()),
            _ => channel.as_ref().map(|t| t.name.clone()),
        };
        let colour = match rack {
            Rack::Master => theme::accent(),
            _ => track::colour(s.track_now()),
        };
        let clip = (rack == Rack::Clip).then(|| self.clip_card(s));
        let racks = [
            (Rack::Track, text::TRACK),
            (Rack::Clip, text::CLIP),
            (Rack::Master, MASTER),
        ]
        .map(|(of, name)| {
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
        let label = match preset.as_str() {
            "" => text::PRESETS.to_owned(),
            name => name.to_owned(),
        };
        let any = !effects.is_empty();
        let master = rack == Rack::Master;
        let inserts: Vec<_> = effects
            .iter()
            .enumerate()
            .map(|(i, e)| insert(suite, i + 1, e, open == Some(i + 1), on))
            .collect();
        let bars = channel.map(|t| {
            let who = t.name.clone();
            let refers = (rack == Rack::Track).then(|| {
                let (on, track) = (!t.reference, None);
                let command = Command::ReferenceTrack { on, track };
                choice(suite, "refers", text::REFERENCE_TRACK, t.reference, command)
                    .tooltip(text::REFERENCE_TRACK_HINT)
            });
            v_flex()
                .gap_2()
                .child(slid(&fader(t.volume_db), Held::Fader(who.clone()), cx))
                .child(slid(&pan(t.pan), Held::Pan(who), cx))
                .children(refers)
        });
        let typing = self.typing.as_ref().filter(|t| t.what == What::Preset);
        let typing = typing.map(|t| Input::new(&t.input).small());
        let save = Button::new("keep-preset")
            .small()
            .icon(IconName::Save)
            .tooltip(text::KEEP_PRESET)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_typing(What::Preset, preset.clone(), window, cx);
            }));
        let part = || {
            v_flex()
                .px_3()
                .py_3()
                .gap_2()
                .border_b_1()
                .border_color(theme::line())
        };
        v_flex()
            .id("inspector")
            .w(px(RACK))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .bg(theme::panel())
            .border_r_1()
            .border_color(theme::line())
            .child(
                part().child(h_flex().gap_1().children(racks)).child(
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
                ),
            )
            .when(there, |v| {
                v.child(
                    part()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(heading(text::EFFECTS))
                                .child(choice(
                                    suite,
                                    "rack-on",
                                    if on { text::ON } else { text::OFF },
                                    on,
                                    Command::EffectsOn { on: !on },
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(preset_menu(suite, "rack-presets", label, own))
                                .when(any, |h| h.child(save)),
                        )
                        .children(typing)
                        .children(inserts)
                        .child(add_menu(suite, "rack-add", master)),
                )
            })
            .children(bars.map(|b| part().child(heading(text::CHANNEL)).child(b)))
            .children(clip.map(|c| part().child(c)))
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
        let (high, _) = lanes(space, tracks.len());
        let (scroll, now) = (s.scroll, s.track);
        let each: Vec<_> = tracks
            .iter()
            .enumerate()
            .map(|(i, t)| self.name(i, t, i == now, high, cx))
            .collect();
        v_flex()
            .id("names")
            .w(px(NAMES))
            .flex_none()
            .min_h_0()
            .overflow_hidden()
            .border_r_1()
            .border_color(theme::line())
            .bg(theme::panel())
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let by = f32::from(e.delta.pixel_delta(px(40.0)).y);
                this.scroll_tracks(by, cx);
            }))
            .child(
                h_flex()
                    .h(px(TOP))
                    .flex_none()
                    .px_2()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme::line())
                    .child(heading(text::TRACKS))
                    .child(
                        act(
                            &self.suite,
                            "add-track",
                            text::ADD_TRACK,
                            "",
                            Command::AddTrack { name: None },
                        )
                        .ghost()
                        .xsmall(),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(v_flex().mt(px(-scroll)).children(each)),
            )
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
        let who = || Some(t.name.clone());
        let small = |id: &str, label: &'static str, tip, on: bool, colour, command: Command| {
            let suite = self.suite.clone();
            Button::new(SharedString::from(format!("{id}-{i}")))
                .xsmall()
                .label(label)
                .tooltip(tip)
                .when(on, |b| b.bg(colour).text_color(theme::on_accent()))
                .on_click(move |_, _, cx| suite.press(command.clone(), cx))
        };
        let which = (i + 1).to_string();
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
        let only = self
            .studio
            .read(cx)
            .project()
            .is_none_or(|p| p.tracks.len() < 2);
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
                    .when(now && !only, |h| {
                        h.child(
                            self.key(
                                "remove-track",
                                IconName::Trash,
                                text::REMOVE_TRACK,
                                false,
                                Command::RemoveTrack,
                            )
                            .xsmall(),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(small(
                        "mute",
                        "M",
                        text::MUTE_TRACK,
                        t.mute,
                        theme::warn(),
                        Command::MuteTrack {
                            on: !t.mute,
                            track: who(),
                        },
                    ))
                    .child(small(
                        "solo",
                        "S",
                        text::SOLO,
                        t.solo,
                        theme::good(),
                        Command::Solo {
                            on: !t.solo,
                            track: who(),
                        },
                    ))
                    .child(small(
                        "fx",
                        "FX",
                        text::TRACK_EFFECTS,
                        t.effects_on && !t.effects.is_empty(),
                        theme::accent(),
                        Command::TrackEffects {
                            on: !t.effects_on,
                            track: who(),
                        },
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_size(px(11.))
                            .text_color(theme::dim())
                            .child(format!("{:+.1}", t.volume_db).replace('-', "−")),
                    ),
            )
            .on_click(move |_, _, cx| {
                let which = which.clone();
                suite.press(Command::Track { which }, cx);
            })
            .into_any_element()
    }

    /// The effect that is open, with its curve or its knobs.
    fn opened(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let number = self.studio.read(cx).effect?;
        let e = self.effect(number, cx)?;
        let s = self.studio.read(cx);
        let rate = f64::from(s.project()?.sample_rate);
        let suite = &self.suite;
        let shut = Command::ShowEffect { number: None };
        let off = Command::SwitchEffect { number, on: !e.on };
        let head = h_flex()
            .gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(e.kind.label))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(theme::dim())
                    .child(e.kind.about),
            )
            .child(choice(
                suite,
                "opened-on",
                if e.on { text::ON } else { text::OFF },
                e.on,
                off,
            ))
            .child(choice(suite, "opened-shut", "✕", false, shut).ghost());
        Some(
            v_flex()
                .h(px(if e.kind.key == "eq" { 248. } else { 178. }))
                .flex_none()
                .px_4()
                .py_3()
                .gap_3()
                .bg(theme::card())
                .border_t_1()
                .border_color(theme::line())
                .child(head)
                .child(
                    div()
                        .id("opened")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(editor(self, number, &e, rate, true, cx)),
                ),
        )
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
                        Button::new("open-script")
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
                        Command::NewProject { name: None },
                    ))
                    .child(
                        Button::new("template")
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

    fn script(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let lines = lines(s);
        let markers = s.project().map_or(&[][..], |p| &p.markers);
        let title = if s.has_script() {
            text::SCRIPT
        } else {
            text::MARKERS
        };
        let done = |i: &&usize| markers[**i].status == Status::Kept;
        let (of, kept) = (lines.len(), lines.iter().filter(done).count());
        let part = kept as f32 / of.max(1) as f32;
        let trouble = s.trouble.clone();
        let (studio, suite) = (self.studio.clone(), self.suite.clone());
        v_flex()
            .w(px(264.))
            .flex_none()
            .min_h_0()
            .bg(theme::panel())
            .border_l_1()
            .border_color(theme::line())
            .child(
                v_flex()
                    .px_3p5()
                    .py_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme::line())
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(13.))
                                    .text_color(theme::dim())
                                    .child(text::done(kept, of)),
                            ),
                    )
                    .child(
                        div().h(px(4.)).rounded(px(2.)).bg(theme::raised()).child(
                            div()
                                .h_full()
                                .rounded(px(2.))
                                .bg(theme::good())
                                .w(gpui_kit::relative(part)),
                        ),
                    )
                    .children(
                        trouble
                            .map(|t| div().text_size(px(12.)).text_color(theme::warn()).child(t)),
                    ),
            )
            .child(
                uniform_list("lines", of, move |range, _, cx| {
                    rows(&studio, &suite, &lines[range], cx)
                })
                .track_scroll(&self.list)
                .flex_1()
                .min_h_0(),
            )
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.studio.read(cx);
        let tool = |id, name, key, is: Tool| {
            lit(
                act(&self.suite, id, name, key, Command::Tool { name: is })
                    .ghost()
                    .small(),
                s.tool == is,
            )
        };
        let plain = |id, name, command| act(&self.suite, id, name, "", command).ghost().small();
        let line = || div().w(px(1.)).h(px(20.)).mx_1p5().bg(theme::line());
        let ripple = s.project().is_some_and(|p| p.ripple);
        let take = s.sheet().map_or(0, |c| c.takes.len());
        let undo = |id, icon, tip, can: bool, command| {
            self.key(id, icon, tip, false, command)
                .small()
                .when(!can, |b| b.opacity(0.35))
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_1()
            .border_b_1()
            .border_color(theme::line())
            .child(tool("move", text::MOVE, "1", Tool::Move))
            .child(tool("select", text::SELECT, "2", Tool::Select))
            .child(tool("split", text::SPLIT, "3", Tool::Split))
            .child(line())
            .child(plain("pauses", text::PAUSES, Command::Pauses))
            .child(lit(
                plain("snap", text::SNAP, Command::Snap { on: !s.snap }),
                s.snap,
            ))
            .child(
                lit(
                    plain("ripple", text::RIPPLE, Command::Ripple { on: !ripple }),
                    ripple,
                )
                .tooltip(text::RIPPLE_HINT),
            )
            .when(take > 0, |h| {
                h.child(plain("trim", text::TRIM, Command::Trim).tooltip(text::TRIM_HINT))
            })
            .child(line())
            .child(
                plain(
                    "marker",
                    text::ADD_MARKER,
                    Command::AddMarker { name: None },
                )
                .tooltip(text::ADD_MARKER_HINT),
            )
            .child(
                Button::new("import")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .label(text::IMPORT)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_sounds(cx))),
            )
            .child(div().flex_1())
            .child(undo(
                "undo",
                IconName::Undo2,
                text::UNDO,
                s.can_undo(),
                Command::Undo,
            ))
            .child(undo(
                "redo",
                IconName::Redo2,
                text::REDO,
                s.can_redo(),
                Command::Redo,
            ))
            .child(line())
            .child(
                self.key(
                    "further",
                    IconName::Minus,
                    text::FURTHER,
                    false,
                    Command::Zoom { by: 1.4 },
                )
                .small(),
            )
            .child(
                self.key(
                    "closer",
                    IconName::Plus,
                    text::CLOSER,
                    false,
                    Command::Zoom { by: 1.0 / 1.4 },
                )
                .small(),
            )
            .child(
                act(&self.suite, "fit-all", "Fit", "F", Command::Fit)
                    .ghost()
                    .small(),
            )
    }

    /// The line to say, how, and what is known of it. Always as tall, so that
    /// the tracks stay still from one line to the next.
    fn prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.studio.read(cx);
        let Some((mark, line)) = s.mark.zip(s.marker()) else {
            return div().into_any_element();
        };
        let bar = || {
            v_flex()
                .flex_none()
                .px_5()
                .border_b_1()
                .border_color(theme::line())
                .bg(theme::card())
        };
        let problems = s.idle().then(|| {
            let all = s.problems(mark).into_iter().map(problem_text);
            all.collect::<Vec<_>>().join(" · ")
        });
        let problems = problems.filter(|p| !p.is_empty()).map(|p| {
            div()
                .min_w_0()
                .truncate()
                .text_color(theme::warn())
                .child(format!("⚠ {p}"))
        });
        let small = || h_flex().h(px(24.)).gap_3().text_size(px(12.5));
        let how = match &line.retake {
            Some(why) if s.redo() => why.clone(),
            _ => line.direction.clone(),
        };
        let guess = sheet::guess_secs(&line.text);
        let length = text::length(line.min_secs, line.max_secs, guess);
        let heard = matches!(s.phase, Phase::Reference { .. });
        let reference = s.has_reference().then(|| {
            let first = s.prefs.reference_first;
            let label = match heard {
                true => text::STOP.to_owned(),
                false => format!("▶ {}", text::REFERENCE),
            };
            h_flex()
                .flex_none()
                .gap_1()
                .child(lit(
                    act(&self.suite, "reference", label, "P", Command::Reference)
                        .ghost()
                        .xsmall(),
                    heard,
                ))
                .child(lit(
                    act(
                        &self.suite,
                        "reference-first",
                        text::REFERENCE_FIRST,
                        "",
                        Command::ReferenceFirst { on: !first },
                    )
                    .ghost()
                    .xsmall()
                    .tooltip(text::REFERENCE_FIRST_HINT),
                    first,
                ))
        });
        // Long lines get smaller letters rather than more room.
        let size = match line.text.chars().count() {
            0..=60 => 26.,
            61..=180 => 20.,
            _ => 16.,
        };
        bar()
            .h(px(126.))
            .py_2()
            .child(
                small()
                    .text_color(theme::dim())
                    .child(div().flex_none().child({
                        let all = lines(s);
                        let at = all.iter().position(|i| *i == mark);
                        text::done(at.map_or(0, |a| a + 1), all.len())
                    }))
                    .child(file_name(&line.file).text_color(theme::ink()))
                    .children(length.map(|l| div().flex_none().child(l)))
                    .child(div().flex_1())
                    .children(reference),
            )
            .child(
                v_flex()
                    .id("say")
                    .flex_1()
                    .min_h_0()
                    .justify_center()
                    .overflow_y_scroll()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(size))
                    .line_height(gpui_kit::relative(1.25))
                    .child(line.text.clone()),
            )
            .child(
                small()
                    .text_size(px(14.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(theme::warn())
                            .child(how),
                    )
                    .children(problems),
            )
            .into_any_element()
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
            (Phase::Reference { record: true, .. }, _, _) => {
                (text::LISTEN.to_owned(), theme::accent())
            }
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
        let takes = sheet.map_or(0, |c| c.takes.len());
        let take = sheet.and_then(|c| c.take).unwrap_or(0);
        let (led, has) = (s.line(), s.recorded().is_some());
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
                .on_click(move |_, _, cx| suite.press(Command::Record { again: false }, cx))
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
                        .w(px(118.))
                        .font_family(theme::MONO)
                        .text_size(px(22.))
                        .child(views::clock(clock)),
                )
                .child(
                    div()
                        .w(px(90.))
                        .h(px(13.))
                        .flex_none()
                        .child(views::meter([s.level, s.level])),
                )
                .child(self.key("play", play, text::PLAY, false, Command::Toggle))
                .child(self.key(
                    "play-clip",
                    IconName::SquarePlay,
                    text::PLAY_CLIP,
                    false,
                    Command::PlayClip,
                ))
                .child(self.key(
                    "loop-tracks",
                    IconName::Repeat,
                    text::LOOP,
                    s.looping,
                    Command::Loop { on: !s.looping },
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
                .map(|h| match (busy, led) {
                    (true, _) => h.child(act(
                        suite,
                        "stop",
                        if recording {
                            text::STOP
                        } else {
                            text::RECORD_NOW
                        },
                        "R",
                        Command::Record { again: false },
                    )),
                    (_, true) => h
                        .child(act(suite, "skip", text::SKIP, "N", Command::Skip).ghost())
                        .when(has, |h| {
                            h.child(act(
                                suite,
                                "again",
                                text::RECORD_AGAIN,
                                "R",
                                Command::Record { again: true },
                            ))
                            .child(act(suite, "keep", text::KEEP, "Enter", Command::Keep).primary())
                        }),
                    _ => h.when(has, |h| {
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

/// The file a line becomes. In a narrow place its folder gives way first.
fn file_name(whole: &str) -> gpui_kit::Div {
    let (folder, name) = match whole.rfind('/') {
        Some(at) => whole.split_at(at + 1),
        None => ("", whole),
    };
    h_flex()
        .min_w_0()
        .font_family(theme::MONO)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(theme::dim())
                .child(folder.to_owned()),
        )
        .child(div().flex_none().child(name.to_owned()))
}

/// The markers, the script's in its order.
fn lines(s: &Studio) -> Vec<usize> {
    (0..s.project().map_or(0, |p| p.markers.len())).collect()
}

/// One effect of the list: whether it is heard, its name, and the way out.
fn insert(
    suite: &Suite,
    number: usize,
    e: &auriscope::effects::Effect,
    open: bool,
    heard: bool,
) -> AnyElement {
    let press = |command: Command| {
        let suite = suite.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            suite.press(command.clone(), cx);
        }
    };
    let on = e.on && heard;
    let carried = Carried {
        number,
        name: e.kind.label,
    };
    let to = suite.clone();
    h_flex()
        .id(("insert", number))
        .h(px(30.))
        .pl_2()
        .pr_1()
        .gap_2()
        .rounded(px(6.))
        .bg(if open { theme::raised() } else { theme::card() })
        .border_1()
        .border_color(if open { theme::accent() } else { theme::line() })
        .cursor_pointer()
        .hover(|d| d.bg(theme::raised()))
        .child(
            div()
                .id(("power", number))
                .size(px(11.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(if on { theme::accent() } else { theme::dim() })
                .when(e.on, |d| {
                    d.bg(if on { theme::accent() } else { theme::dim() })
                })
                .on_click(press(Command::SwitchEffect { number, on: !e.on })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .when(!on, |d| d.text_color(theme::dim()))
                .child(e.kind.label),
        )
        .child(
            Button::new(("insert-gone", number))
                .ghost()
                .xsmall()
                .label("✕")
                .tooltip(text::REMOVE_EFFECT)
                .on_click(press(Command::RemoveEffect { number })),
        )
        .on_click(press(Command::ShowEffect {
            number: (!open).then_some(number),
        }))
        .on_drag(carried, |c, _, _, cx| cx.new(|_| c.clone()))
        .drag_over::<Carried>(|d, _, _, _| d.border_color(theme::ink()))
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

fn rows(studio: &Entity<Studio>, suite: &Suite, lines: &[usize], cx: &App) -> Vec<AnyElement> {
    let s = studio.read(cx);
    let row = |i: &usize| {
        let i = *i;
        let project = s.project()?;
        let line = project.markers.get(i)?;
        let on = Some(i) == s.mark;
        let of = project.clip_of(i);
        let clip = s.clips.iter().find(|c| Some(c.of) == of);
        let long = clip.map(|c| format!("{:.1} s", c.end() - c.start()));
        let (suite, which) = (suite.clone(), line.file.clone());
        let row = h_flex()
            .id(i)
            .h(px(ROW))
            .w_full()
            .items_start()
            .gap_2()
            .px_3()
            .pt(px(5.))
            .border_l_2()
            .border_color(if on {
                theme::accent()
            } else {
                gpui_kit::transparent_black()
            })
            .cursor_pointer()
            .when(on, |d| d.bg(theme::raised()))
            .when(!on, |d| d.hover(|d| d.bg(theme::card())))
            .child(dot(line.status, clip.is_some()))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        file_name(&line.file)
                            .text_size(px(13.))
                            .when(line.status == Status::Skipped, |d| {
                                d.text_color(theme::dim())
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::soft())
                            .child(line.text.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(theme::dim())
                    .children(long),
            )
            .on_click(move |_, _, cx| {
                let which = which.clone();
                suite.press(Command::Marker { which }, cx);
            });
        Some(row.into_any_element())
    };
    lines.iter().filter_map(row).collect()
}

fn mic_menu(
    suite: &Suite,
    menu: gpui_kit::component::menu::PopupMenu,
    cx: &App,
) -> gpui_kit::component::menu::PopupMenu {
    let s = suite.studio.read(cx);
    let item = |label: String, on: bool, command: Command| {
        let suite = suite.clone();
        PopupMenuItem::new(label)
            .checked(on)
            .on_click(move |_, _, cx| suite.press(command.clone(), cx))
    };
    let wanted = s.prefs.mic.clone();
    let mut menu = menu.scrollable(true).max_h(px(460.)).item(item(
        text::SYSTEM_MIC.into(),
        wanted.is_none(),
        Command::Mic { name: None },
    ));
    for name in input::devices().unwrap_or_default() {
        let on = wanted.as_ref().is_some_and(|w| name.contains(w.as_str()));
        let command = Command::Mic {
            name: Some(name.clone()),
        };
        menu = menu.item(item(name, on, command));
    }
    let inputs = s.mic.as_ref().map_or(0, |m| m.channels);
    if inputs > 1 {
        let chosen = s.prefs.channel;
        menu = menu.separator().item(item(
            text::VOICE_INPUT.into(),
            chosen.is_none(),
            Command::MicChannel { number: None },
        ));
        for n in 1..=inputs {
            let command = Command::MicChannel { number: Some(n) };
            menu = menu.item(item(text::mic_input(n), chosen == Some(n - 1), command));
        }
    }
    let (first, others) = (s.prefs.reference_first, s.prefs.hear_others);
    menu.separator()
        .item(item(
            text::HEAR_OTHERS.into(),
            others,
            Command::HearOthers { on: !others },
        ))
        .item(item(
            text::REFERENCE_FIRST_HINT.into(),
            first,
            Command::ReferenceFirst { on: !first },
        ))
        .item(item(text::MIC_TEST.into(), false, Command::MicTest))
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
