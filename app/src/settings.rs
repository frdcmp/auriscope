//! The settings: what a stop does, and the key commands.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, KeystrokeEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, relative,
};

use crate::control::Command;
use crate::keys::{self, Group, Shortcut};
use crate::stage::{key_cap, lit};
use crate::window::Shell;
use crate::{press, text, theme};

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
    if !shell.suite.player.read(cx).settings {
        return None;
    }
    let returns = shell.studio.read(cx).prefs.stop_returns;
    let press = |command: Command| {
        let suite = shell.suite.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
            suite.press(command.clone(), cx);
        }
    };
    let shut = Command::Settings { on: false };
    let head = h_flex()
        .justify_between()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::SETTINGS),
        )
        .child(
            press::button("settings-shut")
                .ghost()
                .small()
                .label("✕")
                .on_click(press(shut.clone())),
        );
    let choice = |id, label, on: bool| {
        let b = press::button(id).small().label(label);
        lit(b, returns == on).on_click(press(Command::StopReturns { on }))
    };
    let stop = h_flex()
        .gap_2()
        .child(div().w(px(120.)).flex_none().child(text::ON_STOP))
        .child(choice("stop-returns", text::STOP_RETURNS, true))
        .child(choice("stop-stays", text::STOP_STAYS, false));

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
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::KEYS),
        )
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
        .child(div().w(px(220.)).child(Input::new(&settings.find).small()));
    let card = v_flex()
        .id("settings")
        // Pressing on it is not pressing beside it.
        .occlude()
        .w(px(720.))
        .max_w(relative(0.96))
        .h(relative(0.9))
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(head)
        .child(stop)
        .child(find)
        .child(
            v_flex()
                .id("keys")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(list),
        )
        .child(
            div()
                .h(px(18.))
                .flex_none()
                .text_size(px(12.5))
                .text_color(match settings.note {
                    Some(_) => theme::warn(),
                    None => theme::dim(),
                })
                .child(settings.note.clone().unwrap_or(text::KEYS_HINT.into())),
        );
    let over = div()
        .id("settings-over")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::back().opacity(0.7))
        .on_click(press(shut))
        .child(card);
    Some(over.into_any_element())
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
