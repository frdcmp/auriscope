//! The effects there are, to choose one: written, by its group, or by the
//! arrows. It opens where it was asked for, with the keys in its field.

use auriscope::effects::{Effect, Group, Kind, TABLE};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Point, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored, deferred, div,
    point, px,
};

use crate::control::{Command, Part};
use crate::window::Shell;
use crate::{text, theme};

const WIDE: f32 = 500.0;
const HIGH: f32 = 400.0;

pub struct Adding {
    /// Where it was asked for.
    at: Point<Pixels>,
    /// Those that need the whole sound can't go on the master.
    master: bool,
    input: Entity<InputState>,
    group: Option<Group>,
    /// Which of those that are shown Enter takes.
    now: usize,
    list: ScrollHandle,
    _heard: [Subscription; 2],
}

/// How well what is written says an effect: 0 is best. Every word of it is to
/// be somewhere in what is known of the effect.
fn says(kind: &Kind, written: &str) -> Option<usize> {
    let label = kind.label.to_lowercase();
    let all = format!("{label} {} {} {}", kind.key, kind.about, kind.group.label());
    let all = all.to_lowercase();
    let words: Vec<_> = written.split_whitespace().map(str::to_lowercase).collect();
    if !words.iter().all(|w| all.contains(w)) {
        return None;
    }
    let first = words.first().map_or("", String::as_str);
    Some(match () {
        () if label.starts_with(first) || kind.key.starts_with(first) => 0,
        () if label.contains(first) => 1,
        () => 2,
    })
}

/// Those to show, in their order: group after group, or the nearest to what is
/// written first.
fn found(written: &str, group: Option<Group>) -> Vec<&'static Kind> {
    let here = TABLE.iter().filter(|k| group.is_none_or(|g| g == k.group));
    let mut all: Vec<_> = here.filter_map(|k| Some((says(k, written)?, k))).collect();
    match written.trim().is_empty() {
        true => all.sort_by_key(|(_, k)| k.group),
        false => all.sort_by_key(|(near, _)| *near),
    }
    all.into_iter().map(|(_, k)| k).collect()
}

