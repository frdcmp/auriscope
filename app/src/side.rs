//! The panel at the side: what you want to know first, first.

use std::cell::Cell;
use std::rc::Rc;

use auriscope::analysis::colormap::{ColorMap, DEFAULT_CUSTOM};
use auriscope::analysis::stats::FileStats;
use auriscope::analysis::stft::StftParams;
use auriscope::analysis::window::WindowKind;
use auriscope::audio::riff::WavHeader;
use auriscope::effects::{self, BandKind, Effect, Known, gear};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, IconName, Selectable as _, Side, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, ObjectFit, ParentElement, Pixels, Point, ScrollEvent,
    SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, WeakEntity, Window,
    canvas, div, img, px,
};

use crate::control::{Command, OVERLAPS, Panel};
use crate::model::{Player, Slide, true_peak};
use crate::prefs::WAVE;
use crate::rack::{Knob, knobs};
use crate::stage::What;
use crate::suite::Suite;
use crate::window::{At, Choosing, Held, Shell};
use crate::{press, text, theme, views};

pub const TABS: [(Panel, &str); 5] = [
    (Panel::Overview, text::OVERVIEW),
    (Panel::Levels, text::LEVELS),
    (Panel::File, text::FILE),
    (Panel::Effects, text::EFFECTS),
    (Panel::View, text::VIEW),
];

pub fn content(tab: Panel, shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let suite = &shell.suite;
    let p = suite.player.read(cx);
    match tab {
        Panel::Overview => overview(p).into_any_element(),
        Panel::Levels => levels(p).into_any_element(),
        Panel::File => file(p, suite).into_any_element(),
        Panel::View => view(shell, cx).into_any_element(),
        Panel::Effects => effects(shell, cx).into_any_element(),
    }
}

pub fn heading(s: &'static str) -> impl IntoElement {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::soft())
        .child(s)
}

pub fn card() -> gpui_kit::Div {
    v_flex().gap_2().p_3().rounded(px(8.)).bg(theme::card())
}

pub fn mono(s: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .child(s.into())
}

fn row(name: impl Into<SharedString>, value: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_none()
                .text_size(px(13.))
                .text_color(theme::dim())
                .child(name.into()),
        )
        .child(mono(value).min_w_0().truncate())
}

fn level(v: f32, unit: &str) -> String {
    if v.is_finite() {
        format!("{v:.1} {unit}").replace('-', "−")
    } else {
        "—".into()
    }
}

/// A number to be read from across the room.
fn big(name: &'static str, value: f32, unit: &'static str) -> impl IntoElement {
    let number = if value.is_finite() {
        format!("{value:.1}").replace('-', "−")
    } else {
        "—".into()
    };
    card().flex_1().gap_1().child(heading(name)).child(
        h_flex()
            .items_end()
            .gap_1p5()
            .child(mono(number).text_size(px(26.)))
            .child(
                div()
                    .pb(px(5.))
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(unit),
            ),
    )
}

fn verdict(colour: Hsla, s: impl Into<SharedString>) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
        .child(div().text_size(px(13.)).child(s.into()))
}

fn measuring() -> impl IntoElement {
    div()
        .p_3()
        .text_size(px(13.))
        .text_color(theme::dim())
        .child(text::MEASURING)
}

fn overview(p: &Player) -> impl IntoElement {
    let Some(s) = &p.stats else {
        return v_flex().child(measuring());
    };
    v_flex()
        .gap_2()
        .child(big(text::LOUDNESS, s.integrated_lufs, "LUFS"))
        .child(big(text::TRUE_PEAK, true_peak(s), "dBTP"))
        .child(
            card().child(heading(text::CHECKS)).children(
                checks(s)
                    .into_iter()
                    .map(|(ok, s)| verdict(if ok { theme::good() } else { theme::warn() }, s)),
            ),
        )
        .child(
            card()
                .child(heading(text::DYNAMICS))
                .child(row(text::RANGE, level(s.loudness_range_lu, "LU")))
                .child(row(text::MOMENTARY, level(s.max_momentary_lufs, "LUFS")))
                .child(row(text::SHORT_TERM, level(s.max_short_term_lufs, "LUFS")))
                .when_some(s.correlation, |c, v| {
                    c.child(row(text::CORRELATION, format!("{v:+.2}").replace('-', "−")))
                }),
        )
}

/// What is fine and what is not, in words.
fn checks(s: &FileStats) -> Vec<(bool, String)> {
    let clipped: usize = s.channels.iter().map(|c| c.clipped_runs).sum();
    let dc = s
        .channels
        .iter()
        .map(|c| c.dc_offset.abs())
        .fold(0.0, f32::max);
    vec![
        match clipped {
            0 => (true, text::NO_CLIPPING.into()),
            n => (false, text::clipped_runs(n)),
        },
        match true_peak(s) <= -1.0 {
            true => (true, text::PEAK_FINE.into()),
            false => (false, text::PEAK_BAD.into()),
        },
        match dc < 0.005 {
            true => (true, text::DC_FINE.into()),
            false => (false, text::DC_BAD.into()),
        },
    ]
}

