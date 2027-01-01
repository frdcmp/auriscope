//! How much of its time the sound takes, over the bottom bar: of the mix, of what
//! is heard at once, and of each track; how late what is played is heard; and where
//! the sound broke.

use std::time::Instant;

use auriscope::audio::load::{Bin, Load};
use auriscope::project::MASTER;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, canvas, div, fill,
    prelude::FluentBuilder as _, px,
};

use crate::control::Command;
use crate::views::{self, flat, rect};
use crate::window::Shell;
use crate::{press, text, theme, track};

/// How much the graph shows, in seconds.
const SHOWN: f32 = 10.0;
/// The tracks and the dropouts that have a row.
const ROWS: usize = 6;
/// From here on it may break, and here it does.
const NEAR: f64 = 0.7;
const FULL: f64 = 1.0;

fn ink(load: f64, usual: Hsla) -> Hsla {
    match load {
        l if l >= FULL => theme::red(),
        l if l >= NEAR => theme::warn(),
        _ => usual,
    }
}

fn percent(load: f64) -> String {
    format!("{:.0}%", load * 100.0)
}

/// So much of it is taken, and the highest it was.
fn bar(now: f64, most: f64, colour: Hsla) -> impl IntoElement {
    let fine = |v: f64| gpui_kit::relative(v.clamp(0.0, 1.0) as f32);
    div()
        .relative()
        .flex_1()
        .h(px(8.))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(theme::raised())
        .child(div().h_full().w(fine(now)).bg(ink(now, colour)))
        .when(most > now, |d| {
            let line = div().absolute().top_0().bottom_0().w(px(2.));
            d.child(
                line.left(fine(most.min(0.995)))
                    .bg(ink(most, theme::soft())),
            )
        })
}

fn number(what: String) -> gpui_kit::Div {
    div()
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .child(what)
}

fn row(label: impl IntoElement, load: Option<(f64, f64)>, colour: Hsla) -> gpui_kit::Div {
    let (now, most) = load.unwrap_or_default();
    let says = load.map_or("–".into(), |l| percent(l.0));
    h_flex()
        .gap_2()
        .child(
            div()
                .w(px(96.))
                .flex_none()
                .truncate()
                .text_size(px(12.5))
                .child(label),
        )
        .child(bar(now, most, colour))
        .child(number(says).w(px(38.)).text_right())
}

fn heading(what: &'static str) -> gpui_kit::Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::dim())
        .child(what)
}

