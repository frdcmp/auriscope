//! The script in a window of its own: the line there is to say, in letters to
//! be read from the microphone and pressed to be written, what records it and goes
//! to the next, and the list of them all.

use auriscope::sheet;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, uniform_list,
};

use crate::control::{Command, Said};
use crate::floating::{bar, shutter};
use crate::stage::{What, start_or_stop};
use crate::studio::{Phase, Studio};
use crate::suite::Suite;
use crate::window::Shell;
use crate::{keys, press, text, theme, views};

const ROW: f32 = 46.0;

pub fn inside(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let suite = &shell.suite;
    let s = shell.studio.read(cx);
    let project = s.project()?;
    let name = s.name().unwrap_or_default();
    window.set_window_title(&name);
    let of = project.markers.len();
    let kept = (0..of).filter(|i| project.clip_of(*i).is_some()).count();
    let part = kept as f32 / of.max(1) as f32;
    let shut = shutter(suite, Command::ScriptPanel { on: false });
    let trouble = s.trouble.clone();
    let done = text::done(kept, of);
    let files = files(shell, cx);
    let words = says(shell, cx);
    let s = shell.studio.read(cx);
    let (studio, to) = (shell.studio.clone(), suite.clone());
    let progress = div()
        .h(px(3.))
        .flex_none()
        .bg(theme::raised())
        .child(div().h_full().bg(theme::good()).w(gpui_kit::relative(part)));
    Some(
        v_flex()
            .size_full()
            .child(bar(theme::ink(), name.into(), done.into(), files, shut))
            .child(progress)
            .child(words)
            .child(controls(shell, s))
            .children(trouble.map(|t| {
                div()
                    .px_4()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(theme::warn())
                    .child(t)
            }))
            .child(
                uniform_list("lines", of, move |range, _, cx| {
                    range.filter_map(|i| row(&studio, &to, i, cx)).collect()
                })
                .track_scroll(&shell.list)
                .flex_1()
                .min_h_0(),
            )
            .into_any_element(),
    )
}

/// The text of a line, while it is written.
pub struct Wording {
    /// The marker it is of.
    of: String,
    input: Entity<TextareaState>,
    _heard: Subscription,
}

/// The spreadsheets: one that comes, and one that goes.
fn files(shell: &Shell, cx: &Context<Shell>) -> impl IntoElement + use<> {
    let suite = shell.suite.clone();
    h_flex()
        .flex_none()
        .child(
            press::button("script-import")
                .ghost()
                .small()
                .label(text::IMPORT)
                .tooltip(text::IMPORT_SCRIPT_HINT)
                .on_click(cx.listener(|this, _, _, cx| this.ask_sounds(cx))),
        )
        .child(
            press::button("script-export")
                .ghost()
                .small()
                .label(text::EXPORT_SCRIPT)
                .tooltip(text::EXPORT_SCRIPT_HINT)
                .on_click(move |_, _, cx| {
                    match suite.run(Command::ExportScript { to: None }, cx) {
                        Ok(()) => {
                            let to = suite.studio.read(cx).written.clone();
                            to.iter().for_each(|to| cx.reveal_path(to));
                        }
                        Err(e) => suite.complain(&e, cx),
                    }
                }),
        )
}

impl Shell {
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
            this.focus.focus(window, cx);
            cx.notify();
        });
        self.wording = Some(Wording {
            of,
            input,
            _heard: heard,
        });
        cx.notify();
    }
}

/// Something of the line that is written by pressing it. Empty, it says what
/// goes there.
fn written(
    id: &'static str,
    now: &str,
    none: &'static str,
    cx: &Context<Shell>,
    write: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let empty = now.is_empty();
    div()
        .id(id)
        .rounded(px(4.))
        .cursor_text()
        .hover(|d| d.bg(theme::raised()))
        .when(empty, |d| d.text_color(theme::dim()).child(none))
        .when(!empty, |d| d.child(now.to_owned()))
        .on_click(cx.listener(move |this, _, window, cx| write(this, window, cx)))
}

/// What the chosen line says, and how to say it. Always as tall: what is under
/// it stays still from one line to the next.
fn says(shell: &Shell, cx: &Context<Shell>) -> AnyElement {
    let s = shell.studio.read(cx);
    let all = v_flex()
        .h(px(150.))
        .flex_none()
        .px_4()
        .py_3()
        .gap_1p5()
        .bg(theme::card());
    let Some(line) = s.marker() else {
        return all
            .justify_center()
            .text_color(theme::dim())
            .child(text::NO_LINE)
            .into_any_element();
    };
    let guess = sheet::guess_secs(&line.text);
    let length = text::length(line.min_secs, line.max_secs, guess);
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
    let length = match typing(What::Seconds) {
        Some(input) => div().w(px(90.)).child(input).into_any_element(),
        None => {
            let now = length.unwrap_or_default();
            written(
                "line-seconds",
                &now,
                text::NO_SECONDS,
                cx,
                move |this, w, cx| {
                    this.start_typing(What::Seconds, range.clone(), w, cx);
                },
            )
            .flex_none()
            .px_1()
            .into_any_element()
        }
    };
    // Long lines get smaller letters rather than more room.
    let size = match line.text.chars().count() {
        0..=60 => 21.,
        61..=180 => 16.,
        _ => 13.5,
    };
    let words = match &shell.wording {
        Some(w) => div()
            .flex_1()
            .min_h_0()
            .child(Textarea::new(&w.input).h_full())
            .into_any_element(),
        None => v_flex()
            .id("say")
            .flex_1()
            .min_h_0()
            .justify_center()
            .overflow_y_scroll()
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(size))
            .line_height(gpui_kit::relative(1.25))
            .child(written(
                "line-text",
                &line.text,
                text::NO_TEXT,
                cx,
                Shell::write_text,
            ))
            .into_any_element(),
    };
    let direction = match typing(What::Direction) {
        Some(input) => input.into_any_element(),
        None => {
            let now = line.direction.clone();
            let from = now.clone();
            written(
                "line-direction",
                &now,
                text::NO_DIRECTION,
                cx,
                move |this, w, cx| {
                    this.start_typing(What::Direction, from.clone(), w, cx);
                },
            )
            .truncate()
            .into_any_element()
        }
    };
    all.child(
        h_flex()
            .h(px(24.))
            .flex_none()
            .gap_3()
            .text_size(px(12.5))
            .text_color(theme::dim())
            .child(file_name(&line.file).text_color(theme::ink()))
            .child(length)
            .children(
                line.reference
                    .as_ref()
                    .map(|r| div().flex_none().child(text::refers(r.secs))),
            ),
    )
    .child(words)
    .child(
        div()
            .h(px(24.))
            .flex_none()
            .text_size(px(14.))
            .text_color(theme::warn())
            .child(direction),
    )
    .into_any_element()
}

