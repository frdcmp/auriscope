//! The script recorder, a window of its own: the line there is to say, in letters to
//! be read from the microphone, among the others, and one button that says what goes
//! on. What it does by itself is in `flow`.

use std::cell::{Cell, RefCell};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState,
    ParentElement as _, PathBuilder, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, canvas, div, list, point, px, relative,
};

use auriscope::project::bare;

use crate::control::{Command, Said, ScriptOption};
use crate::floating::shutter;
use crate::flow::{COUNTS, Step};
use crate::stage::What;
use crate::studio::Studio;
use crate::suite::Suite;
use crate::window::{Shell, clicked};
use crate::{press, text, theme, track};

const BAR: f32 = 40.0;
const BUTTON: f32 = 56.0;
/// Where the text of every line begins.
const LEFT: f32 = 51.0;

/// The list of the lines: where it is, and where it goes.
pub struct Lines {
    state: ListState,
    /// Those that are in it, and the one in its middle.
    all: RefCell<Vec<usize>>,
    middle: Cell<Option<usize>>,
    /// How far it still was, while it goes there.
    left: Cell<Option<f32>>,
    /// The settings are open.
    pub settings: bool,
    /// What hears the keys in the window.
    pub focus: Option<FocusHandle>,
}

impl Default for Lines {
    fn default() -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Top, px(400.)),
            all: RefCell::default(),
            middle: Cell::default(),
            left: Cell::default(),
            settings: false,
            focus: None,
        }
    }
}

impl Lines {
    /// The chosen line comes to the middle, as in the words of a song.
    fn follow(&self, lines: &[usize], mark: Option<usize>, window: &mut Window) {
        let at = mark.and_then(|m| lines.iter().position(|l| *l == m));
        if *self.all.borrow() != lines {
            self.state.reset(lines.len());
            *self.all.borrow_mut() = lines.to_vec();
            self.middle.set(None);
        }
        if self.middle.get() != mark {
            self.middle.set(mark);
            self.left.set(Some(f32::MAX));
        }
        let (Some(at), Some(was)) = (at, self.left.get()) else {
            return;
        };
        let view = self.state.viewport_bounds();
        if let Some(line) = self.state.bounds_for_item(at) {
            let far = f32::from(line.center().y - view.center().y);
            // It is there, or the list has no more to give.
            if far.abs() < 1.0 || (far - was).abs() < 0.05 {
                return self.left.set(None);
            }
            self.left.set(Some(far));
            let step = far * 0.18;
            let step = if far.abs() < 6.0 { far } else { step };
            self.state.scroll_by(px(step));
        } else {
            // Far away, or not drawn yet.
            self.state.scroll_to(ListOffset {
                item_ix: at.saturating_sub(3),
                offset_in_item: px(0.),
            });
        }
        window.request_animation_frame();
    }
}

