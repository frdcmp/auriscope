//! The script in a window of its own: the line there is to say, in letters to
//! be read from the microphone, what records it and goes to the next, and the
//! list of them all.

use auriscope::sheet;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    uniform_list,
};

use crate::control::Command;
use crate::floating::{bar, shutter};
use crate::stage::start_or_stop;
use crate::studio::{Phase, Studio};
use crate::suite::Suite;
use crate::window::Shell;
use crate::{keys, text, theme, views};

const ROW: f32 = 46.0;

pub fn inside(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let suite = &shell.suite;
    let s = shell.studio.read(cx);
    let project = s.project()?;
    let name = project.script_track();
    window.set_window_title(&name);
    let of = project.markers.len();
    let kept = (0..of).filter(|i| project.clip_of(*i).is_some()).count();
    let part = kept as f32 / of.max(1) as f32;
    let shut = shutter(suite, Command::ScriptPanel { on: false });
    let trouble = s.trouble.clone();
    let done = text::done(kept, of);
    let (studio, to) = (shell.studio.clone(), suite.clone());
    let progress = div()
        .h(px(3.))
        .flex_none()
        .bg(theme::raised())
        .child(div().h_full().bg(theme::good()).w(gpui_kit::relative(part)));
    Some(
        v_flex()
            .size_full()
            .child(bar(theme::ink(), name.into(), done.into(), div(), shut))
            .child(progress)
            .child(says(s))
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

/// What the chosen line says, and how to say it. Always as tall: what is under
/// it stays still from one line to the next.
fn says(s: &Studio) -> AnyElement {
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
    // Long lines get smaller letters rather than more room.
    let size = match line.text.chars().count() {
        0..=60 => 21.,
        61..=180 => 16.,
        _ => 13.5,
    };
    all.child(
        h_flex()
            .gap_3()
            .text_size(px(12.5))
            .text_color(theme::dim())
            .child(file_name(&line.file).text_color(theme::ink()))
            .children(length.map(|l| div().flex_none().child(l)))
            .children(
                line.reference
                    .as_ref()
                    .map(|r| div().flex_none().child(text::refers(r.secs))),
            ),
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
        div()
            .h(px(20.))
            .flex_none()
            .truncate()
            .text_size(px(14.))
            .text_color(theme::warn())
            .child(line.direction.clone()),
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
