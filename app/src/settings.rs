//! The settings: of the program, a page for each kind, and of the project that is
//! open.

use std::path::PathBuf;

use auriscope::audio::engine;
use auriscope::project::MASTER;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, KeystrokeEvent, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};

use crate::control::{Command, Page, Part};
use crate::keys::{self, Group, Shortcut};
use crate::stage::{act, devices, key_cap, lit, mic_inputs, mic_name, mics, pick, rate_menu};
use crate::studio::Phase;
use crate::suite::Suite;
use crate::window::Shell;
use crate::{press, text, theme, update, views};

pub struct Settings {
    find: Entity<InputState>,
    /// The command whose new key is waited for.
    waiting: Option<&'static str>,
    /// Which command had the key that was given.
    note: Option<String>,
}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            find: cx.new(|cx| InputState::new(window, cx).placeholder(text::FIND_KEY)),
            waiting: None,
            note: None,
        }
    }

    pub fn find(&self) -> &Entity<InputState> {
        &self.find
    }

    pub fn forget(&mut self) {
        (self.waiting, self.note) = (None, None);
    }
}

/// The next key is for the command that waits for one, whatever it does now.
pub fn catch(shell: &mut Shell, e: &KeystrokeEvent, cx: &mut Context<Shell>) {
    let Some(id) = shell.settings.waiting else {
        return;
    };
    if e.keystroke.is_modifier_key() {
        return;
    }
    cx.stop_propagation();
    shell.settings.forget();
    let k = &e.keystroke;
    if k.key != "escape" || k.modifiers.modified() {
        let had = keys::add(id, k, cx);
        if !had.is_empty() {
            shell.settings.note = Some(text::key_was(&had.join(", ")));
        }
    }
    cx.notify();
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let page = shell.suite.player.read(cx).settings?;
    let suite = &shell.suite;
    let studio = shell.studio.read(cx);
    let project = studio.name().filter(|_| suite.part(cx) == Part::Studio);
    // Closed while its page was open.
    let page = match page {
        Page::Project if project.is_none() => Page::Audio,
        page => page,
    };
    let shut = Command::Settings { page: None };
    let entry = |icon, name: SharedString, to: Page| {
        let on = to == page;
        let suite = suite.clone();
        h_flex()
            .id(format!("settings-{to:?}"))
            .h(px(32.))
            .flex_none()
            .px_2()
            .gap_2()
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.5))
            .map(|d| match on {
                true => d
                    .bg(theme::accent().opacity(0.16))
                    .text_color(theme::accent()),
                false => d.hover(|d| d.bg(theme::raised())),
            })
            .child(Icon::new(icon).small())
            .child(div().min_w_0().truncate().child(name))
            .on_click(move |_, _, cx| suite.press(Command::Settings { page: Some(to) }, cx))
    };
    let group = |name: &'static str| {
        div()
            .px_2()
            .pt_3()
            .pb_1()
            .text_size(px(12.))
            .text_color(theme::dim())
            .child(name)
    };
    let side = v_flex()
        .w(px(216.))
        .flex_none()
        .p_3()
        .gap_0p5()
        .bg(theme::back())
        .border_r_1()
        .border_color(theme::line())
        .child(
            div()
                .px_2()
                .pt_1()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::SETTINGS),
        )
        .child(group(text::OF_PROGRAM))
        .children(PAGES.map(|(to, icon, name)| entry(icon, name.into(), to)))
        .when_some(project, |v, name| {
            v.child(group(text::OF_PROJECT)).child(entry(
                IconName::Folder,
                name.into(),
                Page::Project,
            ))
        });
    let title = PAGES.iter().find(|p| p.0 == page).map(|p| p.2);
    let head = h_flex()
        .flex_none()
        .justify_between()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.unwrap_or(text::OF_PROJECT)),
        )
        .child(
            act(suite, "settings-shut", "✕", "", shut.clone())
                .ghost()
                .small(),
        );
    let said = match suite.part(cx) {
        Part::Studio => studio
            .error
            .clone()
            .or_else(|| studio.said.as_ref().map(|s| s.0.clone())),
        Part::Player => {
            let p = suite.player.read(cx);
            p.error.clone().or_else(|| p.said.clone())
        }
    };
    let note = match page {
        Page::Keys => match &shell.settings.note {
            Some(note) => (note.clone(), theme::warn()),
            None => (text::KEYS_HINT.into(), theme::dim()),
        },
        _ => (said.unwrap_or_default(), theme::warn()),
    };
    let body = match page {
        Page::Audio => audio(suite, cx),
        Page::Playback => playback(suite, cx),
        Page::NewProjects => new_projects(suite, cx),
        Page::Keys => key_commands(shell, cx),
        Page::Version => version(suite, cx),
        Page::Project => project_page(suite, cx),
    };
    let card = h_flex()
        .id("settings")
        // Pressing on it is not pressing beside it.
        .occlude()
        .items_stretch()
        .w(px(880.))
        .max_w(relative(0.96))
        .h(px(560.))
        .max_h(relative(0.92))
        .overflow_hidden()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(side)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .p_4()
                .gap_3()
                .child(head)
                .child(body)
                .child(
                    div()
                        .h(px(18.))
                        .flex_none()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(note.1)
                        .child(note.0),
                ),
        );
    let suite = suite.clone();
    let over = div()
        .id("settings-over")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::back().opacity(0.7))
        .on_click(move |_, _, cx| suite.press(shut.clone(), cx))
        .child(card);
    Some(over.into_any_element())
}

