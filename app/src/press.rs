//! What can be pressed says so: over it the pointer is a hand. The library's
//! buttons and menus leave it an arrow.

use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{ElementId, SharedString, Styled as _};

pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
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