fn levels(p: &Player) -> impl IntoElement {
    let Some(s) = &p.stats else {
        return v_flex().child(measuring());
    };
    let of = s.channels.len();
    v_flex()
        .gap_2()
        .children(s.channels.iter().enumerate().map(|(i, c)| {
            let line = |name: &'static str, db: f32, unit: &str, colour: Hsla| {
                v_flex()
                    .gap_1()
                    .child(row(name, level(db, unit)))
                    .child(div().h(px(6.)).w_full().child(views::bar(db, colour)))
            };
            card()
                .gap_3()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .child(text::channel(i, of)),
                )
                .child(line(
                    text::SAMPLE_PEAK,
                    c.sample_peak_db,
                    "dBFS",
                    theme::accent(),
                ))
                .child(line(
                    text::TRUE_PEAK,
                    c.true_peak_dbtp,
                    "dBTP",
                    theme::accent(),
                ))
                .child(line(text::RMS, c.rms_db, "dBFS", theme::accent_soft()))
                .child(line(text::FLOOR, c.noise_floor_db, "dBFS", theme::dim()))
                .child(row(text::CLIPPED, c.clipped_samples.to_string()))
                .child(row(
                    text::DC_BAD,
                    format!("{:+.4}", c.dc_offset).replace('-', "−"),
                ))
        }))
}

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1_000_000_000 => format!("{:.2} GB", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.1} MB", n as f64 / 1e6),
        n => format!("{:.1} kB", n as f64 / 1e3),
    }
}

fn file(p: &Player, suite: &Suite) -> impl IntoElement {
    let Some(audio) = &p.audio else {
        return v_flex();
    };
    let i = &audio.info;
    let said = i.wav.iter().flat_map(|w| &w.info);
    let tags: Vec<_> = said.chain(&i.tags).cloned().collect();
    v_flex()
        .gap_2()
        .child(
            card()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .child(i.file_name()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::dim())
                        .child(i.directory()),
                ),
        )
        .child(
            card()
                .child(heading(text::FORMAT))
                .child(row(text::DURATION, views::clock(i.duration_secs())))
                .child(row(text::SAMPLE_RATE, format!("{} Hz", i.sample_rate)))
                .child(row(text::CHANNELS, i.channels.to_string()))
                .when_some(i.bits_per_sample, |c, b| {
                    c.child(row(text::BIT_DEPTH, format!("{b} bit")))
                })
                .child(row(text::CONTAINER, i.container.clone()))
                .child(row(text::CODEC, i.codec.clone()))
                .child(row(text::SIZE, bytes(i.file_size)))
                .when_some(i.bitrate_kbps(), |c, b| {
                    c.child(row(text::BIT_RATE, format!("{b:.0} kbit/s")))
                }),
        )
        .children(markers(p, suite))
        .children(i.wav.iter().filter_map(|w| broadcast(w, i.sample_rate)))
        .when(!tags.is_empty(), |v| {
            v.child(
                card()
                    .child(heading(text::TAGS))
                    .children(tags.iter().map(|(k, t)| row(k.clone(), t.clone()))),
            )
        })
        .children(i.wav.as_ref().map(header))
}

/// The markers the file carries: pressing one goes there.
fn markers(p: &Player, suite: &Suite) -> Option<impl IntoElement + use<>> {
    let (all, rate) = (p.markers(), p.rate());
    if all.is_empty() {
        return None;
    }
    let rows = all.into_iter().enumerate().map(|(i, (frame, name))| {
        let (suite, at) = (suite.clone(), frame / rate);
        h_flex()
            .id(("marker", i))
            .gap_3()
            .px_1()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::raised()))
            .on_click(move |_, _, cx| suite.press(Command::Seek { at }, cx))
            .child(mono(views::clock(at)).flex_none().text_color(theme::warn()))
            .child(div().min_w_0().truncate().text_size(px(13.)).child(name))
    });
    Some(card().gap_1().child(heading(text::MARKERS)).children(rows))
}

