//! Writing sound files, in the formats a person or a game asks for.

use std::num::{NonZeroU8, NonZeroU32};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use serde::{Deserialize, Serialize};

use super::decoder::{write_wav_f32, write_wav_i16, write_wav_i24};

/// What a finished file can be. Its name says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Wav,
    Mp3,
    Flac,
    Ogg,
}

/// Endings that are sounds, and that we can't write.
const OTHERS: [&str; 9] = [
    "aac", "aif", "aiff", "alac", "ape", "caf", "m4a", "opus", "wma",
];

impl Format {
    pub const ALL: [Self; 4] = [Self::Wav, Self::Mp3, Self::Flac, Self::Ogg];

    pub fn ending(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
        }
    }

    fn of(ending: &str) -> Option<Self> {
        let is = |f: &Self| f.ending().eq_ignore_ascii_case(ending);
        Self::ALL.into_iter().find(is)
    }

    /// A name and its format, if it ends with one: `ORC/Die.mp3`. A dot may
    /// also be just a part of the name.
    pub fn split(name: &str) -> Result<(&str, Option<Self>)> {
        let Some((stem, ending)) = name.rsplit_once('.') else {
            return Ok((name, None));
        };
        if OTHERS.iter().any(|o| o.eq_ignore_ascii_case(ending)) {
            bail!("“{name}”: a file can be .wav, .mp3, .flac or .ogg");
        }
        Ok(match Self::of(ending) {
            Some(format) => (stem, Some(format)),
            None => (name, None),
        })
    }

    pub fn of_file(path: &Path) -> Result<Self> {
        let ending = path.extension().unwrap_or_default().to_string_lossy();
        Self::of(&ending)
            .ok_or_else(|| anyhow!("{}: it can be .wav, .mp3, .flac or .ogg", path.display()))
    }
}

/// How exact a WAV or a FLAC is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Bits {
    #[default]
    #[serde(rename = "16")]
    B16,
    #[serde(rename = "24")]
    B24,
    /// Floating point; only in a WAV.
    #[serde(rename = "32f")]
    F32,
}

/// How good an MP3 or an OGG is, for the room it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    #[default]
    Best,
    Good,
    Small,
}

/// Writes a sound in the format of the file's name.
pub fn write(
    path: &Path,
    rate: u32,
    channels: &[Vec<f32>],
    bits: Bits,
    quality: Quality,
) -> Result<()> {
    if channels.first().is_none_or(Vec::is_empty) {
        bail!("there is no sound to write");
    }
    let bytes = match (Format::of_file(path)?, bits) {
        (Format::Wav, Bits::B16) => return write_wav_i16(path, rate, channels),
        (Format::Wav, Bits::B24) => return write_wav_i24(path, rate, channels),
        (Format::Wav, Bits::F32) => return write_wav_f32(path, rate, channels),
        (Format::Mp3, _) => mp3(rate, channels, quality)?,
        (Format::Flac, Bits::B16) => flac(rate, channels, 16)?,
        (Format::Flac, _) => flac(rate, channels, 24)?,
        (Format::Ogg, _) => ogg(rate, channels, quality)?,
    };
    std::fs::write(path, bytes)?;
    Ok(())
}

fn mp3(rate: u32, channels: &[Vec<f32>], quality: Quality) -> Result<Vec<u8>> {
    use mp3lame_encoder::{Builder, DualPcm, FlushGap, MonoPcm, Quality, VbrMode};
    let e = |e| anyhow!("mp3: {e}");
    let mut lame = Builder::new().context("mp3: no memory")?;
    lame.set_num_channels(channels.len().min(255) as u8)
        .map_err(e)?;
    lame.set_sample_rate(rate).map_err(e)?;
    // The format goes no higher.
    lame.set_output_sample_rate(NonZeroU32::new(rate.min(48_000)))
        .map_err(e)?;
    lame.set_quality(Quality::NearBest).map_err(e)?;
    lame.set_vbr_mode(VbrMode::Mtrh).map_err(e)?;
    lame.set_vbr_quality(match quality {
        self::Quality::Best => Quality::Best,
        self::Quality::Good => Quality::NearBest,
        self::Quality::Small => Quality::Good,
    })
    .map_err(e)?;
    lame.set_to_write_vbr_tag(true).map_err(e)?;
    let mut lame = lame.build().map_err(e)?;

    let frames = channels[0].len();
    let mut out = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(frames));
    match channels {
        [one] => lame.encode_to_vec(MonoPcm(one.as_slice()), &mut out),
        [left, right] => lame.encode_to_vec(DualPcm { left, right }, &mut out),
        _ => bail!("mp3: one or two channels, not {}", channels.len()),
    }
    .map_err(|e| anyhow!("mp3: {e}"))?;
    out.reserve(mp3lame_encoder::max_required_buffer_size(0));
    lame.flush_to_vec::<FlushGap>(&mut out)
        .map_err(|e| anyhow!("mp3: {e}"))?;
    // The first frame says how long the sound is, and what to leave out at its
    // ends: players and loops need it. It is known only now.
    let mut whole = Vec::with_capacity(lame.lame_tag_size() + out.len());
    lame.lame_tag_encode_to_vec(&mut whole);
    whole.extend(out);
    Ok(whole)
}

