//! The Studio in the window: the script at the side, the line to say, the
//! tools, the track under the pointer, and the deck at the bottom.

use auriscope::audio::input;
use auriscope::effects;
use auriscope::session::Status;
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
    Pixels, Point, ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, div, px, uniform_list,
};

use crate::control::{Command, Tool};
use crate::studio::{Grip, Phase, RATE, Studio, problem_text, pulled};
use crate::suite::Suite;
use crate::track::{self, MARKS, RULER, grip, secs, time_at};
use crate::window::{CLICK, Shell};
use crate::{text, theme, views};

const ROW: f32 = 46.0;
/// How near a snap is felt, in pixels.
const PULL: f32 = 8.0;

/// What is being pulled about on the track.
pub enum Pull {
    Piece {
        piece: usize,
        grip: Grip,
        at: Point<Pixels>,
        /// The edit before, and the one so far.
        was: auriscope::edit::Edit,
        now: Option<auriscope::edit::Edit>,
    },
    Select {
        from: f64,
        at: Point<Pixels>,
        moved: bool,
    },
    Pan(Pixels),
}

pub struct Rename {
    pub input: Entity<InputState>,
    _heard: Subscription,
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

fn dot(status: Status, takes: usize, led: bool) -> impl IntoElement {
    let colour = match status {
        Status::Kept => Some(theme::good()),
        Status::Waiting if takes > 0 && led => Some(theme::warn()),
        Status::Waiting if takes > 0 => Some(theme::good()),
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
        self.rename = None;
        if e.button == MouseButton::Middle {
            self.pull = Some(Pull::Pan(e.position.x));
            return;
        }
        let lane = self.track.get();
        let s = self.studio.read(cx);
        if s.recording() {
            return;
        }
        let t = time_at(s.view, lane, e.position.x);
        let high = f32::from(e.position.y - lane.origin.y);
        // The names: a marker, chosen or called something else.
        if (RULER..RULER + MARKS).contains(&high) {
            let under = s.clips.iter().find(|c| t >= c.start() && t <= c.end());
            if let Some(slot) = under.map(|c| c.slot) {
                let twice = e.click_count > 1 && !s.led();
                self.studio.update(cx, |s, cx| {
                    if s.cur != slot {
                        s.go(slot);
                    }
                    cx.notify();
                });
                if twice {
                    self.start_rename(window, cx);
                }
            }
            return;
        }
        let held = grip(s, lane, e.position).filter(|_| s.tool == Tool::Move);
        let was = s.clip().map(|c| c.edit.clone());
        match (s.tool, held, was) {
            (Tool::Split, _, _) => {
                self.studio.update(cx, |s, _| s.seek(t));
                self.run(Command::Split, cx);
            }
            (_, Some((piece, grip)), Some(was)) => {
                self.studio.update(cx, |s, cx| {
                    s.stop();
                    s.piece = piece;
                    cx.notify();
                });
                self.pull = Some(Pull::Piece {
                    piece,
                    grip,
                    at: e.position,
                    was,
                    now: None,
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
        let lane = self.track.get();
        let s = self.studio.read(cx);
        let t = time_at(s.view, lane, e.position.x);
        match &mut self.pull {
            Some(Pull::Piece {
                piece,
                grip,
                at,
                was,
                now,
            }) => {
                if now.is_none() && f32::from(e.position.x - at.x).abs() <= CLICK {
                    return;
                }
                let (Some(clip), Some(take)) = (s.clip(), s.take()) else {
                    return;
                };
                let (t, base) = (t - clip.base, clip.base);
                let near = secs(s.view, lane, PULL);
                let t = match s.snap {
                    true => snapped(t, *grip, *piece, was, s, base, near),
                    false => t,
                };
                let edit = pulled(was, *piece, *grip, t, take.measure.recorded_secs);
                *now = Some(edit.clone());
                self.studio.update(cx, |s, cx| {
                    s.preview(edit);
                    cx.notify();
                });
            }
            Some(Pull::Select { from, at, moved }) => {
                *moved |= f32::from(e.position.x - at.x).abs() > CLICK;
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
                    let by = secs(s.view, lane, by.into()) * RATE;
                    s.view = s.view.moved(by, s.total * RATE);
                    cx.notify();
                });
            }
            None => {}
        }
    }

    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        let lane = self.track.get();
        match self.pull.take() {
            Some(Pull::Piece { now: Some(e), .. }) => self.studio.update(cx, |s, cx| {
                s.commit(Some(e));
                cx.notify();
            }),
            // A click: the playhead goes there.
            Some(
                Pull::Piece { at, now: None, .. }
                | Pull::Select {
                    at, moved: false, ..
                },
            ) => self.studio.update(cx, |s, cx| {
                s.selection = None;
                s.seek(time_at(s.view, lane, at.x));
                cx.notify();
            }),
            _ => {}
        }
    }

    fn track_wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        let lane = self.track.get();
        let d = e.delta.pixel_delta(px(40.0));
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        self.studio.update(cx, |s, cx| {
            let total = s.total * RATE;
            if e.modifiers.shift || dx.abs() > dy.abs() {
                let by = if dx.abs() > dy.abs() { dx } else { dy };
                s.view = s.view.moved(secs(s.view, lane, -by) * RATE, total);
            } else {
                let t = time_at(s.view, lane, e.position.x) * RATE;
                let at = ((t - s.view.start) / s.view.len()).clamp(0.0, 1.0);
                s.view = s.view.zoomed(f64::from(-dy * 0.005).exp(), at, total);
            }
            cx.notify();
        });
    }

    fn pointer(&self, s: &Studio) -> CursorStyle {
        let hold = match &self.pull {
            Some(Pull::Pan(_)) => return CursorStyle::ClosedHand,
            Some(Pull::Piece { grip, .. }) => Some(*grip),
            Some(Pull::Select { .. }) => return CursorStyle::IBeam,
            None => self
                .hover
                .filter(|_| s.tool == Tool::Move)
                .and_then(|at| grip(s, self.track.get(), at))
                .map(|g| g.1),
        };
        match (hold, s.tool) {
            (Some(Grip::From | Grip::To), _) => CursorStyle::ResizeLeftRight,
            (Some(Grip::FadeIn | Grip::FadeOut), _) => CursorStyle::PointingHand,
            (Some(Grip::Body(_)), _) => CursorStyle::OpenHand,
            (None, Tool::Select) => CursorStyle::IBeam,
            (None, Tool::Split) => CursorStyle::Crosshair,
            _ => CursorStyle::Arrow,
        }
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.studio.read(cx).slot().map(|s| s.id.clone()) else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(id));
        input.update(cx, |i, cx| i.select_all(window, cx));
        input.focus_handle(cx).focus(window, cx);
        let heard = cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
            match e {
                InputEvent::PressEnter { .. } => {
                    let name = input.read(cx).value().to_string();
                    this.run(Command::Rename { name }, cx);
                }
                InputEvent::Blur => {}
                _ => return,
            }
            this.rename = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        self.rename = Some(Rename {
            input,
            _heard: heard,
        });
        cx.notify();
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
        vec![
            mic.into_any_element(),
            lit(script.small(), s.script_open).into_any_element(),
            act(&self.suite, "export", text::EXPORT, "", Command::Export)
                .small()
                .primary()
                .tooltip(text::EXPORT_HINT)
                .into_any_element(),
        ]
    }