impl Adding {
    fn found(&self, cx: &gpui_kit::App) -> Vec<&'static Kind> {
        found(&self.input.read(cx).value(), self.group)
    }

    fn fits(&self, kind: &'static Kind) -> bool {
        !self.master || !Effect::new(kind).whole()
    }

    /// The next one that can be taken, or the one before.
    fn go(&mut self, down: bool, all: &[&'static Kind]) {
        let next = match down {
            true => (self.now + 1..all.len()).find(|i| self.fits(all[*i])),
            false => (0..self.now.min(all.len()))
                .rev()
                .find(|i| self.fits(all[*i])),
        };
        self.now = next.unwrap_or(self.now);
        self.list.scroll_to_item(self.now);
    }

    fn first(&mut self, all: &[&'static Kind]) {
        self.now = all.iter().position(|k| self.fits(k)).unwrap_or(0);
        self.list.scroll_to_item(0);
    }
}

impl Shell {
    pub fn ask_effect(
        &mut self,
        at: Point<Pixels>,
        master: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(text::FIND_EFFECT));
        input.update(cx, |i, cx| i.focus(window, cx));
        let written = cx.subscribe(&input, |this, input, e: &InputEvent, cx| {
            if let (InputEvent::Change, Some(a)) = (e, &mut this.adding) {
                // What is written is looked for in all of them.
                if !input.read(cx).value().is_empty() {
                    a.group = None;
                }
                let all = a.found(cx);
                a.first(&all);
                cx.notify();
            }
        });
        // Before the field has them: there they would move in the text.
        let (shell, here) = (cx.entity().downgrade(), window.window_handle());
        let keys = cx.intercept_keystrokes(move |e, window, cx| {
            if window.window_handle() != here {
                return;
            }
            let ours = shell.update(cx, |this, cx| this.adding_key(&e.keystroke.key, window, cx));
            if ours.unwrap_or(false) {
                cx.stop_propagation();
            }
        });
        let mut new = Adding {
            at,
            master,
            input,
            group: None,
            now: 0,
            list: ScrollHandle::new(),
            _heard: [written, keys],
        };
        new.first(&found("", None));
        self.adding = Some(new);
        cx.notify();
    }

    /// Whether the key was for the list.
    fn adding_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(a) = &mut self.adding else {
            return false;
        };
        let all = a.found(cx);
        match key {
            "up" | "down" => a.go(key == "down", &all),
            "enter" => {
                if let Some(kind) = all.get(a.now).filter(|k| a.fits(k)) {
                    self.add_effect(kind, window, cx);
                }
            }
            "escape" => self.no_effect(window, cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn no_effect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn add_effect(&mut self, kind: &'static Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.no_effect(window, cx);
        let suite = self.suite.clone();
        // The commands may change this window too.
        cx.defer(move |cx| {
            let kind = kind.key.to_owned();
            match suite.run(Command::AddEffect { kind }, cx) {
                Err(e) => suite.complain(&e, cx),
                // By hand it is to be turned at once.
                Ok(()) if suite.part(cx) == Part::Studio => {
                    let last = suite.studio.read(cx).racked().map(|r| r.1.len());
                    suite.press(Command::ShowEffect { number: last }, cx);
                }
                Ok(()) => {}
            }
        });
    }
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let a = shell.adding.as_ref()?;
    let written = !a.input.read(cx).value().trim().is_empty();
    let all = a.found(cx);
    let group = |group: Option<Group>| {
        let on = a.group == group;
        let many = found("", group).len();
        h_flex()
            .id(SharedString::from(format!("group-{group:?}")))
            .h(px(28.))
            .px_2()
            .gap_2()
            .justify_between()
            .rounded(px(5.))
            .text_size(px(13.))
            .cursor_pointer()
            .map(|d| match on {
                true => d.bg(theme::accent().opacity(0.20)),
                false => d.hover(|d| d.bg(theme::card())),
            })
            .child(group.map_or(text::ALL, Group::label))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme::dim())
                    .child(many.to_string()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(a) = &mut this.adding {
                    a.group = group;
                    a.input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    a.first(&found("", group));
                    cx.notify();
                }
            }))
    };
    let groups: Vec<_> = std::iter::once(None)
        .chain(Group::ALL.map(Some))
        .map(group)
        .collect();
    let rows = all.iter().enumerate().map(|(i, kind)| {
        let kind: &'static Kind = kind;
        let fits = a.fits(kind);
        // Its group is over the first of it, when they are group after group.
        let new = i == 0 || all[i - 1].group != kind.group;
        let title = (a.group.is_none() && !written && new).then(|| {
            div()
                .px_2()
                .pt(px(if i == 0 { 2. } else { 10. }))
                .pb_1()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::dim())
                .child(kind.group.label())
        });
        let row = v_flex()
            .id(kind.key)
            .px_2()
            .py_1()
            .rounded(px(5.))
            .when(i == a.now && fits, |d| d.bg(theme::accent().opacity(0.20)))
            .child(div().text_size(px(13.5)).child(kind.label))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::dim())
                    .child(if fits {
                        kind.about
                    } else {
                        text::NOT_ON_MASTER
                    }),
            )
            .map(|d| match fits {
                false => d.opacity(0.45),
                true => d
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(a) = this.adding.as_mut().filter(|a| a.now != i) {
                            a.now = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.add_effect(kind, window, cx);
                    })),
            });
        v_flex().flex_none().children(title).child(row)
    });
    let none = all.is_empty().then(|| {
        div()
            .p_3()
            .text_size(px(13.))
            .text_color(theme::dim())
            .child(text::NO_SUCH_EFFECT)
    });
    let card = v_flex()
        .id("adding")
        .occlude()
        .w(px(WIDE))
        .h(px(HIGH))
        .rounded(px(10.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div().p_2().border_b_1().border_color(theme::line()).child(
                Input::new(&a.input)
                    .appearance(false)
                    .small()
                    .prefix(Icon::new(IconName::Search).small()),
            ),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .child(
                    v_flex()
                        .w(px(164.))
                        .flex_none()
                        .p_2()
                        .gap_0p5()
                        .border_r_1()
                        .border_color(theme::line())
                        .children(groups),
                )
                .child(
                    v_flex()
                        .id("adding-list")
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .overflow_y_scroll()
                        .track_scroll(&a.list)
                        .children(rows)
                        .children(none),
                ),
        );
    let near = anchored()
        // Under what was pressed, that stays in sight.
        .position(a.at + point(px(-12.), px(16.)))
        .snap_to_window_with_margin(px(8.))
        .child(card);
    // Pressing beside it only closes it.
    let over = div()
        .id("adding-over")
        .absolute()
        .inset_0()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                // Or the press takes the keys again.
                window.prevent_default();
                this.no_effect(window, cx);
            }),
        )
        .child(near);
    Some(deferred(over).with_priority(1).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(written: &str, group: Option<Group>) -> Vec<&'static str> {
        found(written, group).iter().map(|k| k.key).collect()
    }

    #[test]
    fn an_effect_is_found_by_name_by_group_and_by_what_it_does() {
        assert_eq!(keys("", None).len(), TABLE.len());
        assert_eq!(keys("REV", None)[..2], ["reverb", "reverse"]);
        assert_eq!(keys("eq", None)[0], "eq");
        assert_eq!(keys("cave", None), ["reverb"]);
        assert_eq!(keys("echo", None)[0], "delay");
        assert!(keys("pitch", None).starts_with(&["pitch"]));
        assert!(keys("nothing like it", None).is_empty());
        assert_eq!(keys("", Some(Group::Space)), ["delay", "reverb"]);
        // Each group has some, and all of them are in one.
        let all: usize = Group::ALL.map(|g| keys("", Some(g)).len()).iter().sum();
        assert_eq!(all, TABLE.len());
        assert!(Group::ALL.iter().all(|g| !keys("", Some(*g)).is_empty()));
    }
}