pub fn inside(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let suite = &shell.suite;
    let s = shell.studio.read(cx);
    s.project()?;
    window.set_window_title(text::RECORDER);
    let lines = s.lines();
    shell.lines.follow(&lines, s.mark, window);
    let trouble = s.trouble.clone().map(|t| (t, theme::warn()));
    let wrong = s.error.clone().map(|e| (e, theme::red()));
    let notes = trouble.into_iter().chain(wrong).map(|(t, ink)| {
        div()
            .flex_none()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme::line())
            .text_size(px(12.))
            .text_color(ink)
            .child(t)
    });
    let notes: Vec<_> = notes.collect();
    // Until there is one, only how to get it.
    let empty = !s.has_script() && shell.wording.is_none();
    let gear = press::button("recorder-settings")
        .ghost()
        .small()
        .icon(Icon::new(IconName::Settings).text_color(theme::soft()))
        .tooltip(text::SETTINGS)
        .on_click(cx.listener(|this, _, _, cx| {
            this.lines.settings = !this.lines.settings;
            cx.notify();
        }));
    let bar = TitleBar::new()
        .window_controls(false)
        .cursor_grab()
        .h(px(BAR))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .pr_1p5()
                .child(
                    h_flex()
                        .id("whose-lines")
                        .flex_none()
                        // The bar grows with what is in it, over the edge.
                        .max_w(window.viewport_size().width - px(104.))
                        .overflow_x_scroll()
                        .gap_1()
                        .map(|d| match empty {
                            true => d
                                .px_2p5()
                                .text_size(px(12.5))
                                .text_color(theme::soft())
                                .child(text::RECORDER),
                            false => d.children(whose(suite, s)),
                        }),
                )
                .child(div().flex_1())
                .children((!empty).then(|| clicked(gear)))
                .child(clicked(shutter(suite, Command::ScriptPanel { on: false }))),
        );
    let to = cx.entity();
    let rows = list(shell.lines.state.clone(), move |at, _, cx| {
        to.update(cx, |shell, cx| {
            row(shell, &lines, at, cx).unwrap_or_else(|| div().into_any_element())
        })
    });
    let rows = match empty {
        true => no_script(cx).into_any_element(),
        false => rows.flex_1().min_h_0().w_full().into_any_element(),
    };
    let settings = (shell.lines.settings && !empty).then(|| settings(shell, cx));
    Some(
        v_flex()
            .relative()
            .size_full()
            .child(bar)
            .children(notes)
            .child(rows)
            .children(settings)
            .into_any_element(),
    )
}

/// Instead of the lines, where they come from.
fn no_script(cx: &Context<Shell>) -> impl IntoElement + use<> {
    let small = |id, label| press::button(id).ghost().small().label(label);
    v_flex()
        .flex_1()
        .min_h_0()
        .px_6()
        .pb(px(BAR / 2.0))
        .items_center()
        .justify_center()
        .gap_2()
        .child(
            Icon::new(IconName::ScrollText)
                .size(px(34.))
                .text_color(theme::accent()),
        )
        .child(div().mt_1().text_size(px(18.)).child(text::NO_SCRIPT))
        .child(
            div()
                .text_center()
                .text_size(px(13.))
                .text_color(theme::dim())
                .child(text::NO_SCRIPT_HINT),
        )
        .child(
            press::button("import-script")
                .primary()
                .mt_3()
                .label(text::IMPORT_SCRIPT)
                .icon(IconName::FolderOpen)
                .on_click(cx.listener(|this, _, _, cx| this.ask_sounds(None, cx))),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    small("script-template", text::SAVE_TEMPLATE)
                        .on_click(cx.listener(|this, _, _, cx| this.ask_template(cx))),
                )
                .child(
                    small("write-line", text::WRITE_LINE)
                        .on_click(cx.listener(|this, _, window, cx| this.write_line(window, cx))),
                ),
        )
}

/// Whose lines to see, with how many of them are recorded.
fn whose(suite: &Suite, s: &Studio) -> Vec<AnyElement> {
    let Some(project) = s.project() else {
        return Vec::new();
    };
    let count = |of: Option<&str>| {
        let here = |t: &str| of.is_none_or(|o| o.eq_ignore_ascii_case(t));
        let all = project.markers.iter().enumerate();
        let all = all.filter(|(_, m)| here(&m.track));
        all.fold((0, 0), |(kept, of), (i, _)| {
            (kept + usize::from(project.clip_of(i).is_some()), of + 1)
        })
    };
    let now = s.whose_lines();
    let chip = |i: usize, name: &str, colour: Option<Hsla>, on: bool, track: Option<String>| {
        let (kept, of) = count(track.as_deref());
        let suite = suite.clone();
        let chip = h_flex()
            .id(("whose", i))
            .h(px(24.))
            .px_2p5()
            .gap_1p5()
            .flex_none()
            .rounded(px(12.))
            .cursor_pointer()
            .occlude()
            .text_size(px(12.))
            .map(|d| match on {
                true => d.bg(theme::raised()).text_color(theme::ink()),
                false => d
                    .text_color(theme::soft())
                    .hover(|d| d.text_color(theme::ink())),
            })
            .children(colour.map(|c| div().size(px(7.)).rounded_full().bg(c)))
            .child(name.to_owned())
            .when(on, |d| {
                d.child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(10.5))
                        .text_color(if kept == of {
                            theme::good()
                        } else {
                            theme::dim()
                        })
                        .child(format!("{kept}/{of}")),
                )
            })
            .on_click(move |_, _, cx| {
                let track = track.clone();
                suite.press(Command::ScriptOf { track }, cx);
            });
        chip.into_any_element()
    };
    let mut all = vec![chip(0, text::EVERYBODY, None, now.is_none(), None)];
    let have = |name: &str| project.markers.iter().any(|m| m.track == name);
    let tracks: Vec<_> = project.tracks.iter().filter(|t| have(&t.name)).collect();
    if tracks.len() > 1 {
        all.extend(tracks.into_iter().enumerate().map(|(i, t)| {
            let on = now.is_some_and(|n| n.eq_ignore_ascii_case(&t.name));
            let colour = track::colour(Some(t));
            chip(i + 1, &t.name, Some(colour), on, Some(t.name.clone()))
        }));
    }
    all
}