    pub fn stage(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.studio.read(cx);
        if s.session.is_none() {
            return self.welcome(cx).into_any_element();
        }
        let pointer = self.pointer(s);
        h_flex()
            .flex_1()
            .min_w_0()
            .items_stretch()
            .when(s.script_open, |h| h.child(self.script(cx)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(self.tools(cx))
                    .child(self.prompt(cx))
                    .child(
                        div()
                            .id("track")
                            .flex_1()
                            .min_h_0()
                            .cursor(pointer)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::track_down))
                            .on_mouse_down(MouseButton::Middle, cx.listener(Self::track_down))
                            .on_scroll(cx.listener(|this, e, _, cx| this.track_wheel(e, cx)))
                            .child(track::track(&self.studio, self.track.clone())),
                    ),
            )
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
                        Button::new("open-script")
                            .primary()
                            .icon(IconName::FolderOpen)
                            .label(text::OPEN_SCRIPT)
                            .on_click(cx.listener(|this, _, _, cx| this.ask_file(cx))),
                    )
                    .child(act(
                        &self.suite,
                        "new-recording",
                        text::NEW_RECORDING,
                        "",
                        Command::NewRecording,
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
        let lines = s.session.as_ref().map_or(&[][..], |s| &s.report.lines);
        let (of, kept) = (
            lines.len(),
            lines.iter().filter(|l| l.status == Status::Kept).count(),
        );
        let part = kept as f32 / of.max(1) as f32;
        let trouble = s.trouble.clone();
        let (studio, suite) = (self.studio.clone(), self.suite.clone());
        v_flex()
            .w(px(290.))
            .flex_none()
            .min_h_0()
            .bg(theme::panel())
            .border_r_1()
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
                                    .children(s.name()),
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
                    rows(&studio, &suite, range, cx)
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
        let trimmed = s.take().is_some_and(|t| t.pieces.is_some());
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
            .when(trimmed, |h| {
                h.child(plain("trim", text::TRIM, Command::Trim).tooltip(text::TRIM_HINT))
            })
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
    /// the track stays still from one line to the next.
    fn prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = self.studio.read(cx);
        let (Some(slot), Some(session)) = (s.slot(), &s.session) else {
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
        let problems = s.take().filter(|_| s.idle()).map(|t| {
            let all = t.measure.problems.iter().map(|p| problem_text(*p));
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
        let effect = self.effect(s);
        if !s.led() {
            // Nothing to read: the file is what counts.
            let only = session.slots.len() < 2;
            return bar()
                .child(
                    small()
                        .h(px(44.))
                        .child(match &self.rename {
                            Some(r) => div()
                                .w(px(320.))
                                .child(Input::new(&r.input).small())
                                .into_any_element(),
                            None => div()
                                .font_family(theme::MONO)
                                .text_size(px(15.))
                                .child(slot.file_name())
                                .into_any_element(),
                        })
                        .child(
                            Button::new("rename")
                                .ghost()
                                .xsmall()
                                .label(text::RENAME)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_rename(window, cx);
                                })),
                        )
                        .child(effect)
                        .children(problems)
                        .child(div().flex_1())
                        .when(!only, |h| {
                            h.child(
                                self.key(
                                    "remove-marker",
                                    IconName::Trash,
                                    text::REMOVE,
                                    false,
                                    Command::Remove,
                                )
                                .xsmall(),
                            )
                        }),
                )
                .into_any_element();
        }
        let how = match &slot.retake {
            Some(why) if s.redo() => why.clone(),
            _ => slot.direction.clone(),
        };
        let guess = sheet::guess_secs(&slot.text);
        let length = text::length(slot.min_secs, slot.max_secs, guess);
        let heard = matches!(s.phase, Phase::Reference { .. });
        let reference = slot.reference.is_some().then(|| {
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
        let size = match slot.text.chars().count() {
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
                    .child(
                        div()
                            .flex_none()
                            .child(text::done(s.cur + 1, session.slots.len())),
                    )
                    .child(file_name(&slot.file_name()).text_color(theme::ink()))
                    .children(length.map(|l| div().flex_none().child(l)))
                    .child(effect)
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
                    .child(slot.text.clone()),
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

    /// The line's effect: chosen here, or only said when a script decides it.
    fn effect(&self, s: &Studio) -> AnyElement {
        let name = match s.slot().map_or("", |s| s.preset_name.as_str()) {
            "" => text::NO_EFFECT.to_owned(),
            name => text::effect(name),
        };
        if !s.free_effects() {
            return div().flex_none().child(name).into_any_element();
        }
        let suite = self.suite.clone();
        Button::new("effect")
            .xsmall()
            .ghost()
            .label(name)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let none = (String::new(), String::new());
                let all = std::iter::once(none).chain(effects::known());
                all.fold(menu.scrollable(true).max_h(px(420.)), |menu, (key, _)| {
                    let suite = suite.clone();
                    let label = match key.as_str() {
                        "" => text::NO_EFFECT.to_owned(),
                        key => key.to_owned(),
                    };
                    menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let name = key.clone();
                        suite.press(Command::Effect { name }, cx);
                    }))
                })
            })
            .into_any_element()
    }

    /// The bottom bar of the Studio.
    pub fn deck(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let s = self.studio.read(cx);
        let session = s.session.as_ref()?;
        let suite = &self.suite;
        let recording = s.recording();
        let busy = !s.idle();
        let id = &session.slots[s.cur].id;
        let (note, colour) = match (&s.phase, &s.error, &s.said) {
            (Phase::Recording { .. }, _, _) => (text::recording(id), theme::red()),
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
        let takes = session.report.lines[s.cur].takes.len();
        let take = s.shown[s.cur].map_or(0, |t| t + 1);
        let (led, has) = (s.led(), s.clip().is_some());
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
                    "play-all",
                    IconName::ListVideo,
                    text::PLAY_ALL,
                    false,
                    Command::PlayAll,
                ))
                .child(self.key(
                    "loop-marker",
                    IconName::Repeat,
                    text::LOOP_MARKER,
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
                        .child(act(
                            suite,
                            "marker",
                            text::MARKER,
                            "M",
                            Command::Marker,
                        ))
                    }),
                })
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