/// What a Broadcast Wave says of itself.
fn broadcast(w: &WavHeader, rate: u32) -> Option<impl IntoElement + use<>> {
    let b = w.bext.as_ref()?;
    let said = |name: &'static str, value: &str| {
        let value = value.trim();
        (!value.is_empty()).then(|| row(name, value.to_owned()))
    };
    let when = format!("{} {}", b.origination_date, b.origination_time);
    let since = b.time_reference as f64 / f64::from(rate.max(1));
    let small = |s: &str| {
        div()
            .text_size(px(12.))
            .text_color(theme::soft())
            .child(s.trim().to_owned())
    };
    let history: Vec<_> = b
        .coding_history
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(small)
        .collect();
    Some(
        card()
            .child(heading(text::BROADCAST))
            .when(!b.description.trim().is_empty(), |c| {
                c.child(small(&b.description))
            })
            .children(said(text::ORIGINATOR, &b.originator))
            .children(said(text::REFERENCE_NO, &b.originator_reference))
            .children(said(text::ORIGINATED, &when))
            .child(row(text::TIME_REFERENCE, day_clock(since)))
            .children(b.umid.as_ref().map(|u| row(text::UMID, u.clone())))
            .when_some(b.loudness, |c, l| {
                c.child(row(text::STORED_LOUDNESS, level(l.integrated_lufs, "LUFS")))
                    .child(row(text::STORED_RANGE, level(l.range_lu, "LU")))
                    .child(row(text::STORED_PEAK, level(l.max_true_peak_dbtp, "dBTP")))
            })
            .when(!history.is_empty(), |c| {
                c.child(heading(text::CODING_HISTORY)).children(history)
            }),
    )
}

/// Since midnight: `09:58:00.000`
fn day_clock(secs: f64) -> String {
    let ms = (secs * 1000.0).round() as u64;
    let (h, m) = (ms / 3_600_000, ms / 60_000 % 60);
    format!("{h:02}:{m:02}:{:02}.{:03}", ms / 1000 % 60, ms % 1000)
}

fn header(w: &WavHeader) -> impl IntoElement + use<> {
    let kind = if w.rf64 { "RF64" } else { "RIFF" };
    card()
        .child(heading(text::WAVE_HEADER))
        .child(row(text::CONTAINER, kind))
        .when_some(w.fmt.as_ref(), |c, f| {
            c.child(row(text::FORMAT, f.format_name()))
                .child(row(text::BLOCK_ALIGN, format!("{} B", f.block_align)))
                .when_some(f.valid_bits, |c, v| {
                    let of = format!("{v} of {}", f.bits_per_sample);
                    c.child(row(text::VALID_BITS, of))
                })
                .when_some(f.channel_mask, |c, m| {
                    c.child(row(text::CHANNEL_MASK, format!("0x{m:X}")))
                })
        })
        .child(heading(text::CHUNKS))
        .children(w.chunks.iter().map(|c| row(c.id.clone(), bytes(c.size))))
}

/// One choice of several: pressing it sends its command.
pub fn choice(
    suite: &Suite,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    command: Command,
) -> Button {
    let suite = suite.clone();
    let button = press::button(id.into())
        .small()
        .label(label)
        .on_click(move |_, _, cx| {
            suite.press(command.clone(), cx);
        });
    if on {
        button.primary().selected(false)
    } else {
        button
    }
}

pub fn choices(name: &'static str, of: impl IntoIterator<Item = Button>) -> gpui_kit::Div {
    card()
        .child(heading(name))
        .child(h_flex().flex_wrap().gap_1p5().children(of))
}

/// A number and its bar, to be slid.
pub fn slid(k: &Knob, held: Held, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let lane = views::Lane::default();
    let to = lane.clone();
    v_flex().child(row(k.label.clone(), k.shown())).child(
        div()
            .h(px(18.))
            .cursor_pointer()
            .child(views::knob(k.place(), lane))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.hold_knob(held.clone(), to.clone(), e.position, cx);
                }),
            ),
    )
}

/// How large a knob that is turned is, with its name and its number.
pub const DIAL: (f32, f32) = (60.0, 84.0);

/// A number and its knob, to be turned: pulled up it is more, and pressed
/// twice it is back where it is at first.
fn dialled(k: &Knob, first: f64, at: &At, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let held = Held::Dial(at.clone(), k.key.clone());
    let back = at.command(Command::Knob {
        number: at.number,
        key: k.key.clone(),
        value: first,
    });
    let place = k.place();
    // One that goes both ways is lit from its middle.
    let from = if k.min < 0.0 && k.max > 0.0 { 0.5 } else { 0.0 };
    let small = || div().text_size(px(11.)).text_color(theme::dim());
    v_flex()
        .w(px(DIAL.0))
        .h(px(DIAL.1))
        .flex_none()
        .items_center()
        .justify_between()
        .child(small().child(k.label.clone()))
        .child(
            div()
                .size(px(44.))
                .cursor_ns_resize()
                .child(views::dial(place, from))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| match e.click_count {
                        2 => this.run(back.clone(), cx),
                        _ => this.hold_dial(held.clone(), place, e.position),
                    }),
                ),
        )
        .child(small().font_family(theme::MONO).child(k.shown()))
}

