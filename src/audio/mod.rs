//! Decoding and playback.

pub mod decoder;
pub mod encode;
pub mod engine;
pub mod input;
pub mod riff;

pub use decoder::{DecodedAudio, FileInfo, decode_file, length_secs};
pub use encode::{Bits, Format, Quality};
pub use engine::{Engine, Shared, Source, at_rate};
pub use riff::WavHeader;

/// The sound servers among a list of devices, best first; none but on Linux.
///
/// On a Linux desktop PipeWire or PulseAudio is what knows which speakers and
/// which microphone the person chose. ALSA's own default may go past them, to
/// a card that is busy or has nothing plugged in.
fn servers<E>(devices: Result<impl Iterator<Item = cpal::Device>, E>) -> Vec<cpal::Device> {
    use cpal::traits::DeviceTrait;
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let rank = |d: &cpal::Device| match d.description().ok()?.name() {
        "PipeWire Sound Server" => Some(0),
        "PulseAudio Sound Server" => Some(1),
        _ => None,
    };
    let mut found: Vec<_> = devices
        .into_iter()
        .flatten()
        .filter_map(|d| Some((rank(&d)?, d)))
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, d)| d).collect()
}