fn rows(
    studio: &Entity<Studio>,
    suite: &Suite,
    range: std::ops::Range<usize>,
    cx: &App,
) -> Vec<AnyElement> {
    let s = studio.read(cx);
    let Some(session) = &s.session else {
        return Vec::new();
    };
    let row = |i: usize| {
        let (slot, entry) = (session.slots.get(i)?, &session.report.lines[i]);
        let on = i == s.cur;
        let clip = s.clips.iter().find(|c| c.slot == i);
        let long = clip.map(|c| format!("{:.1} s", c.end() - c.start()));
        let (suite, which) = (suite.clone(), slot.id.clone());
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
            .child(dot(entry.status, entry.takes.len(), s.led()))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        file_name(&slot.file_name())
                            .text_size(px(13.))
                            .when(entry.status == Status::Skipped, |d| {
                                d.text_color(theme::dim())
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::soft())
                            .child(slot.text.clone()),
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
                suite.press(Command::Line { which }, cx);
            });
        Some(row.into_any_element())
    };
    range.filter_map(row).collect()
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
    menu.separator()
        .item(item(text::MIC_TEST.into(), false, Command::MicTest))
}

/// The nearest thing worth stopping at, if one is near: the playhead, the
/// selection, another piece.
fn snapped(
    t: f64,
    grip: Grip,
    piece: usize,
    was: &auriscope::edit::Edit,
    s: &Studio,
    base: f64,
    near: f64,
) -> f64 {
    let pieces = was.pieces.iter().enumerate();
    let mut stops: Vec<f64> = pieces
        .filter(|(i, _)| *i != piece)
        .flat_map(|(_, p)| [p.at, p.end()])
        .collect();
    stops.push(s.head - base);
    stops.extend(
        s.selection
            .into_iter()
            .flat_map(|(a, b)| [a - base, b - base]),
    );
    let ends = match grip {
        Grip::Body(into) => vec![-into, was.pieces[piece].secs() - into],
        _ => vec![0.0],
    };
    let ways = ends
        .iter()
        .flat_map(|e| stops.iter().map(move |stop| stop - (t + e)));
    ways.filter(|by| by.abs() <= near)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .map_or(t, |by| t + by)
}