/// The last seconds: each way of the sound a line, and where it is too much.
fn graph(all: [(Vec<Bin>, Hsla); 2]) -> impl IntoElement {
    let now = Instant::now();
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (x, y, w, h) = flat(b);
            window.paint_quad(fill(b, theme::back()).corner_radii(px(4.0)));
            for part in [0.25, 0.5, 0.75] {
                let at = rect(x, y + h * part, w, 1.0);
                window.paint_quad(fill(at, theme::line()));
            }
            let wide = w / (SHOWN * 10.0);
            for (bins, colour) in &all {
                for bin in bins {
                    let back = now.saturating_duration_since(bin.when).as_secs_f32();
                    if back > SHOWN {
                        continue;
                    }
                    let left = (x + w - back / SHOWN * w - wide).max(x);
                    let high = |v: f64| (h * v.clamp(0.0, 1.0) as f32).max(1.0);
                    let (mean, most) = (high(bin.mean), high(bin.most));
                    let own = ink(bin.most, *colour);
                    let at = rect(left, y + h - most, wide, most);
                    window.paint_quad(fill(at, own.opacity(0.28)));
                    window.paint_quad(fill(rect(left, y + h - mean, wide, 2.0), own));
                }
            }
        },
    )
    .w_full()
    .h(px(72.))
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let s = shell.studio.read(cx);
    if !s.load_open {
        return None;
    }
    let project = s.project()?;
    let suite = &shell.suite;
    let small = |id: &'static str, label: &'static str, command: Command| {
        let suite = suite.clone();
        press::button(id)
            .ghost()
            .xsmall()
            .label(label)
            .on_click(move |_, _, cx| suite.press(command.clone(), cx))
    };
    let [mix, live] = s.loads();
    let both = |l: Option<&Load>| l.and_then(Load::now).map(|n| (n.mean, n.most));
    let bins = |l: Option<&Load>| l.map(Load::bins).unwrap_or_default();
    let (blue, green) = (theme::accent(), theme::good());

    let latency = match s.latency() {
        Some(parts) => v_flex()
            .child(
                h_flex()
                    .justify_between()
                    .text_size(px(12.5))
                    .child(text::LATENCY)
                    .child(number(format!("{:.1} ms", parts.iter().sum::<f64>()))),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::dim())
                    .child(text::latency_parts(parts)),
            ),
        None => v_flex()
            .text_size(px(12.))
            .text_color(theme::dim())
            .child(text::NOT_LIVE),
    };

    let heaviest = s.heaviest();
    let tracks = heaviest.iter().take(ROWS).map(|(name, load)| {
        let t = project.track(name).map(|t| &project.tracks[t]);
        let colour = match name == MASTER {
            true => theme::ink(),
            false => track::colour(t),
        };
        row(name.clone(), Some((*load, *load)), colour)
    });
    let tracks: Vec<_> = tracks.collect();

    let broke = s.dropouts.iter().enumerate().rev().take(ROWS);
    let broke = broke.map(|(i, d)| {
        let (suite, at) = (suite.clone(), d.at.max(0.0));
        let kind = if d.live {
            text::LOAD_LIVE
        } else {
            text::LOAD_PLAYBACK
        };
        h_flex()
            .id(("dropout", i))
            .px_1()
            .gap_2()
            .rounded(px(3.))
            .cursor_pointer()
            .hover(|d| d.bg(theme::hover()))
            .child(number(views::clock(at)).w(px(70.)))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(kind),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(12.))
                    .children(d.track.clone()),
            )
            .on_click(move |_, _, cx| suite.press(Command::Seek { at }, cx))
    });
    let broke: Vec<_> = broke.collect();
    let many = s.dropouts.len();

    let panel = v_flex()
        .id("performance")
        .occlude()
        .absolute()
        .right(px(16.))
        .bottom(px(80.))
        .w(px(340.))
        .p_3()
        .gap_2p5()
        .rounded(px(8.))
        .bg(theme::panel())
        .border_1()
        .border_color(theme::line())
        .shadow_lg()
        .child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text::PERFORMANCE),
                )
                .child(small(
                    "performance-shut",
                    "✕",
                    Command::LoadPanel { on: false },
                )),
        )
        .child(row(text::LOAD_PLAYBACK, both(mix), blue))
        .child(row(text::LOAD_LIVE, both(live), green))
        .child(graph([(bins(mix), blue), (bins(live), green)]))
        .child(latency)
        .child(heading(text::LOAD_TRACKS))
        .map(|v| match tracks.is_empty() {
            true => v.child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(text::LOAD_NOTHING),
            ),
            false => v.child(v_flex().gap_1().children(tracks)),
        })
        .child(
            h_flex()
                .justify_between()
                .child(
                    h_flex().gap_2().child(heading(text::DROPOUTS)).child(
                        number(match many {
                            0 => text::NO_DROPOUTS.into(),
                            n => n.to_string(),
                        })
                        .text_color(if many == 0 {
                            theme::dim()
                        } else {
                            theme::red()
                        }),
                    ),
                )
                .when(many > 0, |h| {
                    h.child(small("dropouts-clear", text::CLEAR, Command::ClearDropouts))
                }),
        )
        .when(many > 0, |v| v.child(v_flex().children(broke)));
    Some(panel.into_any_element())
}
