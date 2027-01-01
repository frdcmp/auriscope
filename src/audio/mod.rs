//! Decoding and playback.

use cpal::Device;
use cpal::traits::DeviceTrait as _;

pub mod decoder;
pub mod encode;
pub mod engine;
pub mod input;
pub mod load;
pub mod monitor;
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
fn servers(devices: &[Device]) -> Vec<Device> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    ["PipeWire Sound Server", "PulseAudio Sound Server"]
        .iter()
        .filter_map(|n| devices.iter().position(|d| name_of(d) == *n))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|i| devices[i].clone())
        .collect()
}

/// The frames the system is asked to take or give at once where what is played
/// is heard at once: the fewer, the sooner.
const PERIOD: u32 = 128;

/// As few frames at once as [`PERIOD`], where the device says it can; else as
/// many as it likes.
fn soon(cfg: &cpal::SupportedStreamConfig) -> cpal::BufferSize {
    match cfg.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } if (*min..=*max).contains(&PERIOD) => {
            cpal::BufferSize::Fixed(PERIOD)
        }
        _ => cpal::BufferSize::Default,
    }
}

fn name_of(device: &Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "unknown device".into())
}

/// ALSA lists its plugins among the devices; no sound goes in or out of them.
fn is_plugin(device: &Device) -> bool {
    const NOT: [&str; 6] = [
        "Discard all",
        "Rate Converter",
        "Plugin ",
        "Open Sound System",
        "JACK Audio",
        " Sound Server",
    ];
    let name = name_of(device);
    cfg!(target_os = "linux")
        && (NOT.iter().any(|n| name.contains(n))
            || device
                .id()
                .is_ok_and(|id| id.id().starts_with("usbstream:")))
}

/// What a person can choose among.
fn names(devices: impl Iterator<Item = Device>) -> Vec<String> {
    let mut names: Vec<_> = devices
        .filter(|d| !is_plugin(d))
        .map(|d| name_of(&d))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The devices to try, best first: those whose name contains `name`, whatever the
/// case, or without one the system's.
fn wanted(
    devices: impl Iterator<Item = Device>,
    usual: Option<Device>,
    name: Option<&str>,
) -> Vec<Device> {
    let mut all: Vec<_> = devices.collect();
    let Some(name) = name else {
        let mut found = servers(&all);
        found.extend(usual);
        return found;
    };
    let part = name.to_lowercase();
    all.retain(|d| name_of(d).to_lowercase().contains(&part));
    // The very name first: another's may contain it.
    all.sort_by_key(|d| name_of(d) != name);
    all
}
