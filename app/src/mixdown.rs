//! The window over the Studio that says what to export, and how. Every choice
//! is a word of [`Export`], the same an agent writes.

use auriscope::audio::{Bits, Format, Quality};
use auriscope::export::{Channels, Export, What};
use auriscope::project::MASTER;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, div, px, relative,
};

use crate::control::{Command, ExportState};
use crate::rack::Knob;
use crate::side::{choice, mono, slid};
use crate::stage::What as Typed;
use crate::studio::Studio;
use crate::suite::Suite;
use crate::window::{Held, Shell};
use crate::{text, theme, views};

const LUFS: (f64, f64) = (-36.0, -6.0);
const PEAK: (f64, f64) = (-12.0, 0.0);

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
    let count = s.project().map_or(0, |p| p.export.count(p));
    let folder = s.export_folder().unwrap_or_default();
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
                .text_color(theme::soft())
                .child(text::files(count)),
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
                .when(count == 0, |b| b.opacity(0.4))
                .on_click(press(Command::Export { words: Vec::new() })),
        });
    let options = options(shell, cx);
    let card = v_flex()
        .id("export")
        // Pressing on it is not pressing beside it.
        .occlude()
        .w(px(680.))
        .max_h(relative(0.92))
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(head)
        .child(
            div()
                .id("export-options")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(options)
                .children(state.map(result)),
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

/// Which tracks: each is pressed in or out.
fn tracks(s: &Studio, e: &Export, suite: &Suite) -> Option<AnyElement> {
    let project = s.project()?;
    let all = pick(
        suite,
        text::NOT_MUTED,
        e.tracks.is_empty(),
        "tracks=all".into(),
    );
    let there = e.tracks(project);
    let each = project.tracks.iter().enumerate().map(|(i, t)| {
        let on = there.contains(&i);
        let others = there.iter().copied().filter(|o| *o != i);
        let mut names: Vec<usize> = others.chain((!on).then_some(i)).collect();
        names.sort_unstable();
        let names: Vec<_> = names.iter().map(|i| &*project.tracks[*i].name).collect();
        let command = set(format!("tracks={}", names.join(",")));
        let id = format!("export-track-{i}");
        choice(suite, id, t.name.clone(), on, command)
            // None at all is no choice.
            .disabled(names.is_empty())
            .into_any_element()
    });
    Some(row(text::TRACKS, std::iter::once(all).chain(each)).into_any_element())
}

fn markers(s: &Studio, e: &Export, suite: &Suite) -> Option<AnyElement> {
    let project = s.project()?;
    let all = pick(suite, text::ALL, e.markers.is_empty(), "markers=all".into());
    let some = |label: String, names: Vec<String>| {
        let word = format!("markers={}", names.join(","));
        pick(suite, label, e.markers == names, word)
    };
    let one = s
        .marker()
        .map(|m| (text::only(m.id()), vec![m.file.clone()]));
    let selected = s.selection.map(|(a, b)| {
        let on = project.markers.iter().filter(|m| m.start < b && m.end > a);
        on.map(|m| m.file.clone()).collect::<Vec<_>>()
    });
    let selected = selected.filter(|n| !n.is_empty());
    let selected = selected.map(|n| (text::IN_SELECTION.to_owned(), n));
    let mut choices: Vec<_> = one.into_iter().chain(selected).collect();
    // Others were asked for by their names.
    if !e.markers.is_empty() && choices.iter().all(|c| c.1 != e.markers) {
        choices.push((e.markers.join(", "), e.markers.clone()));
    }
    let choices = choices.into_iter().map(|(label, names)| some(label, names));
    Some(row(text::MARKERS, std::iter::once(all).chain(choices)).into_any_element())
}

fn options(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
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
    let clips = e.what == What::Markers;
    let what = [
        (What::Markers, text::EACH_MARKER, "markers"),
        (What::Tracks, text::EACH_TRACK, "tracks"),
        (What::Mix, text::MIX, "mix"),
    ]
    .map(|(is, label, word)| pick(suite, label, e.what == is, word.into()));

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
        (None, true) => e
            .markers(project)
            .iter()
            .map(|i| project.markers[*i].format())
            .collect(),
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

    let range = (!clips).then(|| {
        let all = pick(suite, text::ALL, e.range.is_none(), "range=all".into());
        let chosen = s.selection.or(e.range).map(|(a, b)| {
            let label = format!("{} – {}", views::clock(a), views::clock(b));
            let near = |(x, y): (f64, f64)| (x - a).abs() < 1e-3 && (y - b).abs() < 1e-3;
            let on = e.range.is_some_and(near);
            pick(suite, label, on, format!("range={a:.3}-{b:.3}"))
        });
        row(text::STRETCH, std::iter::once(all).chain(chosen))
    });
    let named = (!clips).then(|| {
        let name = match e.name.as_str() {
            "" => s.name().unwrap_or_default(),
            own => own.to_owned(),
        };
        row(text::NAME, [shell.typed(Typed::ExportName, name, cx)])
    });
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
        .child(row(text::WHAT, what))
        .children(tracks(s, e, suite))
        .children(clips.then(|| markers(s, e, suite)).flatten())
        .when(clips && s.has_script(), |v| {
            let kept = [
                (true, text::ONLY_KEPT, "on"),
                (false, text::ALL_LINES, "off"),
            ]
            .map(|(on, label, v)| pick(suite, label, e.kept == on, format!("kept={v}")));
            v.child(row(text::LINES, kept))
        })
        .children(range)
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
        .when(e.what != What::Tracks, |v| {
            v.child(row(MASTER, on_off("master", e.master)))
        })
        .child(row(text::TAILS, on_off("tail", e.tail)))
        .child(line())
        .children(named)
        .child(folder)
}

fn line() -> impl IntoElement {
    div().h(px(1.)).my_1().bg(theme::line())
}

/// How far it is, and what was made.
fn result(e: ExportState) -> impl IntoElement {
    let part = e.done as f32 / e.of.max(1) as f32;
    let files = e.files.into_iter().map(|f| {
        let name = f.file.file_name().unwrap_or_default().to_string_lossy();
        let lufs = f.lufs.map_or("—".into(), |l| format!("{l:.1} LUFS"));
        let numbers = format!("{:.1} s   {lufs}   {:.1} dBTP", f.secs, f.true_peak_dbtp);
        v_flex()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(mono(name.into_owned()).min_w_0().truncate())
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