/// The three colours of one's own palette, and the way back.
fn own_palette(shell: &Shell, suite: &Suite) -> impl IntoElement + use<> {
    let names = [text::QUIET, text::MEDIUM, text::LOUD];
    let each = names.into_iter().zip(&shell.colours).map(|(name, state)| {
        h_flex()
            .gap_1()
            .child(ColorPicker::new(state).small().accessibility_label(name))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(name),
            )
    });
    let [quiet, medium, loud] = DEFAULT_CUSTOM;
    let back = Command::Colours {
        quiet,
        medium,
        loud,
    };
    h_flex().flex_wrap().gap_2().children(each).child(choice(
        suite,
        "reset-palette",
        text::RESET,
        false,
        back,
    ))
}

fn view(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let suite = &shell.suite;
    let drawing = suite.player.read(cx).drawing;
    let merged = drawing.merged;
    let mut slide = |which: Slide| slid(&which.knob(&drawing), Held::View(which), cx);
    let levels = [Slide::Contrast, Slide::Floor, Slide::Ceiling].map(&mut slide);
    let solid = merged.then(|| [Slide::WaveOpacity, Slide::SpecOpacity].map(&mut slide));
    let p = suite.player.read(cx);
    let own = p.drawing.look.palette == ColorMap::Custom;
    v_flex()
        .gap_2()
        .child(
            choices(
                text::LAYOUT,
                [(false, text::SEPARATE), (true, text::MERGED)].map(|(on, name)| {
                    choice(suite, name, name, merged == on, Command::Merged { on })
                }),
            )
            .children(solid.into_iter().flatten()),
        )
        .child(
            choices(
                text::PALETTE,
                ColorMap::ALL.into_iter().map(|m| {
                    let name = m.name().to_owned();
                    let on = p.drawing.look.palette == m;
                    choice(suite, m.name(), m.name(), on, Command::Palette { name })
                }),
            )
            .when(own, |c| c.child(own_palette(shell, suite))),
        )
        .child(card().child(heading(text::LEVELS_SHOWN)).children(levels))
        .child(
            card().child(heading(text::WAVE_COLOUR)).child(
                h_flex()
                    .gap_2()
                    .child(
                        ColorPicker::new(&shell.colours[3])
                            .small()
                            .accessibility_label(text::WAVE_COLOUR),
                    )
                    .child(choice(
                        suite,
                        "reset-wave",
                        text::RESET,
                        false,
                        Command::WaveColour { colour: WAVE },
                    )),
            ),
        )
        .child(choices(
            text::WINDOW,
            StftParams::SIZES.into_iter().map(|size| {
                let on = p.drawing.stft.window_size == size;
                let id = format!("window-{size}");
                choice(suite, id, size.to_string(), on, Command::Window { size })
            }),
        ))
        .child(choices(
            text::OVERLAP,
            OVERLAPS.into_iter().map(|(percent, of)| {
                let on = of == (p.drawing.stft.overlap_num, p.drawing.stft.overlap_den);
                let id = format!("overlap-{percent}");
                let command = Command::Overlap { percent };
                choice(suite, id, format!("{percent}%"), on, command)
            }),
        ))
        .child(choices(
            text::WINDOW_FUNCTION,
            WindowKind::ALL.into_iter().map(|w| {
                let name = w.name().to_owned();
                let on = p.drawing.stft.window == w;
                choice(
                    suite,
                    w.name(),
                    w.name(),
                    on,
                    Command::WindowFunction { name },
                )
            }),
        ))
        .child(choices(
            text::SCALE,
            [(true, text::LOG), (false, text::LINEAR)].map(|(on, name)| {
                choice(
                    suite,
                    name,
                    name,
                    p.drawing.look.log == on,
                    Command::LogScale { on },
                )
            }),
        ))
        .child(
            choices(
                text::SHARP,
                [(true, "On"), (false, "Off")].map(|(on, name)| {
                    let id = format!("sharp-{on}");
                    choice(
                        suite,
                        id,
                        name,
                        p.drawing.stft.reassign == on,
                        Command::Sharp { on },
                    )
                }),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(text::SHARP_HINT),
            ),
        )
        .when(p.channels.len() > 1, |v| {
            let of = p.channels.len();
            let all = choice(
                suite,
                "all-channels",
                text::ALL_CHANNELS,
                p.channel.is_none(),
                Command::Channel { number: None },
            );
            let each = (0..of).map(|i| {
                let number = Some(i + 1);
                let on = p.channel == Some(i);
                let id = format!("channel-{i}");
                choice(
                    suite,
                    id,
                    text::channel(i, of),
                    on,
                    Command::Channel { number },
                )
            });
            v.child(choices(text::LISTEN_TO, std::iter::once(all).chain(each)))
        })
        .when_some(p.engine.as_ref(), |v, e| {
            v.child(
                card()
                    .child(heading(text::OUTPUT))
                    .child(mono(e.device_name.clone()).text_color(theme::soft()))
                    .child(row(text::SAMPLE_RATE, format!("{} Hz", e.device_rate))),
            )
        })
}