fn flac(rate: u32, channels: &[Vec<f32>], bits: usize) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let top = f64::from((1i32 << (bits - 1)) - 1);
    let mut samples = Vec::with_capacity(channels[0].len() * channels.len());
    for i in 0..channels[0].len() {
        for ch in channels {
            samples.push((f64::from(ch[i].clamp(-1.0, 1.0)) * top).round() as i32);
        }
    }
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| anyhow!("flac: {e}"))?;
    let source =
        flacenc::source::MemSource::from_samples(&samples, channels.len(), bits, rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow!("flac: {e}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow!("flac: {e}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // The header gives the smallest block and the largest. The library counts
    // the last one, always short, and then a decoder believes that the blocks
    // vary: the format says to leave it out. They are at 8 and 10.
    if let Some(sizes) = bytes.get_mut(8..12) {
        sizes.copy_within(2..4, 0);
    }
    Ok(bytes)
}

fn ogg(rate: u32, channels: &[Vec<f32>], quality: Quality) -> Result<Vec<u8>> {
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let (Some(hz), Some(n)) = (
        NonZeroU32::new(rate),
        u8::try_from(channels.len()).ok().and_then(NonZeroU8::new),
    ) else {
        bail!("ogg: {} channels at {rate} Hz", channels.len());
    };
    let mut out = Vec::new();
    let mut builder = VorbisEncoderBuilder::new(hz, n, &mut out)?;
    builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
        target_quality: match quality {
            Quality::Best => 0.7,
            Quality::Good => 0.5,
            Quality::Small => 0.2,
        },
    });
    let mut vorbis = builder.build()?;
    // In pieces: a long sound in one go needs as much memory again.
    let frames = channels[0].len();
    for at in (0..frames).step_by(4096) {
        let block: Vec<&[f32]> = channels
            .iter()
            .map(|c| &c[at..(at + 4096).min(frames)])
            .collect();
        vorbis.encode_audio_block(&block)?;
    }
    vorbis.finish()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_comes_back_as_it_was() {
        let dir = std::env::temp_dir().join(format!("auriscope-encode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (rate, n) in [(48_000, 1), (44_100, 2), (96_000, 1), (22_050, 2)] {
            // Not a whole number of blocks, and a tone each side can be told by.
            let tone = |hz: f32| -> Vec<f32> {
                (0..rate as usize * 3 / 2 + 123)
                    .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.5)
                    .collect()
            };
            let sound: Vec<Vec<f32>> = (0..n).map(|c| tone(440.0 + 220.0 * c as f32)).collect();
            let small = [
                (Format::Wav, Bits::B24, Quality::Best),
                (Format::Wav, Bits::F32, Quality::Best),
                (Format::Flac, Bits::B24, Quality::Best),
                (Format::Mp3, Bits::B16, Quality::Small),
                (Format::Ogg, Bits::B16, Quality::Small),
            ];
            let usual = Format::ALL.map(|f| (f, Bits::B16, Quality::Best));
            for (format, bits, quality) in usual.into_iter().chain(small) {
                let path = dir.join(format!("a{rate}.{}", format.ending()));
                write(&path, rate, &sound, bits, quality).unwrap();
                let back = crate::audio::decode_file(&path, &|_| {}).unwrap();
                let what = format!("{format:?} {bits:?} {quality:?} {rate} {n}");
                assert_eq!(back.channels.len(), n, "{what}");
                let secs = |len: usize, rate: u32| len as f64 / f64::from(rate);
                let long = secs(back.channels[0].len(), back.sample_rate());
                let wanted = secs(sound[0].len(), rate);
                assert!((long - wanted).abs() < 0.03, "{what}: {long} for {wanted}");
                for ch in &back.channels {
                    let mid = &ch[ch.len() / 4..ch.len() / 2];
                    let rms = (mid.iter().map(|s| s * s).sum::<f32>() / mid.len() as f32).sqrt();
                    // The smallest OGG gives away some of the level of a tone.
                    let far = if quality == Quality::Small {
                        0.03
                    } else {
                        0.01
                    };
                    assert!((rms - 0.3535).abs() < far, "{what}: {rms}");
                }
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_name_says_its_format() {
        let of = |n: &'static str| Format::split(n).unwrap();
        assert_eq!(of("ORC/Die.MP3"), ("ORC/Die", Some(Format::Mp3)));
        assert_eq!(of("v1.2_hit"), ("v1.2_hit", None));
        assert_eq!(of("Die"), ("Die", None));
        assert!(Format::split("Die.m4a").is_err());
    }
}