const PAGES: [(Page, IconName, &str); 5] = [
    (Page::Audio, IconName::AudioLines, text::AUDIO),
    (Page::Playback, IconName::Play, text::PLAYBACK),
    (Page::NewProjects, IconName::FolderPlus, text::NEW_PROJECTS),
    (Page::Keys, IconName::Keyboard, text::KEYS),
    (Page::Version, IconName::Info, text::VERSION),
];

/// One setting: its name, what there is to know about it, and what changes it.
fn setting(name: &str, hint: impl Into<SharedString>, by: impl IntoElement) -> Div {
    let hint = hint.into();
    h_flex()
        .min_h(px(48.))
        .flex_none()
        .py_2()
        .gap_4()
        .border_b_1()
        .border_color(theme::line())
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().text_size(px(13.5)).child(name.to_owned()))
                .when(!hint.is_empty(), |v| {
                    v.child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::dim())
                            .child(hint),
                    )
                }),
        )
        .child(h_flex().flex_none().gap_2().child(by))
}

/// The settings of a page, one under the other.
fn all(id: &'static str, of: Vec<Div>) -> AnyElement {
    v_flex()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .children(of)
        .into_any_element()
}

fn switch(suite: &Suite, id: &'static str, on: bool, make: fn(bool) -> Command) -> Switch {
    let suite = suite.clone();
    Switch::new(id)
        .checked(on)
        .cursor_pointer()
        .on_click(move |on, _, cx| suite.press(make(*on), cx))
}

/// How wide what is chosen from a list is, on every page.
const WIDE: Pixels = px(280.);

fn audio(suite: &Suite, cx: &App) -> AnyElement {
    let s = suite.studio.read(cx);
    let prefs = &s.prefs;
    let to = suite.clone();
    let out = prefs.speakers.clone();
    let out = press::select(
        "speakers",
        out.unwrap_or(text::SYSTEM_OUTPUT.into()),
        WIDE,
        move |menu, _, cx| {
            let wanted = to.studio.read(cx).prefs.speakers.as_deref();
            let all = engine::devices().unwrap_or_default();
            devices(&to, menu, text::SYSTEM_OUTPUT, all, wanted, |name| {
                Command::Speakers { name }
            })
        },
    );
    let test = Command::SpeakersTest;
    let test = act(suite, "speakers-test", text::TEST, "", test)
        .small()
        .tooltip(text::TEST_OUTPUT_HINT);
    let out = h_flex().gap_2().child(test).child(out);
    let to = suite.clone();
    let mic = press::select("settings-mic", mic_name(s), WIDE, move |menu, _, cx| {
        mics(&to, menu, cx)
    });
    // Only what is wrong with it.
    let wrong = s.mic.as_ref().err().cloned().unwrap_or_default();
    let mut rows = vec![
        setting(text::OUTPUT_DEVICE, "", out),
        setting(text::MICROPHONE, wrong, mic),
    ];
    if s.mic.as_ref().is_ok_and(|m| m.channels > 1) {
        let to = suite.clone();
        let now = match prefs.channel {
            Some(n) => text::mic_input(n + 1),
            None => text::VOICE_INPUT.into(),
        };
        let menu = press::select("settings-channel", now, WIDE, move |menu, _, cx| {
            mic_inputs(&to, menu, cx)
        });
        rows.push(setting(text::MIC_CHANNEL, "", menu));
    }
    if s.mic.is_ok() {
        let testing = matches!(s.phase, Phase::Testing(_));
        let hint = if testing { text::TESTING } else { "" };
        let level = div()
            .w(WIDE)
            .h(px(13.))
            .child(views::meter([s.level, s.level]));
        let test = act(suite, "settings-mic-test", text::TEST, "", Command::MicTest)
            .small()
            .tooltip(text::MIC_LEVEL_HINT);
        let by = h_flex().gap_2().child(lit(test, testing)).child(level);
        rows.push(setting(text::MIC_LEVEL, hint, by));
    }
    let open = s.project().filter(|_| suite.part(cx) == Part::Studio);
    if let Some(now) = open.map(|p| p.sample_rate) {
        let to = suite.clone();
        let rate = text::khz(now);
        let rate = press::select("project-rate", rate, WIDE, move |menu, _, _| {
            rate_menu(&to, menu, now, |hz| Command::SampleRate { hz })
        });
        rows.push(setting(text::PROJECT_RATE_AUDIO, "", rate));
    }
    all("settings-audio", rows)
}

