//! The pictures of the amps and cabinets that come with Auriscope: the real
//! thing, as somebody photographed it. Not every one has a picture.
//! `assets/gear/CREDITS.md` says whose each is.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use auriscope::effects::{Effect, gear};
use gpui_kit::RenderImage;

/// How tall a picture is in the window of an effect, with the room under it.
/// One with no picture has its name there.
pub const PICTURE: f32 = 152.0;

macro_rules! pictures {
    ($(($kind:literal, $name:literal, $file:literal)),* $(,)?) => {
        /// The effect, the name of the amp or cabinet, and its picture.
        static PICTURES: &[(&str, &str, &[u8])] = &[$((
            $kind,
            $name,
            include_bytes!(concat!("../../assets/gear/pictures/", $file, ".jpg")),
        )),*];
    };
}
pictures!(
    ("amp", "Fender Twin Reverb", "amps/Fender Twin Reverb"),
    ("amp", "Marshall JCM2000 Clean", "amps/Marshall JCM2000"),
    ("amp", "Marshall JCM2000 Crunch", "amps/Marshall JCM2000"),
    ("amp", "Marshall JCM900", "amps/Marshall JCM900"),
    ("amp", "Marshall JVM", "amps/Marshall JVM"),
    ("amp", "Sovtek MIG-50", "amps/Sovtek MIG-50"),
    ("cabinet", "Twin", "cabinets/Twin"),
    ("cabinet", "Marshall", "cabinets/Marshall"),
    ("cabinet", "4x12", "cabinets/Marshall"),
);

type Shown = LazyLock<Mutex<HashMap<usize, Option<Arc<RenderImage>>>>>;
static SHOWN: Shown = Shown::new(Default::default);

fn of(e: &Effect) -> Option<usize> {
    let name = e.files.first()?.strip_prefix(gear::OURS)?;
    PICTURES
        .iter()
        .position(|p| (p.0, p.1) == (e.kind.key, name))
}

/// The picture of what an effect works with.
pub fn picture(e: &Effect) -> Option<Arc<RenderImage>> {
    let at = of(e)?;
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let read = || {
        let mut picture = image::load_from_memory(PICTURES[at].2).ok()?.into_rgba8();
        // As the screen wants them: blue first.
        picture.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
    };
    shown.entry(at).or_insert_with(read).clone()
}