/// The curve, the bands to choose from, and the knobs of the chosen one.
/// `wide`: beside each other.
fn equaliser(
    shell: &Shell,
    at: &At,
    effect: &Effect,
    rate: f64,
    wide: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let suite = &shell.suite;
    let number = at.number;
    let bands = &effect.bands;
    let chosen = match &shell.band {
        Some((of, band)) if of == at => (*band).clamp(1, bands.len().max(1)),
        _ => 1,
    };
    let lane = views::Lane::default();
    let (down, wheel) = (lane.clone(), lane.clone());
    let (here, there) = (at.clone(), at.clone());
    let curve = div()
        .id(("curve", number))
        .map(|d| match wide {
            true => d.flex_1().min_w_0().h_full(),
            false => d.h(px(130.)),
        })
        .cursor_pointer()
        .child(views::equaliser(bands.clone(), chosen - 1, rate, lane))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                this.eq_down(&here, down.clone(), e, cx);
            }),
        )
        .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
            if this.eq_wheel(&there, &wheel, e, cx) {
                cx.stop_propagation();
            }
        }));
    let each = (1..=bands.len()).map(|n| {
        let at = at.clone();
        let button = press::button(SharedString::from(format!("band-{number}-{n}")))
            .small()
            .label(n.to_string())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.band = Some((at.clone(), n));
                cx.notify();
            }));
        if n == chosen {
            button.primary()
        } else {
            button
        }
    });
    let each: Vec<_> = each.collect();
    let here = at.clone();
    let add = press::button(SharedString::from(format!("band-{number}-add")))
        .small()
        .label("+")
        .tooltip(text::ADD_BAND)
        .on_click(cx.listener(move |this, _, _, cx| {
            let kind = BandKind::Bell;
            this.run(here.command(Command::AddBand { number, kind }), cx);
            let last = this.effect(&here, cx).map_or(1, |e| e.bands.len());
            this.band = Some((here.clone(), last));
            cx.notify();
        }));
    let own = format!("{chosen}.");
    let rows: Vec<_> = knobs(effect)
        .into_iter()
        .filter(|k| k.key.starts_with(&own))
        .map(|mut k| {
            if k.key.ends_with(".hz") {
                k.label = text::FREQUENCY.into();
            }
            slid(&k, Held::Effect(at.clone(), k.key.clone()), cx)
        })
        .collect();
    let kind = bands.get(chosen - 1).map(|b| {
        let menu = {
            let (suite, at) = (suite.clone(), at.clone());
            let (id, now) = (SharedString::from(format!("kind-{number}")), b.kind);
            press::select(id, now.label(), px(140.), move |menu, _, _| {
                BandKind::ALL.into_iter().fold(menu, |menu, kind| {
                    let (suite, at) = (suite.clone(), at.clone());
                    let item = press::item(kind.label(), true).checked(kind == now);
                    menu.item(item.on_click(move |_, _, cx| {
                        let band = chosen;
                        suite.press(at.command(Command::Band { number, band, kind }), cx);
                    }))
                })
            })
        };
        let gone = at.command(Command::RemoveBand {
            number,
            band: chosen,
        });
        let id = format!("band-{number}-remove");
        h_flex()
            .justify_between()
            .child(menu)
            .child(choice(suite, id, "✕", false, gone).tooltip(text::REMOVE_BAND))
    });
    let hint = div()
        .text_size(px(11.5))
        .text_color(theme::dim())
        .child(text::EQ_HINT);
    let bands = h_flex().flex_wrap().gap_1().children(each).child(add);
    if wide {
        let turned = v_flex()
            .w(px(250.))
            .flex_none()
            .gap_1p5()
            .child(bands)
            .children(kind)
            .children(rows);
        return h_flex()
            .size_full()
            .items_stretch()
            .gap_4()
            .child(curve)
            .child(turned);
    }
    v_flex()
        .gap_2()
        .child(curve)
        .child(hint)
        .child(bands)
        .children(kind)
        .children(rows)
}

