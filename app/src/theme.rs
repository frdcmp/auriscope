//! Colours by what they are for. No view writes a colour of its own.

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, rgb, rgba};

/// For words, and for numbers and times. Both come with the program, so that it
/// looks the same everywhere.
pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

macro_rules! colours {
    ($($(#[$doc:meta])* $name:ident = $hex:literal;)*) => {
        $($(#[$doc])* pub fn $name() -> Hsla { rgb($hex).into() })*
    };
}

colours! {
    /// Behind the views.
    back = 0x0f1014;
    /// Bars and side panels.
    panel = 0x14151a;
    card = 0x191b21;
    raised = 0x282b34;
    hover = 0x343843;
    line = 0x262932;
    ink = 0xf3f4f7;
    soft = 0xb2b7c3;
    dim = 0x808694;
    /// What is active, and only that.
    accent = 0x6eaafa;
    accent_soft = 0xb9d6ff;
    good = 0x62d08c;
    warn = 0xf5be5a;
    red_soft = 0xffb3b3;
    /// Recording, the playhead, and what is wrong.
    red = 0xf05252;
    on_accent = 0x0b1220;
}

pub fn of([r, g, b]: [u8; 3]) -> Hsla {
    rgb(u32::from_be_bytes([0, r, g, b])).into()
}

/// Halfway to white: the body of a waveform of that colour.
pub fn lighter(c: [u8; 3]) -> Hsla {
    of(c.map(|v| v / 2 + 128))
}

pub fn grid(strong: bool) -> Hsla {
    rgba(if strong { 0xffffff1c } else { 0xffffff0a }).into()
}

/// What something held over the rest leaves dark.
pub fn shade(much: f32) -> Hsla {
    gpui_kit::black().opacity(much)
}

pub fn selection() -> Hsla {
    rgba(0x6eaafa2e).into()
}

pub fn view_box() -> Hsla {
    rgba(0x6eaafa22).into()
}

pub fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(
            [
                include_bytes!("../../assets/fonts/Inter-Regular.ttf").as_slice(),
                include_bytes!("../../assets/fonts/Inter-Medium.ttf").as_slice(),
                include_bytes!("../../assets/fonts/Inter-SemiBold.ttf").as_slice(),
                include_bytes!("../../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf")
                    .as_slice(),
            ]
            .map(Into::into)
            .into(),
        )
        .ok();
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        t.font_family = SANS.into();
        t.mono_font_family = MONO.into();
        t.font_size = px(14.);
        t.radius = px(6.);
        t.radius_lg = px(10.);
        let c = &mut t.colors;
        c.background = back();
        c.foreground = ink();
        c.muted = raised();
        c.muted_foreground = dim();
        c.border = line();
        c.title_bar = panel();
        c.title_bar_border = line();
        c.primary = accent();
        c.primary_hover = accent_soft();
        c.primary_active = accent();
        c.primary_foreground = on_accent();
        c.button_primary = accent();
        c.button_primary_hover = accent_soft();
        c.button_primary_active = accent();
        c.button_primary_foreground = on_accent();
        c.secondary = raised();
        c.secondary_hover = hover();
        c.secondary_active = hover();
        c.secondary_foreground = ink();
        c.accent = raised();
        c.accent_foreground = ink();
        c.slider_bar = accent();
        c.slider_thumb = ink();
        c.switch = raised();
        c.ring = accent();
        c.tab_bar_segmented = back();
        c.tab_active = raised();
        c.tab_active_foreground = ink();
        c.tab_foreground = dim();
        c.popover = card();
        c.popover_foreground = ink();
    });
}
