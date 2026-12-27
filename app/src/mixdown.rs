//! The window over the Studio that says what to export, and how. On the left the
//! grid: the channels, and the markers or the stretch; on the right the files.
//! Every choice is a word of [`auriscope::export::Export`], the same an agent writes.

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use auriscope::audio::{Bits, Format, Quality};
use auriscope::export::{Channels, Planned, Range, twice};
use auriscope::project::MASTER;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, div, px, relative, uniform_list,
};

use crate::control::{Command, ExportState};
use crate::rack::Knob;
use crate::side::{choice, heading, mono, slid};
use crate::stage::What as Typed;
use crate::studio::Studio;
use crate::suite::Suite;
use crate::window::{Held, Shell};
use crate::{text, theme, track, views};

const LUFS: (f64, f64) = (-36.0, -6.0);
const PEAK: (f64, f64) = (-12.0, 0.0);
/// A marker's row, and how many are seen at once.
const ROW: f32 = 25.0;
const ROWS: usize = 9;
/// With more channels than these the grid is told in numbers.
const COLUMNS: usize = 8;
/// The files whose names are shown ahead.
const AHEAD: usize = 4;

/// The word for a bar that was slid to a place from 0 to 1.
pub fn slid_to(word: &'static str, place: f64) -> String {
    let value = knob(word, 0.0).at(place);
    format!("{word}={:.1}", (value * 2.0).round() / 2.0)
}

fn knob(word: &'static str, value: f32) -> Knob {
    let (label, (min, max), unit) = match word {
        "lufs" => (text::LOUDNESS_TO, LUFS, "LUFS"),
        _ => (text::PEAK_TO, PEAK, "dBTP"),
    };
    Knob {
        key: word.into(),
        label: label.into(),
        min,
        max,
        value: value.into(),
        unit,
    }
}

fn set(word: impl Into<String>) -> Command {
    Command::ExportOptions {
        words: vec![word.into()],
    }
}

/// A row: what it is, and the choices.
fn row(name: &'static str, of: impl IntoIterator<Item = AnyElement>) -> gpui_kit::Div {
    h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(96.))
                .flex_none()
                .pt(px(4.))
                .text_size(px(13.))
                .text_color(theme::dim())
                .child(name),
        )
        .child(h_flex().flex_1().flex_wrap().gap_1p5().children(of))
}

fn pick(suite: &Suite, label: impl Into<SharedString>, on: bool, word: String) -> AnyElement {
    choice(suite, format!("export {word}"), label, on, set(word)).into_any_element()
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let s = shell.studio.read(cx);
    if !s.export_open {
        return None;
    }
    let state = s.export_state();
    let running = state.as_ref().is_some_and(|e| e.running);
    let name = s.name().unwrap_or_default();
    let files = s.project().map(|p| p.export.files(p, &name));
    let files = files.unwrap_or_default();
    let again = twice(&files).map(text::twice);
    let ready = !files.is_empty() && again.is_none();
    let folder = s.export_folder().unwrap_or_default();
    let to = folder.clone();
    let shut = Command::ExportPanel { on: false };
    let suite = shell.suite.clone();
    let press = |command: Command| {
        let suite = shell.suite.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            suite.press(command.clone(), cx);
        }
    };
    let head = h_flex()
        .justify_between()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::EXPORT_TITLE),
        )
        .child(choice(&suite, "export-shut", "✕", false, shut).ghost());
    let foot = h_flex()
        .gap_2()
        .child(
            div()
                .flex_1()
                .text_size(px(13.))
                .text_color(match again {
                    Some(_) => theme::warn(),
                    None => theme::soft(),
                })
                .child(again.unwrap_or_else(|| text::files(files.len()))),
        )
        .when(folder.is_dir(), |h| {
            let folder = folder.clone();
            h.child(
                Button::new("export-show")
                    .ghost()
                    .label(text::SHOW_FOLDER)
                    .on_click(move |_, _, cx| cx.reveal_path(&folder)),
            )
        })
        .child(match running {
            true => Button::new("export-stop")
                .label(text::STOP)
                .on_click(press(Command::StopExport)),
            false => Button::new("export-go")
                .primary()
                .label(text::EXPORT_GO)
                .when(!ready, |b| b.opacity(0.4))
                .on_click(press(Command::Export { words: Vec::new() })),
        });
    let left = grid(shell.studio.read(cx), &suite, &files);
    let options = options(shell, &files, cx);
    let card = v_flex()
        .id("export")
        // Pressing on it is not pressing beside it.
        .occlude()
        .w(px(1000.))
        .max_w(relative(0.96))
        .max_h(relative(0.94))
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(head)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .gap_5()
                .child(
                    div()
                        .id("export-grid")
                        .w(px(330.))
                        .max_h_full()
                        .flex_none()
                        .overflow_y_scroll()
                        .child(left),
                )
                .child(
                    div()
                        .id("export-options")
                        .flex_1()
                        .min_w_0()
                        .max_h_full()
                        .overflow_y_scroll()
                        .child(options)
                        .children(state.map(|e| result(e, &to))),
                ),
        )
        .child(foot);
    let over = div()
        .id("export-over")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::back().opacity(0.7))
        .on_click(press(Command::ExportPanel { on: false }))
        .child(card);
    Some(over.into_any_element())
}