/// What there is to turn of an effect.
pub fn editor(
    shell: &Shell,
    at: &At,
    e: &Effect,
    rate: f64,
    wide: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if e.kind.key == "eq" {
        return equaliser(shell, at, e, rate, wide, cx).into_any_element();
    }
    let each = knobs(e).into_iter().map(|k| {
        let held = Held::Effect(at.clone(), k.key.clone());
        div()
            .when(wide, |d| d.w(px(220.)))
            .child(slid(&k, held, cx))
    });
    let each: Vec<_> = each.collect();
    let knobs = match wide {
        true => h_flex().flex_wrap().gap_x_6().gap_y_3().children(each),
        false => v_flex().gap_2().children(each),
    };
    if e.kind.files.is_empty() {
        return knobs.into_any_element();
    }
    if let Some(c) = shell.choosing.as_ref().filter(|c| c.at == *at) {
        let list = chooser(c, e, cx);
        return div().h(px(CHOOSER)).child(list).into_any_element();
    }
    // An amp's and a cabinet's are turned, in a row, as on the real thing.
    let dials = crate::rack::knobs(e).into_iter().map(|k| {
        let param = e.kind.params.iter().find(|p| p.key == k.key);
        dialled(&k, param.map_or(k.value, |p| p.default), at, cx)
    });
    let knobs = h_flex()
        .flex_wrap()
        .justify_around()
        .gap_y_2()
        .children(dials.collect::<Vec<_>>());
    let trouble = shell
        .trouble(at, e, cx)
        .map(|why| div().text_size(px(12.)).text_color(theme::red()).child(why));
    v_flex()
        .gap_2()
        .child(chosen(at, e, cx))
        .children(trouble)
        .child(knobs)
        .into_any_element()
}

/// How tall the row that says what is wrong is.
pub const TROUBLE_ROW: f32 = 24.0;
/// How tall the list to choose from is, where it has no window to fill.
const CHOOSER: f32 = 320.0;

/// The amps and pedals, or the cabinets, that come with Auriscope.
fn all(slot: &str) -> &'static [gear::Gear] {
    match slot {
        "model" => gear::AMPS,
        _ => gear::CABINETS,
    }
}

/// Which row of the list one of ours is, with those that name a group.
fn place(all: &[gear::Gear], file: &str) -> Option<usize> {
    let name = file.strip_prefix(gear::OURS)?;
    let at = all.iter().position(|g| g.name == name)?;
    let named = |i: usize| i == 0 || all[i].group != all[i - 1].group;
    let groups = (0..=at).filter(|&i| !all[i].group.is_empty() && named(i));
    Some(at + groups.count())
}

/// What an effect works with now: the real thing when it has a picture, else
/// its name. Pressed, there is the list to choose from.
fn chosen(at: &At, e: &Effect, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let slot = e.kind.files[0].key;
    let row = place(all(slot), &e.files[0]);
    let name = Some(gear::shown(&e.files[0])).filter(|n| !n.is_empty());
    let group = gear::named(all(slot), &e.files[0])
        .and_then(Result::ok)
        .map_or("", |g| g.group);
    let picture = crate::gear::picture(e);
    let (ink, dim) = match picture {
        Some(_) => (gpui_kit::white(), gpui_kit::white().opacity(0.7)),
        None => (theme::ink(), theme::dim()),
    };
    let group = h_flex()
        .gap_1()
        .text_size(px(11.))
        .text_color(dim)
        .child(group)
        .child(Icon::new(IconName::ChevronDown).small());
    let name = match name {
        Some(name) => div().font_weight(FontWeight::SEMIBOLD).child(name),
        None => div().text_color(dim).child(text::CHOOSE),
    };
    let to = at.clone();
    let front = div()
        .id(SharedString::from(format!("chosen-{}", at.number)))
        .relative()
        .h(px(crate::gear::PICTURE - 8.0))
        .flex_none()
        .rounded_md()
        .overflow_hidden()
        .bg(theme::card())
        .text_color(ink)
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.choose(to.clone(), slot, row, cx)));
    match picture {
        // Its name along the bottom of the picture.
        Some(p) => front
            .child(img(p).size_full().object_fit(ObjectFit::Cover))
            .child(
                h_flex()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(30.))
                    .px_3()
                    .justify_between()
                    .bg(gpui_kit::black().opacity(0.6))
                    .text_size(px(14.))
                    .child(name)
                    .child(group),
            ),
        None => front.hover(|d| d.bg(theme::raised())).child(
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_1()
                .text_size(px(19.))
                .child(name)
                .child(group),
        ),
    }
}

