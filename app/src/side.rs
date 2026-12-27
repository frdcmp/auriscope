//! The panel at the side: what you want to know first, first.

use auriscope::analysis::colormap::ColorMap;
use auriscope::analysis::stats::FileStats;
use auriscope::analysis::stft::StftParams;
use auriscope::effects::{self, TABLE};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, Styled, div, px,
};

use crate::control::{Command, Panel};
use crate::model::{Player, knobs, true_peak};
use crate::suite::Suite;
use crate::window::Shell;
use crate::{text, theme, views};

pub const TABS: [(Panel, &str); 5] = [
    (Panel::Overview, text::OVERVIEW),
    (Panel::Levels, text::LEVELS),
    (Panel::File, text::FILE),
    (Panel::Effects, text::EFFECTS),
    (Panel::View, text::VIEW),
];

pub fn content(tab: Panel, suite: &Suite, cx: &mut Context<Shell>) -> AnyElement {
    let p = suite.player.read(cx);
    match tab {
        Panel::Overview => overview(p).into_any_element(),
        Panel::Levels => levels(p).into_any_element(),
        Panel::File => file(p).into_any_element(),
        Panel::View => view(p, suite).into_any_element(),
        Panel::Effects => effects(suite, cx).into_any_element(),
    }
}

fn heading(s: &'static str) -> impl IntoElement {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::soft())
        .child(s)
}

fn card() -> gpui_kit::Div {
    v_flex().gap_2().p_3().rounded(px(8.)).bg(theme::card())
}

fn mono(s: impl Into<SharedString>) -> gpui_kit::Div {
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

fn file(p: &Player) -> impl IntoElement {
    let Some(audio) = &p.audio else {
        return v_flex();
    };
    let i = &audio.info;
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
        .when(!i.tags.is_empty(), |v| {
            v.child(
                card()
                    .child(heading(text::TAGS))
                    .children(i.tags.iter().map(|(k, t)| row(k.clone(), t.clone()))),
            )
        })
}

/// One choice of several: pressing it sends its command.
fn choice(
    suite: &Suite,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    command: Command,
) -> Button {
    let suite = suite.clone();
    let button = Button::new(id.into())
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

fn choices(name: &'static str, of: impl IntoIterator<Item = Button>) -> gpui_kit::Div {
    card()
        .child(heading(name))
        .child(h_flex().flex_wrap().gap_1p5().children(of))
}

fn view(p: &Player, suite: &Suite) -> impl IntoElement {
    v_flex()
        .gap_2()
        .child(choices(
            text::PALETTE,
            ColorMap::ALL
                .into_iter()
                .filter(|m| *m != ColorMap::Custom)
                .map(|m| {
                    let name = m.name().to_owned();
                    let on = p.look.palette == m;
                    choice(suite, m.name(), m.name(), on, Command::Palette { name })
                }),
        ))
        .child(choices(
            text::WINDOW,
            StftParams::SIZES.into_iter().map(|size| {
                let on = p.stft.window_size == size;
                let id = format!("window-{size}");
                choice(suite, id, size.to_string(), on, Command::Window { size })
            }),
        ))
        .child(choices(
            text::SCALE,
            [(true, text::LOG), (false, text::LINEAR)].map(|(on, name)| {
                choice(
                    suite,
                    name,
                    name,
                    p.look.log == on,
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
                        p.stft.reassign == on,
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

/// The preset, its effects one under the other, and the knobs of each.
fn effects(suite: &Suite, cx: &mut Context<Shell>) -> impl IntoElement {
    let p = suite.player.read(cx);
    let (preset, on) = (p.preset.clone(), p.effects_on);
    let name = match preset.name.as_str() {
        "" => text::PRESETS.to_owned(),
        name => name.to_owned(),
    };
    let menu = {
        let suite = suite.clone();
        Button::new("presets")
            .small()
            .label(name)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let none = (String::new(), String::new());
                let all = std::iter::once(none).chain(effects::known());
                all.fold(menu.scrollable(true).max_h(px(420.)), |menu, (key, _)| {
                    let suite = suite.clone();
                    let label = match key.as_str() {
                        "" => text::NONE.to_owned(),
                        key => key.to_owned(),
                    };
                    menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let name = key.clone();
                        suite.press(Command::Preset { name }, cx);
                    }))
                })
            })
    };
    let add = {
        let suite = suite.clone();
        Button::new("add-effect")
            .small()
            .label(text::ADD_EFFECT)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(420.));
                TABLE.iter().fold(menu, |menu, kind| {
                    let suite = suite.clone();
                    menu.item(PopupMenuItem::new(kind.label).on_click(move |_, _, cx| {
                        let kind = kind.key.to_owned();
                        suite.press(Command::AddEffect { kind }, cx);
                    }))
                })
            })
    };
    let any = !preset.effects.is_empty();
    let cards: Vec<_> = preset
        .effects
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let number = i + 1;
            let rows = knobs(e).into_iter().map(|k| {
                let lane = views::Lane::default();
                let (held, key) = (lane.clone(), k.key.clone());
                v_flex().child(row(k.label.clone(), k.shown())).child(
                    div()
                        .h(px(18.))
                        .cursor_pointer()
                        .child(views::knob(k.place(), lane))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                let (key, lane) = (key.clone(), held.clone());
                                this.hold_knob(number, key, lane, e.position.x, cx);
                            }),
                        ),
                )
            });
            card()
                .child(
                    h_flex()
                        .justify_between()
                        .child(heading(e.kind.label))
                        .child(
                            h_flex()
                                .gap_1()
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
                .children(rows)
        })
        .collect();
    v_flex()
        .gap_2()
        .child(
            card()
                .child(h_flex().gap_1p5().child(menu).child(add))
                .child(h_flex().gap_1p5().children(
                    [(true, text::EFFECTS_ON), (false, text::EFFECTS_OFF)].map(|(is, name)| {
                        choice(suite, name, name, on == is, Command::EffectsOn { on: is })
                    }),
                ))
                .when(!preset.description.is_empty(), |c| {
                    c.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::dim())
                            .child(preset.description.clone()),
                    )
                }),
        )
        .children(cards)
        .when(any, |v| {
            let name = match preset.name.as_str() {
                "" => "my preset.toml".to_owned(),
                name => format!("{} 2.toml", name.to_lowercase()),
            };
            v.child(
                h_flex()
                    .gap_1p5()
                    .child(
                        Button::new("save-preset")
                            .small()
                            .label(text::SAVE_PRESET)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let folder = effects::user_dir().unwrap_or_default();
                                std::fs::create_dir_all(&folder).ok();
                                this.ask_path(&folder, &name, cx, |path| Command::SavePreset {
                                    path,
                                });
                            })),
                    )
                    .child(
                        Button::new("save-sound")
                            .small()
                            .label(text::SAVE_SOUND)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ask_new("_fx.wav", cx, |path| Command::SaveSound { path });
                            })),
                    ),
            )
        })
}
