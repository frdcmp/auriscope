//! The microphone.
//!
//! The mirror image of the playback engine, and under the same first rule: the
//! callback never blocks. It pushes what it is given into a lock-free ring and
//! drops when the ring is full, which is counted and reported rather than
//! hidden. Whoever owns the [`Input`] drains it, normally once per UI frame.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, Sample, SampleFormat, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};

/// How much the ring holds. Long enough that a window which stops painting for
/// a while — dragged, minimised, on a hidden workspace — loses nothing.
const RING_SECS: usize = 20;
/// What the ring of an [`Ear`] holds is a part of a second: one in this many.
const EAR_PART: usize = 4;

/// What the microphone hears, once more, for whoever lets it be heard at once:
/// a [`Monitor`](super::monitor::Monitor). Nothing is put in it while nobody
/// listens.
#[derive(Clone)]
pub struct Ear {
    /// Interleaved. Whoever listens keeps it locked for as long.
    pub ring: Arc<Mutex<Consumer<f32>>>,
    pub listening: Arc<AtomicBool>,
}

pub struct Input {
    _stream: cpal::Stream,
    ring: Consumer<f32>,
    dropped: Arc<AtomicU64>,
    failed: Arc<AtomicBool>,
    /// From the air to the callback, in microseconds.
    late: Arc<AtomicU64>,
    ear: Ear,
    /// It is taken a little at a time.
    pub soon: bool,
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: usize,
}

/// Every microphone the system offers, by the name `--mic` takes.
pub fn devices() -> Result<Vec<String>> {
    let all = cpal::default_host().input_devices();
    Ok(super::names(all.context("list the microphones")?))
}

impl Input {
    /// Open a microphone: the system's default one, or the first whose name
    /// contains `wanted`, whatever the case. `soon`: what it hears is to be
    /// heard at once, so it is taken a little at a time, which is more work
    /// for the system.
    pub fn open(wanted: Option<&str>, soon: bool) -> Result<Self> {
        let host = cpal::default_host();
        let all = host.input_devices().context("list the microphones")?;
        let candidates = super::wanted(all, host.default_input_device(), wanted);
        if let (Some(w), true) = (wanted, candidates.is_empty()) {
            bail!("no microphone called “{w}”");
        }
        let mut failure = anyhow!("none is connected");
        for device in candidates {
            match Self::open_device(&device, soon) {
                Ok(input) => return Ok(input),
                Err(e) => failure = e.context(super::name_of(&device)),
            }
        }
        Err(failure)
    }

    fn open_device(device: &cpal::Device, soon: bool) -> Result<Self> {
        let cfg = device
            .default_input_config()
            .context("the microphone's configuration")?;
        let sample_rate = cfg.sample_rate();
        let channels = cfg.channels() as usize;
        if channels == 0 {
            bail!("the microphone has no channels");
        }
        let mut stream_cfg = cfg.config();
        stream_cfg.buffer_size = match soon {
            true => super::soon(&cfg),
            false => BufferSize::Default,
        };

        let (prod, ring) = RingBuffer::new(sample_rate as usize * channels * RING_SECS);
        let dropped = Arc::new(AtomicU64::new(0));
        let failed = Arc::new(AtomicBool::new(false));
        let late = Arc::new(AtomicU64::new(0));
        let (heard, ear) = RingBuffer::new(sample_rate as usize * channels / EAR_PART);
        let ear = Ear {
            ring: Arc::new(Mutex::new(ear)),
            listening: Arc::default(),
        };
        let tap = Tap {
            late: late.clone(),
            heard,
            listening: ear.listening.clone(),
            prod,
            channels,
            dropped: dropped.clone(),
            failed: failed.clone(),
        };
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => build::<f32>(device, &stream_cfg, tap)?,
            SampleFormat::I16 => build::<i16>(device, &stream_cfg, tap)?,
            SampleFormat::I24 => build::<cpal::I24>(device, &stream_cfg, tap)?,
            SampleFormat::I32 => build::<i32>(device, &stream_cfg, tap)?,
            SampleFormat::U16 => build::<u16>(device, &stream_cfg, tap)?,
            SampleFormat::U8 => build::<u8>(device, &stream_cfg, tap)?,
            other => bail!("unsupported microphone sample format {other:?}"),
        };
        stream.play().context("start the microphone")?;
        Ok(Self {
            _stream: stream,
            ring,
            dropped,
            failed,
            late,
            ear,
            soon,
            device_name: super::name_of(device),
            sample_rate,
            channels,
        })
    }

    /// Append everything recorded since the last call, interleaved.
    pub fn drain(&mut self, out: &mut Vec<f32>) {
        while let Ok(v) = self.ring.pop() {
            out.push(v);
        }
    }

    /// What it hears, for whoever lets it be heard at once.
    pub fn ear(&self) -> Ear {
        self.ear.clone()
    }

    /// Frames lost because nobody drained the ring in time.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// How long after it was said a sound gets here, in seconds; 0 when the
    /// system does not say.
    pub fn late_secs(&self) -> f64 {
        self.late.load(Ordering::Relaxed) as f64 / 1e6
    }

    /// The device went away, or its stream broke.
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

/// The realtime side.
struct Tap {
    prod: Producer<f32>,
    /// The same once more, while somebody listens.
    heard: Producer<f32>,
    listening: Arc<AtomicBool>,
    channels: usize,
    dropped: Arc<AtomicU64>,
    failed: Arc<AtomicBool>,
    late: Arc<AtomicU64>,
}

fn build<T>(device: &cpal::Device, cfg: &cpal::StreamConfig, mut tap: Tap) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let failed = tap.failed.clone();
    device
        .build_input_stream::<T, _, _>(
            *cfg,
            move |data: &[T], info| {
                let t = info.timestamp();
                if let Some(late) = t.callback.checked_duration_since(t.capture) {
                    let late = late.as_micros().min(1_000_000) as u64;
                    tap.late.store(late, Ordering::Relaxed);
                }
                // Whole frames only, or the channels would swap places.
                let frames = (tap.prod.slots() / tap.channels).min(data.len() / tap.channels);
                for s in &data[..frames * tap.channels] {
                    tap.prod.push(f32::from_sample(*s)).ok();
                }
                if tap.listening.load(Ordering::Relaxed) {
                    // What does not fit is old by the time it would be heard.
                    let frames = (tap.heard.slots() / tap.channels).min(data.len() / tap.channels);
                    for s in &data[..frames * tap.channels] {
                        tap.heard.push(f32::from_sample(*s)).ok();
                    }
                }
                let lost = data.len() / tap.channels - frames;
                if lost > 0 {
                    tap.dropped.fetch_add(lost as u64, Ordering::Relaxed);
                }
            },
            move |e| {
                log::error!("microphone: {e}");
                // An xrun is a hiccup; anything else ends the stream.
                if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
                    failed.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .context("open the microphone")
}