/// The list to choose an amp or a cabinet from: those that come with
/// Auriscope, the amps under what they are listed as, a file, or none.
pub fn chooser(c: &Choosing, e: &Effect, cx: &mut Context<Shell>) -> AnyElement {
    let (at, slot, number) = (&c.at, c.slot, c.at.number);
    let now = e.file(slot).unwrap_or_default();
    let file = |file: String| {
        at.command(Command::EffectFile {
            number,
            slot: slot.into(),
            file,
        })
    };
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut group = "";
    for g in all(slot) {
        if g.group != group {
            group = g.group;
            let title = div()
                .h(px(24.))
                .flex_none()
                .px_2()
                .pt_2()
                .text_size(px(11.));
            rows.push(
                title
                    .text_color(theme::dim())
                    .child(group)
                    .into_any_element(),
            );
        }
        let on = now.strip_prefix(gear::OURS) == Some(g.name);
        let command = file(g.file());
        let row = h_flex()
            .id(SharedString::from(format!("gear-{number}-{}", g.name)))
            .h(px(26.))
            .flex_none()
            .px_2()
            .rounded(px(5.))
            .text_size(px(13.))
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(theme::accent().opacity(0.20)),
                false => d.hover(|d| d.bg(theme::raised())),
            })
            .child(g.name)
            .on_click(cx.listener(move |this, _, _, cx| this.chose(Some(command.clone()), cx)));
        rows.push(row.into_any_element());
    }
    let back = press::button(format!("chooser-back-{number}"))
        .ghost()
        .small()
        .icon(IconName::ArrowLeft)
        .on_click(cx.listener(|this, _, _, cx| this.chose(None, cx)));
    let to = at.clone();
    let from_file = press::button(format!("chooser-file-{number}"))
        .small()
        .label(text::FROM_FILE)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.chose(None, cx);
            this.ask_effect_file(to.clone(), slot, cx);
        }));
    let none = file(String::new());
    let none = press::button(format!("chooser-none-{number}"))
        .small()
        .label(text::NO_FILE)
        .on_click(cx.listener(move |this, _, _, cx| this.chose(Some(none.clone()), cx)));
    let bar = h_flex()
        .flex_none()
        .gap_1p5()
        .child(back)
        .child(div().flex_1())
        .child(from_file)
        .child(none);
    let list = v_flex()
        .id(SharedString::from(format!("gear-{number}")))
        .flex_1()
        .min_h_0()
        .p_1()
        .rounded_md()
        .bg(theme::card())
        .track_scroll(&c.list)
        .overflow_y_scroll()
        .children(rows);
    v_flex()
        .size_full()
        .gap_2()
        .child(bar)
        .child(list)
        .into_any_element()
}

/// What there is to choose from.
struct Chains {
    suite: Suite,
    known: Vec<Known>,
    master: bool,
}

/// The presets in a folder, `""` or `Characters/`, and a menu for each folder in it.
fn chain_items(
    all: &Rc<Chains>,
    own: bool,
    folder: &str,
    mut menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let here = all.known.iter().filter(|k| k.own == own);
    let here = here.filter_map(|k| Some((k, k.key.strip_prefix(folder)?)));
    let mut folders: Vec<&str> = Vec::new();
    let mut files = Vec::new();
    for (k, rest) in here {
        match rest.split_once('/') {
            Some((name, _)) if folders.contains(&name) => {}
            Some((name, _)) => folders.push(name),
            None => files.push((k, rest.to_owned())),
        }
    }
    // Longer than the window it is scrolled, but then nothing opens beside it.
    if folders.is_empty() && !folder.is_empty() {
        menu = menu.scrollable(true).max_h(px(460.));
    }
    for name in folders {
        let (all, inner) = (all.clone(), format!("{folder}{name}/"));
        menu = menu.submenu_with_icon(
            Some(press::over(true)),
            name.to_owned(),
            window,
            cx,
            move |menu, window, cx| chain_items(&all, own, &inner, menu, window, cx),
        );
    }
    files.into_iter().fold(menu, |menu, (k, name)| {
        let (suite, key) = (all.suite.clone(), k.key.clone());
        let item = press::item(name, !(all.master && k.whole));
        menu.item(item.on_click(move |_, _, cx| {
            let name = key.clone();
            suite.press(Command::Preset { name }, cx);
        }))
    })
}