/// The text of a line, while it is written.
pub struct Wording {
    /// The marker it is of.
    of: String,
    input: Entity<TextareaState>,
    _heard: Subscription,
}

impl Shell {
    /// A line of no script: its place, and what is said is typed.
    fn write_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.studio.update(cx, |s, _| s.new_line()) {
            Ok(()) => self.write_text(window, cx),
            Err(e) => self.suite.complain(&e, cx),
        }
    }

    fn write_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.studio.read(cx).marker().map(|m| m.text.clone());
        let Some((now, of)) = now.zip(self.line_now(cx)) else {
            return;
        };
        let input = cx.new(|cx| {
            let new = TextareaState::new(window, cx);
            new.submit_on_enter(true).default_value(now)
        });
        input.focus_handle(cx).focus(window, cx);
        let heard = cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
            if !matches!(
                e,
                InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
            ) {
                return;
            }
            let Some(w) = this.wording.take() else {
                return;
            };
            let said = input.read(cx).value().trim().to_string();
            let what = Said::Text(said);
            let line = Some(w.of);
            this.suite.press(Command::Line { line, what }, cx);
            this.done_typing(window, cx);
            cx.notify();
        });
        self.wording = Some(Wording {
            of,
            input,
            _heard: heard,
        });
        cx.notify();
    }

    /// The keys are of the window again, whichever it is.
    pub fn done_typing(&self, window: &mut Window, cx: &mut Context<Self>) {
        let main = window.window_handle() == self.main;
        let own = self.lines.focus.as_ref().filter(|_| !main);
        own.unwrap_or(&self.focus).focus(window, cx);
    }

    /// The button, and its key.
    pub fn record_script(&self, cx: &mut Context<Self>) {
        let s = self.studio.read(cx);
        if !s.has_script() && !s.recording() {
            return;
        }
        let command = match (&s.run, s.recording()) {
            // What is said is over, and the next line comes.
            (_, true) => Command::Pause,
            (run, false) => Command::ScriptRecord { on: run.is_none() },
        };
        self.suite.press(command, cx);
    }
}

