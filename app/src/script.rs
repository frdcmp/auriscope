//! The script in a window of its own: the line there is to say, in letters to
//! be read from the microphone and pressed to be written, what records it and goes
//! to the next, and the list of them all.

use auriscope::project::bare;
use auriscope::sheet;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, uniform_list,
};

use crate::control::{Command, Said};
use crate::floating::{bar, shutter};
use crate::stage::{What, act, lit, start_or_stop};
use crate::studio::Studio;
use crate::suite::Suite;
use crate::window::Shell;
use crate::{keys, press, text, theme, track, views};

const ROW: f32 = 46.0;

pub fn inside(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let suite = &shell.suite;
    let s = shell.studio.read(cx);
    let project = s.project()?;
    let name = s.name().unwrap_or_default();
    window.set_window_title(&name);
    let lines = s.lines();
    let of = lines.len();
    let kept = lines
        .iter()
        .filter(|i| project.clip_of(**i).is_some())
        .count();
    let part = kept as f32 / of.max(1) as f32;
    let shut = shutter(suite, Command::ScriptPanel { on: false });
    let trouble = s.trouble.clone().map(|t| (t, theme::warn()));
    let wrong = s.error.clone().map(|e| (e, theme::red()));
    let notes = trouble.into_iter().chain(wrong).map(|(t, ink)| {
        div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme::line())
            .text_size(px(12.))
            .text_color(ink)
            .child(t)
    });
    let notes: Vec<_> = notes.collect();
    let whose = whose(suite, s);
    // Said by the names under it, when they are there.
    let done = match whose {
        Some(_) => String::new(),
        None => format!("{kept}/{of}"),
    };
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
            .children(notes)
            .children(whose)
            .child(
                uniform_list("lines", of, move |range, _, cx| {
                    let lines = lines.get(range).unwrap_or_default();
                    let each = lines.iter().filter_map(|i| row(&studio, &to, *i, cx));
                    each.collect()
                })
                .track_scroll(&shell.list)
                .flex_1()
                .min_h_0(),
            )
            .into_any_element(),
    )
}