fn playback(suite: &Suite, cx: &mut Context<Shell>) -> AnyElement {
    let prefs = &suite.studio.read(cx).prefs;
    let stops = |id, label, on: bool| {
        let b = act(suite, id, label, "", Command::StopReturns { on });
        lit(b.small(), prefs.stop_returns == on)
    };
    let stop = h_flex()
        .gap_2()
        .child(stops("stop-returns", text::STOP_RETURNS, true))
        .child(stops("stop-stays", text::STOP_STAYS, false));
    let hear = switch(suite, "hear-others", prefs.hear_others, |on| {
        Command::HearOthers { on }
    });
    let solo = switch(suite, "solo-selected", prefs.solo_selected, |on| {
        Command::SoloSelected { on }
    });
    let to = suite.clone();
    let now = prefs.count_in;
    let count = press::select("count-in", text::bars(now), WIDE, move |menu, _, _| {
        [0, 1, 2, 4].into_iter().fold(menu, |menu, n| {
            menu.item(pick(
                &to,
                text::bars(n),
                n == now,
                Command::CountIn { bars: n },
            ))
        })
    });
    let place = prefs.instruments();
    let own = prefs.instruments.is_some();
    let folder = folder_of(
        suite,
        ("instruments-usual", "instruments-change"),
        own,
        cx,
        |path| Command::InstrumentsFolder { path },
    );
    let rows = vec![
        setting(text::ON_STOP, "", stop),
        setting(text::SOLO_SELECTED, "", solo),
        setting(text::HEAR, "", hear),
        setting(text::COUNT_IN, "", count),
        setting(
            text::INSTRUMENTS_FOLDER,
            place.display().to_string(),
            folder,
        ),
    ];
    all("settings-playback", rows)
}

/// To choose a folder, and to go back to the usual one.
fn folder_of(
    suite: &Suite,
    (usual, change): (&'static str, &'static str),
    own: bool,
    cx: &mut Context<Shell>,
    set: impl Fn(Option<PathBuf>) -> Command + Copy + 'static,
) -> gpui_kit::Div {
    h_flex()
        .gap_2()
        .when(own, |h| {
            h.child(
                act(suite, usual, text::USUAL, "", set(None))
                    .ghost()
                    .small(),
            )
        })
        .child(
            press::button(change)
                .small()
                .label(text::CHANGE)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask_folder(cx, move |path| set(Some(path)));
                })),
        )
}

fn new_projects(suite: &Suite, cx: &mut Context<Shell>) -> AnyElement {
    let prefs = &suite.studio.read(cx).prefs;
    let (place, own, rate) = (prefs.projects(), prefs.folder.is_some(), prefs.rate);
    let folder = folder_of(suite, ("folder-usual", "folder-change"), own, cx, |path| {
        Command::ProjectsFolder { path }
    });
    let to = suite.clone();
    let rates = press::select("new-rate", text::khz(rate), WIDE, move |menu, _, _| {
        rate_menu(&to, menu, rate, |hz| Command::NewRate { hz })
    });
    let rows = vec![
        setting(text::PROJECTS_FOLDER, place.display().to_string(), folder),
        setting(text::PROJECT_RATE, "", rates),
    ];
    all("settings-new", rows)
}

fn version(suite: &Suite, cx: &App) -> AnyElement {
    let on = suite.studio.read(cx).prefs.look_for_newer;
    let mut rows = vec![setting(
        text::THIS_VERSION,
        "",
        div()
            .text_size(px(13.))
            .text_color(theme::soft())
            .child(update::CURRENT),
    )];
    if cfg!(feature = "update-check") {
        let look = switch(suite, "look-for-newer", on, |on| Command::LookForNewer {
            on,
        });
        rows.push(setting(text::LOOK_FOR_NEWER, "", look));
    }
    if let Some(dir) = auriscope::effects::config_dir() {
        let place = dir.display().to_string();
        let show = press::button("own-files")
            .small()
            .label(text::SHOW_FOLDER)
            .on_click(move |_, _, cx| cx.reveal_path(&dir));
        rows.push(setting(text::OWN_FILES, place, show));
    }
    all("settings-version", rows)
}