/// Something of the line that is written by pressing it. Empty, it says what goes
/// there only under the pointer.
fn written(
    id: &'static str,
    now: &str,
    none: &'static str,
    cx: &Context<Shell>,
    write: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> gpui_kit::Stateful<Div> {
    let empty = now.is_empty();
    div()
        .id(id)
        .rounded(px(4.))
        .cursor_text()
        .hover(|d| d.bg(theme::raised()))
        .when(empty, |d| {
            d.text_color(theme::dim())
                .opacity(0.)
                .group_hover("now", |d| d.opacity(1.))
                .child(none)
        })
        .when(!empty, |d| d.child(now.to_owned()))
        .on_click(cx.listener(move |this, _, window, cx| write(this, window, cx)))
}

fn row(shell: &Shell, lines: &[usize], at: usize, cx: &Context<Shell>) -> Option<AnyElement> {
    let s = shell.studio.read(cx);
    let project = s.project()?;
    let i = *lines.get(at)?;
    let line = project.markers.get(i)?;
    let track = project.tracks.get(project.track(&line.track)?);
    let colour = track::colour(track);
    if Some(i) == s.mark {
        return Some(now(shell, line, colour, cx));
    }
    let middle = s.mark.and_then(|m| lines.iter().position(|l| *l == m));
    let faint = match middle.map_or(1, |m| m.abs_diff(at)) {
        1 => 0.6,
        2 => 0.42,
        _ => 0.3,
    };
    let (suite, which) = (shell.suite.clone(), project.called(i));
    let has = project.clip_of(i).is_some();
    let row = h_flex()
        .id(i)
        .w_full()
        .py(px(8.))
        .pr(px(24.))
        .cursor_pointer()
        .opacity(faint)
        .hover(|d| d.opacity(1.))
        .child(
            h_flex()
                .w(px(LEFT))
                .flex_none()
                .pl(px(25.))
                .children(has.then(|| {
                    Icon::new(IconName::Check)
                        .size(px(14.))
                        .text_color(theme::good())
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(16.))
                .map(|d| match line.text.is_empty() {
                    true => d.text_color(theme::dim()).child(name_of(line)),
                    false => d.child(line.text.replace('\n', " ")),
                }),
        )
        .child(
            div()
                .flex_none()
                .pl_3()
                .text_size(px(12.))
                .text_color(colour)
                .child(line.track.clone()),
        )
        .on_click(move |_, _, cx| {
            let which = which.clone();
            suite.press(Command::Marker { which }, cx);
        });
    Some(row.into_any_element())
}

/// What stands for a line that has no text.
fn name_of(line: &auriscope::project::Marker) -> String {
    bare(&line.track, &line.file).to_owned()
}

/// The line there is to say.
fn now(
    shell: &Shell,
    line: &auriscope::project::Marker,
    colour: Hsla,
    cx: &Context<Shell>,
) -> AnyElement {
    let s = shell.studio.read(cx);
    let typing = |what| {
        let typing = shell.typing.as_ref().filter(|t| t.what == what);
        typing.map(|t| Input::new(&t.input).small())
    };
    // As it is typed: `0.5-2`.
    let end = |s: Option<f64>| s.map_or(String::new(), |s| s.to_string());
    let range = match (line.min_secs, line.max_secs) {
        (None, None) => String::new(),
        (a, b) => format!("{}-{}", end(a), end(b)),
    };
    let secs = match typing(What::Seconds) {
        Some(input) => div().w(px(90.)).child(input).into_any_element(),
        None => {
            let now = text::length(line.min_secs, line.max_secs, None).unwrap_or_default();
            written(
                "line-seconds",
                &now,
                text::NO_SECONDS,
                cx,
                move |this, w, cx| this.start_typing(What::Seconds, range.clone(), w, cx),
            )
            .flex_none()
            .text_color(theme::dim())
            .into_any_element()
        }
    };
    let direction = match typing(What::Direction) {
        Some(input) => div().flex_1().child(input).into_any_element(),
        None => {
            let (now, from) = (line.direction.clone(), line.direction.clone());
            let text = written(
                "line-direction",
                &now,
                text::NO_DIRECTION,
                cx,
                move |this, w, cx| this.start_typing(What::Direction, from.clone(), w, cx),
            );
            text.min_w_0()
                .truncate()
                .when(!now.is_empty(), |d| d.text_color(theme::warn()))
                .into_any_element()
        }
    };
    // Long lines get smaller letters.
    let size = match line.text.chars().count() {
        0..=70 => 25.,
        71..=160 => 20.,
        _ => 16.,
    };
    let words = match &shell.wording {
        Some(w) => div()
            .h(px(110.))
            .child(Textarea::new(&w.input).h_full())
            .into_any_element(),
        None => div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(size))
            .line_height(relative(1.25))
            .when(line.text.is_empty(), |d| d.text_color(theme::dim()))
            .child(written(
                "line-text",
                &match line.text.as_str() {
                    "" => name_of(line),
                    text => text.to_owned(),
                },
                text::NO_TEXT,
                cx,
                Shell::write_text,
            ))
            .into_any_element(),
    };
    h_flex()
        .group("now")
        .w_full()
        .my_1()
        .py(px(16.))
        .pl(px(LEFT - 3.))
        .pr(px(24.))
        .gap_4()
        .bg(theme::card())
        .border_l_3()
        .border_color(colour)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .min_h(px(20.))
                        .gap_3()
                        .text_size(px(12.5))
                        .child(
                            div()
                                .flex_none()
                                .text_color(colour)
                                .child(line.track.clone()),
                        )
                        .child(direction)
                        .child(secs),
                )
                .child(words),
        )
        .child(button(s, cx))
        .into_any_element()
}