/// The FX chain presets: one in place of the effects there are, these as a new one,
/// and the files they are.
pub fn chain_menu(
    suite: &Suite,
    id: &'static str,
    any: bool,
    master: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (suite, shell) = (suite.clone(), cx.entity().downgrade());
    let dots = press::button(id)
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .tooltip(text::CHAINS);
    press::menu(dots, Side::Left, move |menu, window, cx| {
        let (none, shell, asks) = (suite.clone(), shell.clone(), shell.clone());
        let all = Rc::new(Chains {
            suite: suite.clone(),
            known: effects::known(),
            master,
        });
        let menu = menu.submenu_with_icon(
            Some(press::over(true)),
            text::LOAD_CHAIN,
            window,
            cx,
            move |menu, window, cx| {
                let mut menu = menu;
                for (own, title) in [(true, text::OWN_CHAINS), (false, text::FACTORY_CHAINS)] {
                    if all.known.iter().any(|k| k.own == own) {
                        menu = chain_items(
                            &all,
                            own,
                            "",
                            menu.item(press::item(title, false)),
                            window,
                            cx,
                        );
                    }
                }
                menu
            },
        );
        let save = press::item(text::SAVE_CHAIN, any);
        let gone = press::item(text::NO_CHAIN, any);
        let bring = press::item(text::IMPORT_CHAIN, true);
        let folder = press::item(text::CHAINS_FOLDER, true);
        menu.item(save.on_click(move |_, window, cx| {
            let shell = shell.clone();
            // Once the menu is gone, and has given the keys back.
            window.defer(cx, move |window, cx| {
                let name = |this: &mut Shell, cx: &mut Context<Shell>| {
                    this.start_typing(What::Preset, String::new(), window, cx);
                };
                shell.update(cx, name).ok();
            });
        }))
        .separator()
        .item(bring.on_click(move |_, _, cx| {
            asks.update(cx, |this, cx| this.ask_presets(cx)).ok();
        }))
        .item(folder.on_click(|_, _, cx| {
            if let Some(dir) = effects::user_dir() {
                std::fs::create_dir_all(&dir).ok();
                cx.open_with_system(&dir);
            }
        }))
        .separator()
        .item(gone.on_click(move |_, _, cx| {
            let name = String::new();
            none.press(Command::Preset { name }, cx);
        }))
    })
    .into_any_element()
}

/// The name of a new FX chain preset, while it is typed.
pub fn chain_name(shell: &Shell) -> Option<AnyElement> {
    let typing = shell.typing.as_ref().filter(|t| t.what == What::Preset)?;
    Some(Input::new(&typing.input).small().into_any_element())
}

/// A button that asks which effect to add.
pub fn adds(button: Button, master: bool, cx: &mut Context<Shell>) -> gpui_kit::Div {
    let shell = cx.entity().downgrade();
    asks(button, shell, move |this, at, window, cx| {
        this.ask_effect(at, master, window, cx);
    })
}

/// A button under which a list opens, wherever on it it is pressed.
pub fn asks(
    button: Button,
    shell: WeakEntity<Shell>,
    ask: impl Fn(&mut Shell, Point<Pixels>, &mut Window, &mut Context<Shell>) + 'static,
) -> gpui_kit::Div {
    let place = Rc::new(Cell::new(Bounds::default()));
    let seen = place.clone();
    let button = button.on_click(move |_, window, cx| {
        let at = place.get().bottom_left();
        shell.update(cx, |this, cx| ask(this, at, window, cx)).ok();
    });
    div()
        .relative()
        .child(
            canvas(move |b, _, _| seen.set(b), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .child(button)
}

/// The effects, one under the other, and the knobs of each.
fn effects(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let suite = &shell.suite;
    let rate = suite.player.read(cx).rate();
    let p = suite.player.read(cx);
    let (all, on) = (p.effects.clone(), p.effects_on);
    let any = !all.is_empty();
    let menu = chain_menu(suite, "chains", any, false, cx);
    let add = press::button("add-effect")
        .small()
        .label(text::ADD_EFFECT)
        .dropdown_caret(true);
    let add = adds(add, false, cx);
    let cards: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let number = i + 1;
            let at = At {
                whose: None,
                number,
            };
            card()
                .child(
                    h_flex()
                        .justify_between()
                        .child(heading(e.kind.label))
                        .child(
                            h_flex()
                                .gap_1()
                                .when(i > 0, |h| {
                                    let up = Command::MoveEffect { number, to: i };
                                    h.child(
                                        choice(suite, format!("up-{i}"), "↑", false, up)
                                            .tooltip(text::EARLIER),
                                    )
                                })
                                .child(choice(
                                    suite,
                                    format!("effect-{i}"),
                                    if e.on { "On" } else { "Off" },
                                    e.on,
                                    Command::SwitchEffect { number, on: !e.on },
                                ))
                                .child(
                                    choice(
                                        suite,
                                        format!("remove-{i}"),
                                        "✕",
                                        false,
                                        Command::RemoveEffect { number },
                                    )
                                    .tooltip(text::REMOVE_EFFECT),
                                ),
                        ),
                )
                .child(editor(shell, &at, e, rate, false, cx))
        })
        .collect();
    v_flex()
        .gap_2()
        .child(
            card()
                .child(h_flex().justify_between().child(add).child(menu))
                .children(chain_name(shell))
                .child(h_flex().gap_1p5().children(
                    [(true, text::EFFECTS_ON), (false, text::EFFECTS_OFF)].map(|(is, name)| {
                        choice(suite, name, name, on == is, Command::EffectsOn { on: is })
                    }),
                )),
        )
        .children(cards)
        .when(any, |v| {
            v.child(
                h_flex().child(
                    press::button("save-sound")
                        .small()
                        .label(text::SAVE_SOUND)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ask_new("_fx.wav", cx, |path| Command::SaveSound { path });
                        })),
                ),
            )
        })
}