/// A box to tick.
fn tick(on: bool) -> gpui_kit::Div {
    let edge = if on { theme::accent() } else { theme::dim() };
    div()
        .size(px(15.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(edge)
        .text_size(px(11.))
        .text_color(theme::on_accent())
        .when(on, |d| d.bg(theme::accent()).child("✓"))
}

/// A row that is ticked by pressing it anywhere.
fn ticked(id: impl Into<SharedString>, on: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    h_flex()
        .id(id.into())
        .h(px(ROW))
        .w_full()
        .flex_none()
        .px_2()
        .gap_2()
        .cursor_pointer()
        .hover(|d| d.bg(theme::raised()))
        .child(tick(on))
}

/// The names that are chosen when one is pressed.
fn turned(all: &[(String, bool)], at: usize) -> String {
    let on = |(i, (_, on)): &(usize, &(String, bool))| *on != (*i == at);
    let names = all.iter().enumerate().filter(on).map(|(_, (n, _))| &**n);
    names.collect::<Vec<_>>().join(",")
}

fn boxed() -> gpui_kit::Div {
    v_flex()
        .py_1()
        .rounded(px(6.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::back())
}

/// The channels over the markers, or the stretch.
fn grid(s: &Studio, suite: &Suite, files: &[Planned]) -> gpui_kit::Div {
    let Some(project) = s.project() else {
        return v_flex();
    };
    let e = &project.export;
    let title = |name, all: bool, word: &'static str, every: &str| {
        let label = if all { text::NONE } else { text::ALL };
        let to = format!("{word}={}", if all { "" } else { every });
        h_flex()
            .justify_between()
            .h(px(26.))
            .child(heading(name))
            .child(choice(suite, format!("export-every-{word}"), label, false, set(to)).ghost())
    };

    // The channels.
    let named = std::iter::once(MASTER).chain(project.tracks.iter().map(|t| &*t.name));
    let channels: Rc<Vec<_>> = Rc::new(named.map(|n| (n.to_owned(), e.has(n))).collect());
    let colour = |name: &str| match project.track(name) {
        Some(t) => track::colour(project.tracks.get(t)),
        None if name == MASTER => theme::ink(),
        // The tracks that go in one file.
        None => theme::warn(),
    };
    let rows = channels.iter().enumerate().map(|(i, (name, on))| {
        let (suite, all) = (suite.clone(), channels.clone());
        let t = project.track(name).map(|t| &project.tracks[t]);
        let note = match t {
            None => Some(text::MASTER_IS),
            Some(t) => t.mute.then_some(text::IS_MUTED),
        };
        ticked(format!("export-channel-{i}"), *on)
            .child(div().w(px(4.)).h(px(14.)).rounded(px(2.)).bg(colour(name)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .child(name.clone()),
            )
            .children(note.map(|n| {
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(n)
            }))
            .on_click(move |_, _, cx| {
                suite.press(set(format!("tracks={}", turned(&all, i))), cx);
            })
    });
    let every = channels.iter().all(|c| c.1);
    let names: Vec<_> = channels.iter().map(|c| &*c.0).collect();
    let many = channels[1..].iter().filter(|c| c.1).count() > 1;
    let list = boxed()
        .id("export-channels")
        .max_h(px(ROW * 7.5))
        .overflow_y_scroll()
        .children(rows);
    let apart = [(false, text::APART, "off"), (true, text::TOGETHER, "on")]
        .map(|(is, label, word)| pick(suite, label, e.together == is, format!("together={word}")));

    // What of them.
    let near =
        |(x, y): (f64, f64), (a, b): (f64, f64)| (x - a).abs() < 1e-3 && (y - b).abs() < 1e-3;
    let span = match e.range {
        Range::Span(a, b) => Some((a, b)),
        _ => None,
    };
    let clock = |(a, b)| format!("{} – {}", views::clock(a), views::clock(b));
    let stretch = s.selection.or(span).map(|(a, b)| {
        let on = span.is_some_and(|is| near(is, (a, b)));
        pick(suite, clock((a, b)), on, format!("range={a:.3}-{b:.3}"))
    });
    let ranges = [
        (Range::Markers, text::MARKERS, "markers"),
        (Range::Project, text::WHOLE_PROJECT, "project"),
    ]
    .map(|(is, label, word)| pick(suite, label, e.range == is, format!("range={word}")));
    let ranges = ranges.into_iter().chain(stretch);

    v_flex()
        .gap_2()
        .child(title(text::CHANNELS_OF, every, "tracks", &names.join(",")))
        .child(list)
        .when(many, |v| v.child(h_flex().gap_1p5().children(apart)))
        .child(div().pt_2().child(heading(text::EXPORT_RANGE)))
        .child(h_flex().flex_wrap().gap_1p5().children(ranges))
        .when(e.range == Range::Markers, |v| {
            let all = (0..project.markers.len()).all(|m| e.has_marker(project, m));
            v.child(title(
                text::MARKERS,
                all && !project.markers.is_empty(),
                "markers",
                "all",
            ))
            .children(markers(s, suite, files, &colour))
            .children(quick(s, suite))
        })
}

/// Each marker, and of which channels it will be a file.
fn markers(
    s: &Studio,
    suite: &Suite,
    files: &[Planned],
    colour: &impl Fn(&str) -> Hsla,
) -> Option<AnyElement> {
    let project = s.project()?;
    let e = &project.export;
    let all = project.markers.iter().enumerate();
    let all: Rc<Vec<_>> = Rc::new(
        all.map(|(i, m)| (m.file.clone(), e.has_marker(project, i)))
            .collect(),
    );
    let channels = e.channels(project);
    let colours: Vec<_> = channels.iter().map(|c| colour(&c.name)).collect();
    let column = |f: &Planned| channels.iter().position(|c| c.name == f.channel.name);
    let made: HashSet<_> = files
        .iter()
        .filter_map(|f| Some((f.marker?, column(f)?)))
        .collect();
    let (suite, of) = (suite.clone(), all.len());
    if of == 0 {
        return None;
    }
    let list = uniform_list("export-markers", of, move |range, _, _| {
        range
            .map(|i| {
                let (name, on) = &all[i];
                let (suite, all) = (suite.clone(), all.clone());
                let there = |k: &usize| made.contains(&(i, *k));
                let cells = match colours.len() {
                    n if n > COLUMNS => {
                        let some = (0..n).filter(there).count();
                        mono(format!("{some}/{n}")).text_color(theme::soft())
                    }
                    _ => h_flex()
                        .gap_1()
                        .children(colours.iter().enumerate().map(|(k, c)| {
                            div().size(px(11.)).rounded(px(2.)).border_1().map(|d| {
                                match there(&k) {
                                    true => d.bg(*c).border_color(*c),
                                    false => d.border_color(theme::hover()),
                                }
                            })
                        })),
                };
                ticked(format!("export-marker-{i}"), *on)
                    .child(mono(name.clone()).flex_1().min_w_0().truncate())
                    .child(cells.flex_none())
                    .on_click(move |_, _, cx| {
                        suite.press(set(format!("markers={}", turned(&all, i))), cx);
                    })
            })
            .collect::<Vec<_>>()
    });
    let high = ROW * of.min(ROWS) as f32 + if of > ROWS { ROW / 2. } else { 0. };
    Some(boxed().child(list.h(px(high))).into_any_element())
}

/// The marker that is chosen in the Studio, or those in the selection.
fn quick(s: &Studio, suite: &Suite) -> Option<AnyElement> {
    let project = s.project()?;
    let one = s.marker().map(|m| (text::only(m.id()), m.file.clone()));
    let selected = s.selection.map(|(a, b)| {
        let on = project.markers.iter().filter(|m| m.start < b && m.end > a);
        on.map(|m| &*m.file).collect::<Vec<_>>().join(",")
    });
    let selected = selected.filter(|n| !n.is_empty());
    let selected = selected.map(|n| (text::IN_SELECTION.to_owned(), n));
    let each: Vec<_> = one.into_iter().chain(selected).collect();
    if each.is_empty() {
        return None;
    }
    let each = each.into_iter().enumerate().map(|(i, (label, names))| {
        let command = set(format!("markers={names}"));
        choice(suite, format!("export-quick-{i}"), label, false, command)
    });
    Some(
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(each)
            .into_any_element(),
    )
}

fn options(shell: &Shell, files: &[Planned], cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let suite = &shell.suite;
    let (lufs, peak) = {
        let s = shell.studio.read(cx);
        let e = s.project().map(|p| &p.export);
        (e.and_then(|e| e.lufs), e.and_then(|e| e.peak))
    };
    let bars: Vec<_> = [("lufs", lufs), ("peak", lufs.and(peak).or(peak))]
        .into_iter()
        .filter_map(|(word, v)| Some((word, v?)))
        .map(|(word, v)| slid(&knob(word, v), Held::Export(word), cx).into_any_element())
        .collect();
    let s = shell.studio.read(cx);
    let Some(project) = s.project() else {
        return v_flex();
    };
    let e = &project.export;
    let on_off = |word: &str, is: bool| {
        [(true, text::ON, "on"), (false, text::OFF, "off")]
            .map(|(on, label, value)| pick(suite, label, is == on, format!("{word}={value}")))
    };
    let clips = e.range == Range::Markers;
    let by_name = pick(
        suite,
        text::BY_NAME,
        e.format.is_none(),
        "format=name".into(),
    );
    let formats = Format::ALL.map(|f| {
        let on = e.format == Some(f) || (!clips && e.format.is_none() && f == Format::Wav);
        let label = f.ending().to_uppercase();
        pick(suite, label, on, format!("format={}", f.ending()))
    });
    let formats: Vec<_> = clips
        .then_some(by_name)
        .into_iter()
        .chain(formats)
        .collect();
    // Which formats there will be: what does nothing is not asked.
    let will: Vec<Format> = match (e.format, clips) {
        (Some(f), _) => vec![f],
        (None, false) => vec![Format::Wav],
        (None, true) => {
            let of = files.iter().filter_map(|f| f.marker);
            of.map(|m| project.markers[m].format()).collect()
        }
    };
    let exact = will.iter().any(|f| matches!(f, Format::Wav | Format::Flac));
    let lossy = will.iter().any(|f| matches!(f, Format::Mp3 | Format::Ogg));
    let bits = [
        (Bits::B16, "16 bit", "16"),
        (Bits::B24, "24 bit", "24"),
        (Bits::F32, "32 bit float", "32f"),
    ]
    .map(|(is, label, word)| pick(suite, label, e.bits == is, format!("bits={word}")));
    let quality = [
        (Quality::Best, text::BEST, "best"),
        (Quality::Good, text::GOOD, "good"),
        (Quality::Small, text::SMALL, "small"),
    ]
    .map(|(is, label, word)| pick(suite, label, e.quality == is, format!("quality={word}")));
    let own = pick(
        suite,
        text::project_rate(project.sample_rate),
        e.rate.is_none(),
        "rate=project".into(),
    );
    let rates = auriscope::export::RATES
        .into_iter()
        .filter(|r| *r != project.sample_rate || e.rate == Some(*r))
        .map(|r| pick(suite, r.to_string(), e.rate == Some(r), format!("rate={r}")));
    let channels = [
        (Channels::Same, text::AS_IS, "same"),
        (Channels::Mono, "Mono", "mono"),
        (Channels::Stereo, "Stereo", "stereo"),
    ]
    .map(|(is, label, word)| pick(suite, label, e.channels == is, format!("channels={word}")));

    let level = |label, on: bool, words: [&str; 2]| {
        let command = Command::ExportOptions {
            words: words.map(Into::into).into(),
        };
        let id = format!("export-level-{}", words.join(" "));
        choice(suite, id, label, on, command).into_any_element()
    };
    let loudness = [
        level(
            text::AS_IS,
            lufs.is_none() && peak.is_none(),
            ["lufs=off", "peak=off"],
        ),
        level(text::TO_LUFS, lufs.is_some(), ["lufs=-16", "peak=-1"]),
        level(
            text::TO_PEAK,
            lufs.is_none() && peak.is_some(),
            ["lufs=off", "peak=-1"],
        ),
    ];

    let name = shell.typed(Typed::ExportName, e.pattern(project), cx);
    let mut ahead: Vec<_> = files.iter().take(AHEAD).map(|f| f.name.clone()).collect();
    if files.len() > AHEAD {
        ahead.push(text::and_more(files.len() - AHEAD));
    }
    let ahead = v_flex().w_full().pt(px(4.)).children(
        ahead
            .into_iter()
            .map(|n| mono(n).truncate().text_color(theme::soft())),
    );
    let folder = s.export_folder().unwrap_or_default();
    let folder = row(
        text::FOLDER,
        [
            mono(folder.display().to_string())
                .max_w(px(390.))
                .truncate()
                .pt(px(4.))
                .into_any_element(),
            Button::new("export-folder")
                .small()
                .label(text::CHOOSE)
                .on_click(cx.listener(|this, _, _, cx| this.ask_folder(cx)))
                .into_any_element(),
        ],
    );
    v_flex()
        .gap_2p5()
        .child(row(text::NAME, [name]))
        .child(
            div()
                .pl(px(108.))
                .text_size(px(12.))
                .text_color(theme::dim())
                .child(text::NAME_HINT),
        )
        .child(folder)
        .children((!files.is_empty()).then(|| row(text::FILES, [ahead.into_any_element()])))
        .child(line())
        .child(row(text::FORMAT, formats))
        .when(exact, |v| v.child(row(text::BIT_DEPTH, bits)))
        .when(lossy, |v| v.child(row(text::QUALITY, quality)))
        .child(row(text::SAMPLE_RATE, std::iter::once(own).chain(rates)))
        .child(row(text::CHANNELS, channels))
        .child(line())
        .child(row(text::LEVEL, loudness))
        .children((!bars.is_empty()).then(|| {
            h_flex()
                .gap_5()
                .pl(px(108.))
                .children(bars.into_iter().map(|b| div().w(px(230.)).child(b)))
        }))
        .child(row(text::EFFECTS, on_off("effects", e.effects)))
        .child(row(text::FADERS, on_off("faders", e.faders)))
        .when(e.channels(project).iter().any(|c| c.mixed), |v| {
            v.child(row(MASTER, on_off("master", e.master)))
        })
        .child(row(text::TAILS, on_off("tail", e.tail)))
}

fn line() -> impl IntoElement {
    div().h(px(1.)).my_1().bg(theme::line())
}

/// How far it is, and what was made.
fn result(e: ExportState, folder: &Path) -> impl IntoElement + use<> {
    let part = e.done as f32 / e.of.max(1) as f32;
    let files = e.files.into_iter().map(|f| {
        let name = f.file.strip_prefix(folder).unwrap_or(&f.file);
        let name = name.display().to_string();
        let lufs = f.lufs.map_or("—".into(), |l| format!("{l:.1} LUFS"));
        let numbers = format!("{:.1} s   {lufs}   {:.1} dBTP", f.secs, f.true_peak_dbtp);
        v_flex()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(mono(name).min_w_0().truncate())
                    .child(
                        mono(numbers.replace('-', "−"))
                            .flex_none()
                            .text_color(theme::soft()),
                    ),
            )
            .children(
                f.note
                    .map(|n| div().text_size(px(12.)).text_color(theme::warn()).child(n)),
            )
    });
    v_flex()
        .mt_4()
        .p_3()
        .gap_1p5()
        .rounded(px(8.))
        .bg(theme::card())
        .when(e.running, |v| {
            v.child(
                div().h(px(6.)).rounded(px(3.)).bg(theme::raised()).child(
                    div()
                        .h_full()
                        .rounded(px(3.))
                        .bg(theme::accent())
                        .w(relative(part)),
                ),
            )
            .child(mono(text::done(e.done, e.of)))
        })
        .children(
            e.error
                .map(|e| div().text_size(px(13.)).text_color(theme::red()).child(e)),
        )
        .children(files)
}