fn project_page(suite: &Suite, cx: &App) -> AnyElement {
    let s = suite.studio.read(cx);
    let Some(session) = &s.session else {
        return div().into_any_element();
    };
    let (p, file) = (&session.project, session.file.clone());
    let show = {
        let file = file.clone();
        press::button("project-place")
            .small()
            .label(text::SHOW_FOLDER)
            .on_click(move |_, _, cx| cx.reveal_path(&file))
    };
    let out = |id, label, on: bool| {
        let track = Some(MASTER.to_owned());
        let b = act(suite, id, label, "", Command::TrackStereo { on, track });
        lit(b.small(), p.master.stereo == on)
    };
    let out = h_flex()
        .gap_2()
        .child(out("out-stereo", text::OUT_STEREO, true))
        .child(out("out-mono", text::OUT_MONO, false));
    let ripple = switch(suite, "project-ripple", p.ripple, |on| Command::Ripple {
        on,
    });
    let rows = vec![
        setting(text::PLACE, file.display().to_string(), show),
        setting(text::PROJECT_OUT, "", out),
        setting(text::PROJECT_RIPPLE, "", ripple),
    ];
    all("settings-project", rows)
}

fn key_commands(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let settings = &shell.settings;
    let wanted = settings.find.read(cx).value().trim().to_lowercase();
    let has = |s: &&Shortcut| {
        let keys = || {
            keys::of(s.id)
                .iter()
                .any(|k| keys::shown(k).to_lowercase() == wanted)
        };
        wanted.is_empty() || s.name.to_lowercase().contains(&wanted) || keys()
    };
    let list = Group::ALL.into_iter().filter_map(|g| {
        let all = keys::ALL.iter().filter(|s| s.group == g).filter(has);
        let rows: Vec<_> = all.map(|s| row(s, settings.waiting, cx)).collect();
        let name = div()
            .pt_3()
            .pb_1()
            .px_2()
            .text_size(px(12.))
            .text_color(theme::dim())
            .child(g.name());
        (!rows.is_empty()).then(|| v_flex().flex_none().child(name).children(rows))
    });
    let list: Vec<_> = list.collect();
    let find = h_flex()
        .gap_2()
        .flex_row_reverse()
        .justify_between()
        .when(keys::any_changed(), |h| {
            h.child(
                press::button("keys-reset")
                    .ghost()
                    .small()
                    .label(text::KEYS_RESET)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.settings.forget();
                        keys::reset(None, cx);
                    })),
            )
        })
        .child(div().w(px(240.)).child(Input::new(&settings.find).small()));
    v_flex()
        .flex_1()
        .min_h_0()
        .gap_2()
        .child(find)
        .child(
            v_flex()
                .id("keys")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(list),
        )
        .into_any_element()
}

/// A command, its keys, and what changes them.
fn row(s: &'static Shortcut, waiting: Option<&str>, cx: &mut Context<Shell>) -> AnyElement {
    let id = s.id;
    let waits = waiting == Some(id);
    let caps = keys::of(id).into_iter().map(|key| {
        h_flex()
            .id(format!("{id}-{key}"))
            .gap_1()
            .cursor_pointer()
            .text_color(theme::ink())
            .hover(|d| d.text_color(theme::red()))
            .child(key_cap(format!("{}  ✕", keys::shown(&key))))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.forget();
                keys::take_away(id, &key, cx);
            }))
    });
    let caps: Vec<_> = caps.collect();
    h_flex()
        .id(id)
        .h(px(32.))
        .flex_none()
        .px_2()
        .gap_2()
        .rounded(px(6.))
        .hover(|d| d.bg(theme::raised()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .child(s.name),
        )
        .children(caps)
        .when(waits, |h| {
            h.child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::accent())
                    .child(text::PRESS_KEYS),
            )
        })
        .child(
            press::button(format!("{id}-add"))
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Plus).text_color(theme::soft()))
                .tooltip(text::ADD_KEY)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings.forget();
                    this.settings.waiting = (!waits).then_some(id);
                    this.focus.focus(window, cx);
                    cx.notify();
                })),
        )
        .child(div().w(px(26.)).when(keys::changed(id), |d| {
            d.child(
                press::button(format!("{id}-reset"))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::RotateCcw).text_color(theme::soft()))
                    .tooltip(text::KEY_RESET)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.forget();
                        keys::reset(Some(id), cx);
                    })),
            )
        }))
        .into_any_element()
}
