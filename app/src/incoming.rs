//! What a spreadsheet would change, before it does.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use crate::control::Command;
use crate::studio::Studio;
use crate::suite::Suite;
use crate::{text, theme};

/// Of each kind, no more names than these.
const NAMES: usize = 6;

pub fn panel(s: &Studio, suite: &Suite) -> Option<AnyElement> {
    let of = s.incoming.as_ref()?;
    let out = &of.outcome;
    let name = of.sheet.file_name().unwrap_or_default().to_string_lossy();
    let button = |id, label, yes: bool| {
        let suite = suite.clone();
        let command = Command::TakeLines { yes };
        Button::new(id)
            .label(label)
            .on_click(move |_, _, cx| suite.press(command.clone(), cx))
    };
    let kinds = [
        (text::LINES_CHANGED, &out.changed, theme::accent()),
        (text::LINES_NEW, &out.new, theme::good()),
        (text::LINES_GONE, &out.gone, theme::dim()),
        (text::REFERENCES_LOST, &out.lost, theme::warn()),
    ];
    let kinds = kinds.into_iter().filter(|k| !k.1.is_empty());
    let card = v_flex()
        .occlude()
        .w(px(480.))
        .p_5()
        .gap_4()
        .rounded(px(12.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::panel())
        .shadow_lg()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text::take_lines(&name)),
        )
        .children(kinds.map(|(what, names, colour)| kind(what, names, colour)))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(theme::dim())
                .child(text::LINES_KEPT),
        )
        .child(
            h_flex()
                .justify_end()
                .gap_2()
                .child(button("lines-no", text::CANCEL, false).ghost())
                .child(button("lines-yes", text::IMPORT, true).primary()),
        );
    Some(
        div()
            .id("incoming")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::back().opacity(0.7))
            .on_click(|_, _, _| {})
            .child(card)
            .into_any_element(),
    )
}

fn kind(what: &str, names: &[String], colour: Hsla) -> impl IntoElement {
    let more = names.len().saturating_sub(NAMES);
    let mut shown = names[..names.len() - more].join("\n");
    if more > 0 {
        shown += &format!("\n{}", text::and_more(more));
    }
    h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(34.))
                .flex_none()
                .text_size(px(16.))
                .text_color(colour)
                .font_weight(FontWeight::SEMIBOLD)
                .child(names.len().to_string()),
        )
        .child(
            v_flex()
                .min_w_0()
                .gap_1()
                .text_size(px(13.))
                .child(what.to_owned())
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(theme::dim())
                        .child(shown),
                ),
        )
}