/// From line to line, listening and recording.
fn controls(shell: &Shell, s: &Studio) -> impl IntoElement + use<> {
    let suite = &shell.suite;
    let recording = s.recording();
    let line = |which: &str| Command::Marker {
        which: which.into(),
    };
    let reference = s.project().zip(s.mark).and_then(|(p, m)| p.reference(m));

    let (has, playing) = (s.recorded().is_some(), s.is_playing());
    let clip = s.sheet().filter(|_| has);
    let takes = clip.map_or(0, |c| c.takes.len());
    let take = clip.and_then(|c| c.take).unwrap_or(0);
    let faint =
        |b: gpui_kit::component::button::Button, there: bool| b.when(!there, |b| b.opacity(0.35));
    let play = if playing {
        IconName::Pause
    } else {
        IconName::Play
    };
    let round = {
        let suite = suite.clone();
        let again = has && !recording;
        div()
            .id("line-record")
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
            .on_click(move |_, _, cx| {
                // Of a line that has one, another take.
                let command = match again {
                    true => Command::Record { again },
                    false => start_or_stop(recording),
                };
                suite.press(command, cx);
            })
    };
    let (note, colour) = match (&s.phase, &s.error, &s.said) {
        (Phase::Recording { .. }, _, _) => (views::clock(s.live_secs()), theme::red()),
        (_, Some(e), _) => (e.clone(), theme::red()),
        (_, _, Some((said, _))) => (said.clone(), theme::soft()),
        _ if takes > 0 => (text::take(take, takes), theme::dim()),
        _ => (String::new(), theme::dim()),
    };
    let other = |id, icon, tip, number: usize| {
        faint(
            shell
                .key(id, icon, tip, false, Command::Take { number })
                .small(),
            (1..=takes).contains(&number),
        )
    };
    v_flex()
        .flex_none()
        .px_4()
        .py_3()
        .gap_2()
        .border_t_1()
        .border_b_1()
        .border_color(theme::line())
        .child(
            h_flex()
                .justify_center()
                .gap_3()
                .child(shell.key(
                    "line-before",
                    IconName::SkipBack,
                    keys::tip(text::PREVIOUS, "previous_marker"),
                    false,
                    line("previous"),
                ))
                .child(faint(
                    shell.key(
                        "line-reference",
                        IconName::Ear,
                        keys::tip(text::PLAY_REFERENCE, "play_reference"),
                        false,
                        Command::PlayClip {
                            which: reference.clone(),
                        },
                    ),
                    reference.is_some(),
                ))
                .child(round)
                .child(faint(
                    shell.key(
                        "line-play",
                        play,
                        keys::tip(text::PLAY_CLIP, "play_clip"),
                        false,
                        match playing {
                            true => Command::Pause,
                            false => Command::PlayClip { which: None },
                        },
                    ),
                    has || playing,
                ))
                .child(shell.key(
                    "line-after",
                    IconName::SkipForward,
                    keys::tip(text::NEXT, "next_marker"),
                    false,
                    line("next"),
                )),
        )
        .child(
            h_flex()
                .h(px(24.))
                .gap_2()
                .child(
                    div()
                        .w(px(90.))
                        .h(px(13.))
                        .flex_none()
                        .child(views::meter([s.level, s.level])),
                )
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
                    h.child(other(
                        "line-take-before",
                        IconName::ChevronLeft,
                        text::PREVIOUS_TAKE,
                        take.wrapping_sub(1),
                    ))
                    .child(other(
                        "line-take-after",
                        IconName::ChevronRight,
                        text::NEXT_TAKE,
                        take + 1,
                    ))
                }),
        )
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

fn dot(recorded: bool) -> impl IntoElement {
    let colour = recorded.then(theme::good);
    div()
        .size(px(9.))
        .mt(px(5.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(colour.unwrap_or(theme::dim()))
        .when_some(colour, |d, c| d.bg(c))
}

fn row(studio: &Entity<Studio>, suite: &Suite, i: usize, cx: &App) -> Option<AnyElement> {
    let s = studio.read(cx);
    let project = s.project()?;
    let line = project.markers.get(i)?;
    let on = Some(i) == s.mark;
    let of = project.clip_of(i);
    let clip = s.clips.iter().find(|c| Some(c.of) == of);
    let long = clip.map(|c| format!("{:.1} s", c.end() - c.start()));
    let (suite, which) = (suite.clone(), project.called(i));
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
        .child(dot(clip.is_some()))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(file_name(&line.file).text_size(px(13.)))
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
}