/// What goes on, and what is pressed to start it and to end it.
fn button(s: &Studio, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let flow = s.prefs.script;
    let refers = || {
        let of = s.project().zip(s.mark);
        flow.reference && of.is_some_and(|(p, m)| p.reference(m).is_some())
    };
    let ready = || {
        let dot = div().size(px(17.)).rounded_full().bg(theme::ink());
        disc().child(dot).into_any_element()
    };
    let reference = || {
        let word = div()
            .text_size(px(14.))
            .font_weight(FontWeight::BOLD)
            .text_color(theme::accent())
            .child(text::REF);
        ring(theme::accent(), 1.0).child(word).into_any_element()
    };
    let count = |number: u32, over: f32| {
        let word = div()
            .text_size(px(25.))
            .font_weight(FontWeight::BOLD)
            .child(number.to_string());
        ring(theme::red(), over).child(word).into_any_element()
    };
    let step = s.run.as_ref().map(|r| r.step);
    let face = match step {
        _ if s.recording() => {
            // As wide as the voice is loud: it is heard.
            let halo = 4.0 + 10.0 * s.level.clamp(0.0, 1.0).sqrt();
            let wide = BUTTON + 2.0 * halo;
            div()
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(-halo))
                        .top(px(-halo))
                        .size(px(wide))
                        .rounded_full()
                        .bg(theme::red().opacity(0.25)),
                )
                .child(disc().child(div().size(px(17.)).rounded(px(3.)).bg(theme::ink())))
                .into_any_element()
        }
        Some(Step::Reference) => reference(),
        Some(Step::Count) => {
            let (n, over) = s.run.as_ref().map_or((0, 0.0), |r| r.number());
            count(n, over)
        }
        // What comes is there already.
        Some(Step::Rest) if refers() => reference(),
        Some(Step::Rest) if flow.count > 0 => count(flow.count, 0.0),
        _ => ready(),
    };
    div()
        .id("script-record")
        .flex_none()
        .cursor_pointer()
        .hover(|d| d.opacity(0.9))
        .child(face)
        .on_click(cx.listener(|this, _, _, cx| this.record_script(cx)))
}

fn middle() -> Div {
    div()
        .size(px(BUTTON))
        .relative()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
}

fn disc() -> Div {
    middle().bg(theme::red())
}

/// A ring, of which so much is lit, from the top.
fn ring(colour: Hsla, over: f32) -> Div {
    let drawn = canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let r = f32::from(b.size.width) / 2.0 - 2.0;
            let mut arc = |part: f32, ink: Hsla| {
                let steps = (part * 96.0).ceil() as usize;
                let mut path = PathBuilder::stroke(px(3.5));
                for i in 0..=steps {
                    let turn = part * i as f32 / steps.max(1) as f32;
                    let (y, x) = (std::f32::consts::TAU * (turn - 0.25)).sin_cos();
                    let at = b.center() + point(px(x * r), px(y * r));
                    match i {
                        0 => path.move_to(at),
                        _ => path.line_to(at),
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            };
            arc(1.0, theme::line());
            if over > 0.0 {
                arc(over.min(1.0), colour);
            }
        },
    );
    middle().child(drawn.absolute().inset_0().size_full())
}

