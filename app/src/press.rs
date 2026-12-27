//! What can be pressed says so: over it the pointer is a hand. The library's
//! buttons and menus leave it an arrow.

use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Side, Sizable as _};
use gpui_kit::{
    Anchor, Context, ElementId, IntoElement, Pixels, SharedString, Styled as _, Window, px,
};

pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

/// Every menu of a button opens here: under it, along its left edge, with the ticks
/// at the right. `Side::Right` is for a button at the right end of a window: there
/// the right edges are in line.
pub fn menu(
    button: Button,
    along: Side,
    make: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    let anchor = match along {
        Side::Left => Anchor::TopLeft,
        Side::Right => Anchor::TopRight,
    };
    button.dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
        make(menu.check_side(Side::Right).min_w(px(180.)), window, cx)
    })
}

/// One thing out of many: what is chosen, and a list as wide as it with the others.
pub fn select(
    id: impl Into<ElementId>,
    now: impl Into<SharedString>,
    wide: Pixels,
    make: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl IntoElement {
    let button = button(id).small().w(wide).label(now).dropdown_caret(true);
    menu(button, Side::Left, move |menu, window, cx| {
        make(menu.min_w(wide).max_w(wide), window, cx)
    })
}

/// Over a whole row of a menu, and nothing to see: a row has no pointer of its own,
/// and takes one from its icon. Each row of a menu needs it, or those without are
/// set apart by the room for theirs.
pub fn over(yes: bool) -> Icon {
    let icon = Icon::empty().absolute().inset_0().size_full();
    if yes { icon.cursor_pointer() } else { icon }
}

/// Of a menu; when it is not `yes`, it can't be chosen.
pub fn item(label: impl Into<SharedString>, yes: bool) -> PopupMenuItem {
    PopupMenuItem::new(label).disabled(!yes).icon(over(yes))
}