/// Whose lines to see, when there are more to choose from: with how many of each are
/// recorded.
fn whose(suite: &Suite, s: &Studio) -> Option<AnyElement> {
    let project = s.project()?;
    let count = |of: Option<&str>| {
        let here = |t: &str| of.is_none_or(|o| o.eq_ignore_ascii_case(t));
        let all = project.markers.iter().enumerate();
        let all = all.filter(|(_, m)| here(&m.track));
        all.fold((0, 0), |(kept, of), (i, _)| {
            (kept + usize::from(project.clip_of(i).is_some()), of + 1)
        })
    };
    let tracks = project.tracks.iter();
    let have: Vec<_> = tracks
        .map(|t| (t, count(Some(&t.name))))
        .filter(|(_, (_, of))| *of > 0)
        .collect();
    if have.len() < 2 {
        return None;
    }
    let now = s.whose_lines();
    let chip = |i: usize, name: &str, colour, (kept, of), on, track: Option<String>| {
        let suite = suite.clone();
        h_flex()
            .id(("whose", i))
            .h(px(24.))
            .px_2()
            .gap_1p5()
            .flex_none()
            .rounded(px(12.))
            .border_1()
            .cursor_pointer()
            .text_size(px(12.))
            .map(|d| match on {
                true => d
                    .border_color(colour)
                    .bg(gpui_kit::Hsla::opacity(&colour, 0.22)),
                false => d
                    .border_color(theme::line())
                    .hover(|d| d.bg(theme::raised())),
            })
            .child(div().size(px(7.)).rounded_full().bg(colour))
            .child(name.to_owned())
            .child(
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
            .on_click(move |_, _, cx| {
                let track = track.clone();
                suite.press(Command::ScriptOf { track }, cx);
            })
    };
    let all = chip(
        0,
        text::EVERYBODY,
        theme::soft(),
        count(None),
        now.is_none(),
        None,
    );
    let each = have.into_iter().enumerate().map(|(i, (t, of))| {
        let on = now.is_some_and(|n| n.eq_ignore_ascii_case(&t.name));
        let colour = track::colour(Some(t));
        chip(i + 1, &t.name, colour, of, on, Some(t.name.clone()))
    });
    let each: Vec<_> = each.collect();
    Some(
        h_flex()
            .id("whose-lines")
            .flex_none()
            .max_h(px(96.))
            .overflow_y_scroll()
            .flex_wrap()
            .gap_1p5()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(theme::line())
            .child(all)
            .children(each)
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
                .icon(Icon::new(IconName::Import).text_color(theme::soft()))
                .label(text::IMPORT)
                .tooltip(text::IMPORT_SCRIPT_HINT)
                .on_click(cx.listener(|this, _, _, cx| this.ask_sounds(None, cx))),
        )
        .child(
            press::button("script-export")
                .ghost()
                .small()
                .icon(Icon::new(IconName::FileOutput).text_color(theme::soft()))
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
        .px_3()
        .py_2()
        .gap_1()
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
            .min_h_0()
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
            .child(called(s, line, true).flex_1())
            .child(length)
            .children(
                line.reference
                    .as_ref()
                    .map(|r| div().flex_none().child(text::refers(r.secs))),
            ),
    )
    .child(
        v_flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .gap_1()
            .child(words)
            .child(
                div()
                    .min_h(px(24.))
                    .flex_none()
                    .text_size(px(14.))
                    .text_color(theme::warn())
                    .child(direction),
            ),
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
    let mut refers = s.references.iter();
    let heard = refers.any(|(m, c)| Some(*m) == s.mark && s.plays_alone(c.of));
    let refer = match heard {
        true => Command::Pause,
        false => Command::PlayClip {
            which: reference.clone(),
        },
    };
    let refer = act(suite, "line-reference", text::REF, "", refer)
        .small()
        .tooltip(keys::tip(text::PLAY_REFERENCE, "play_reference"));
    let refer = lit(refer, heard);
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
    let other = |id, icon, tip, number: usize| {
        faint(
            shell
                .key(id, icon, tip, false, Command::Take { number })
                .small(),
            (1..=takes).contains(&number),
        )
    };
    let side = || h_flex().flex_1().min_w_0().gap_1();
    let takes_or_time = side()
        .justify_end()
        .text_size(px(12.5))
        .when(recording, |h| {
            h.font_family(theme::MONO)
                .text_color(theme::red())
                .child(views::clock(s.live_secs()))
        })
        .when(!recording && takes > 1, |h| {
            h.child(other(
                "line-take-before",
                IconName::ChevronLeft,
                text::PREVIOUS_TAKE,
                take.wrapping_sub(1),
            ))
            .child(
                div()
                    .flex_none()
                    .text_color(theme::soft())
                    .child(format!("{take}/{takes}")),
            )
            .child(other(
                "line-take-after",
                IconName::ChevronRight,
                text::NEXT_TAKE,
                take + 1,
            ))
        });
    h_flex()
        .flex_none()
        .px_3()
        .py_2()
        .gap_2()
        .border_t_1()
        .border_b_1()
        .border_color(theme::line())
        .child(
            side().child(
                div()
                    .w(px(80.))
                    .h(px(13.))
                    .child(views::meter([s.level, s.level])),
            ),
        )
        .child(
            h_flex()
                .flex_none()
                .gap_2()
                .child(shell.key(
                    "line-before",
                    IconName::SkipBack,
                    keys::tip(text::PREVIOUS, "previous_marker"),
                    false,
                    line("previous"),
                ))
                .child(faint(refer, reference.is_some()))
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
        .child(takes_or_time)
}

/// Who says a line, when that is not known already, and the file it becomes.
fn called(s: &Studio, line: &auriscope::project::Marker, who: bool) -> gpui_kit::Div {
    let track = s
        .project()
        .and_then(|p| p.tracks.get(p.track(&line.track)?));
    h_flex()
        .min_w_0()
        .gap_1p5()
        .font_family(theme::MONO)
        .when(who, |h| {
            h.child(
                div()
                    .flex_none()
                    .text_color(track::colour(track))
                    .child(line.track.clone()),
            )
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(bare(&line.track, &line.file).to_owned()),
        )
}

fn dot(recorded: bool) -> impl IntoElement {
    let colour = recorded.then(theme::good);
    div()
        .size(px(9.))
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
        .items_center()
        .gap_3()
        .pl(px(10.))
        .pr_3()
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
                .child(div().truncate().text_size(px(13.)).child(line.text.clone()))
                .child(
                    called(s, line, s.whose_lines().is_none())
                        .text_size(px(11.))
                        .text_color(theme::dim()),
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
