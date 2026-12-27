//! How the project was: the versions somebody kept, the backups that are made by
//! themselves, and going back to one.

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, relative, uniform_list,
};

use crate::control::Command;
use crate::side::choice;
use crate::window::Shell;
use crate::{press, text, theme};

const ROW: f32 = 44.0;

impl Shell {
    /// Keeps a version, with the note that was written.
    pub fn save_version(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        let note = self.note.read(cx).value().trim().to_string();
        self.note.update(cx, |n, cx| n.set_value("", window, cx));
        self.run(Command::SaveVersion { note }, cx);
    }
}

pub fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let s = shell.studio.read(cx);
    if !s.history_open {
        return None;
    }
    let all = s.kept.clone();
    let suite = shell.suite.clone();
    let shut = Command::HistoryPanel { on: false };
    let head = h_flex()
        .justify_between()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::HISTORY),
        )
        .child(choice(&suite, "history-shut", "✕", false, shut.clone()).ghost());
    let new = h_flex()
        .gap_2()
        .child(div().flex_1().child(Input::new(&shell.note)))
        .child(
            press::button("save-version")
                .primary()
                .label(text::SAVE_VERSION)
                .on_click(cx.listener(|this, _, window, cx| this.save_version(window, cx))),
        );
    let to = suite.clone();
    let list = uniform_list("history", all.len(), move |range, _, _| {
        let row =
            |i: usize| {
                let k = &all[i];
                let (suite, name) = (to.clone(), k.name.clone());
                let (title, colour) = match (k.version, k.note.as_str()) {
                    (true, "") => (k.name.clone(), theme::ink()),
                    (true, note) => (note.to_owned(), theme::ink()),
                    (false, note) => (note.to_owned(), theme::soft()),
                };
                let under = match (k.version, k.note.is_empty()) {
                    (true, false) => format!("{}   {}", k.at, k.name),
                    _ => k.at.clone(),
                };
                h_flex()
                    .h(px(ROW))
                    .w_full()
                    .px_3()
                    .gap_3()
                    .child(div().w(px(4.)).h(px(24.)).rounded(px(2.)).flex_none().bg(
                        match k.version {
                            true => theme::accent(),
                            false => theme::raised(),
                        },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.5))
                                    .text_color(colour)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(theme::MONO)
                                    .text_size(px(11.5))
                                    .text_color(theme::dim())
                                    .child(under),
                            ),
                    )
                    .child(
                        press::button(("back-to", i))
                            .small()
                            .label(text::GO_BACK)
                            .on_click(move |_, _, cx| {
                                let name = name.clone();
                                suite.press(Command::GoBack { name }, cx);
                            }),
                    )
            };
        range.map(row).collect::<Vec<_>>()
    });
    let press =
        move |_: &gpui_kit::ClickEvent, _: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            suite.press(shut.clone(), cx);
        };
    let card = v_flex()
        .occlude()
        .w(px(560.))
        .h(relative(0.8))
        .max_h(px(620.))
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(head)
        .child(new)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .rounded(px(6.))
                .border_1()
                .border_color(theme::line())
                .bg(theme::back())
                .child(list.size_full()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(theme::dim())
                .child(text::HISTORY_HINT),
        );
    Some(
        div()
            .id("history-over")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::back().opacity(0.7))
            .on_click(press)
            .child(card)
            .into_any_element(),
    )
}