/// How it goes on, over the lines.
fn settings(shell: &Shell, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let suite = &shell.suite;
    let flow = shell.studio.read(cx).prefs.script;
    let set = |what| Command::ScriptOption { what };
    let switch = |id: &'static str, on: bool, make: fn(bool) -> ScriptOption| {
        let suite = suite.clone();
        Switch::new(id)
            .checked(on)
            .cursor_pointer()
            .on_click(move |on, _, cx| suite.press(Command::ScriptOption { what: make(*on) }, cx))
    };
    let one = |id: &'static str, all: Vec<(String, bool, Command)>| {
        let each = all.into_iter().enumerate().map(|(i, (name, on, command))| {
            let suite = suite.clone();
            div()
                .id((id, i))
                .px_2()
                .py(px(3.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(if on { theme::ink() } else { theme::dim() })
                .when(on, |d| d.bg(theme::line()))
                .when(!on, |d| d.hover(|d| d.text_color(theme::ink())))
                .child(name)
                .on_click(move |_, _, cx| suite.press(command.clone(), cx))
        });
        h_flex()
            .p(px(2.))
            .rounded(px(7.))
            .bg(theme::back())
            .children(each.collect::<Vec<_>>())
    };
    let row = |name: &'static str, by: AnyElement| {
        h_flex()
            .h(px(38.))
            .gap_6()
            .justify_between()
            .child(name)
            .child(by)
    };
    let counts = COUNTS.iter().map(|n| {
        let name = match n {
            0 => text::OFF.to_owned(),
            n => n.to_string(),
        };
        (name, flow.count == *n, set(ScriptOption::Count(*n)))
    });
    let stop = vec![
        (
            text::ON_SILENCE.to_owned(),
            flow.silence,
            set(ScriptOption::Silence(true)),
        ),
        (
            text::ON_KEY.to_owned(),
            !flow.silence,
            set(ScriptOption::Silence(false)),
        ),
    ];
    let then = vec![
        (
            text::NEXT_LINE.to_owned(),
            flow.next,
            set(ScriptOption::Next(true)),
        ),
        (
            text::WAIT.to_owned(),
            !flow.next,
            set(ScriptOption::Next(false)),
        ),
    ];
    let reference = switch("flow-reference", flow.reference, ScriptOption::Reference);
    let beep = switch("flow-beep", flow.beep, ScriptOption::Beep);
    let panel = v_flex()
        .absolute()
        .top_2()
        .right_2()
        .px_4()
        .py_1p5()
        .rounded(px(10.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::raised())
        .shadow_lg()
        .text_size(px(13.))
        .occlude()
        .child(row(text::REFERENCE_FIRST, reference.into_any_element()))
        .child(row(
            text::COUNTDOWN,
            one("flow-count", counts.collect()).into_any_element(),
        ))
        .child(row(text::BEEP, beep.into_any_element()))
        .child(row(
            text::STOP_RECORDING,
            one("flow-stop", stop).into_any_element(),
        ))
        .child(row(text::THEN, one("flow-then", then).into_any_element()))
        .child(row(text::SCRIPT, export(suite).into_any_element()));
    // Pressed beside it, it goes.
    div()
        .id("recorder-settings-around")
        .absolute()
        .top(px(BAR))
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| {
            this.lines.settings = false;
            cx.notify();
        }))
        .child(panel.id("recorder-settings-panel").on_click(|_, _, cx| {
            cx.stop_propagation();
        }))
}

fn export(suite: &Suite) -> impl IntoElement + use<> {
    let suite = suite.clone();
    press::button("script-export")
        .small()
        .label(text::EXPORT_SCRIPT)
        .on_click(
            move |_, _, cx| match suite.run(Command::ExportScript { to: None }, cx) {
                Ok(()) => {
                    let to = suite.studio.read(cx).written.clone();
                    to.iter().for_each(|to| cx.reveal_path(to));
                }
                Err(e) => suite.complain(&e, cx),
            },
        )
}
