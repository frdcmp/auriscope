//! The rabbit of Auriscope, drawn pixel by pixel as the other apps of its family have
//! their animal. The same one, on its tile, is in `assets` for the icon.

use gpui_kit::{
    App, Bounds, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce, Styled as _, Window,
    canvas, div, fill, point, px, rgb, size,
};

/// A letter a pixel.
const RABBIT: [&str; 12] = [
    "...W......W...",
    "..WPW....WPW..",
    "..WPW....WPW..",
    "..WPWKKKKWPW..",
    ".KKWWWWWWWWKK.",
    "CCWWWWWWWWWWCC",
    "CCWYHWWWWYHWCC",
    "CCWYYWNNWYYWCC",
    ".WPPWWWWWWPPW.",
    "..WWWWWWWWWW..",
    ".SSWWWWWWWWSS.",
    "..PPP....PPP..",
];

fn colour(letter: u8) -> Option<Hsla> {
    let hex = match letter {
        b'W' => 0xf4ece2,
        b'S' => 0xcfc2b4,
        b'P' => 0xf2a7a0,
        b'Y' => 0x1d1a1f,
        b'H' => 0xffffff,
        b'N' => 0xc96f6a,
        b'K' => 0x8d93a3,
        b'C' => 0xff6f5a,
        _ => return None,
    };
    Some(rgb(hex).into())
}

/// The rabbit, about as wide as asked for.
#[derive(IntoElement)]
pub struct Logo(pub f32);

impl RenderOnce for Logo {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (wide, high) = (RABBIT[0].len() as f32, RABBIT.len() as f32);
        // Each of its pixels is a whole number of the screen's.
        let scale = window.scale_factor();
        let dot = (self.0 * scale / wide).round().max(1.0) / scale;
        let drawn = canvas(
            |_, _, _| (),
            move |b: Bounds<Pixels>, (), window, _| {
                let whole = |v: Pixels| px((f32::from(v) * scale).round() / scale);
                let from = point(whole(b.origin.x), whole(b.origin.y));
                for (y, row) in RABBIT.iter().enumerate() {
                    for (x, letter) in row.bytes().enumerate() {
                        let Some(ink) = colour(letter) else { continue };
                        let at = from + point(px(x as f32 * dot), px(y as f32 * dot));
                        let dot = Bounds::new(at, size(px(dot), px(dot)));
                        window.paint_quad(fill(dot, ink));
                    }
                }
            },
        );
        div()
            .flex_none()
            .w(px(wide * dot))
            .h(px(high * dot))
            .child(drawn.size_full())
    }
}
