//! What the microphone hears, heard at once: a guitar through its amp, a voice
//! through its effects, while it is played or said.
//!
//! The engine makes its sound well ahead of when it is heard, which a mix
//! needs and a player can't have. So this is a way of its own, and a short one:
//! the microphone's callback puts what it hears in a ring, a thread takes it
//! from there in small blocks through whatever is to be done to it, and an
//! output of its own plays what comes out. Under the engine's first rule: the
//! callbacks never block. What is late is not heard later; it is not heard.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use rtrb::{Consumer, Producer, RingBuffer};

use super::engine::{MAX_OUT_CHANNELS, pick_config};
use super::input::{Ear, Input};

/// The most that is done at once, in frames.
const BLOCK: usize = 128;
/// How far behind it may get, at the microphone and at the output, in
/// milliseconds: more than that is dropped.
const BEHIND_MS: usize = 40;

/// What is done to the sound on its way: left and right, and how many frames.
pub trait Through: FnMut(&mut [Vec<f32>], usize) + Send + 'static {}
impl<F: FnMut(&mut [Vec<f32>], usize) + Send + 'static> Through for F {}

pub struct Monitor {
    _stream: cpal::Stream,
    gain: Arc<AtomicU32>,
    quit: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pub device_name: String,
}

impl Monitor {
    /// Lets the microphone be heard through `through`, at the system's output
    /// or the first whose name contains `to`. `from`: its channels that are
    /// heard, counted from 0; one is heard on both sides.
    pub fn open(
        to: Option<&str>,
        mic: &Input,
        from: &[usize],
        through: impl Through,
    ) -> Result<Self> {
        if from.is_empty() || from.iter().any(|c| *c >= mic.channels) {
            bail!("the microphone has no such input");
        }
        let host = cpal::default_host();
        let all = host.output_devices().context("list the outputs")?;
        // The one that is asked for, or the system's: `through` is given to one.
        let mut devices = super::wanted(all, host.default_output_device(), to).into_iter();
        let device = devices.next().ok_or_else(|| anyhow!("no output device"))?;
        Self::on_device(&device, mic, from, through).map_err(|e| e.context(super::name_of(&device)))
    }

    fn on_device(
        device: &cpal::Device,
        mic: &Input,
        from: &[usize],
        through: impl Through,
    ) -> Result<Self> {
        let rate = mic.sample_rate;
        let default = device
            .default_output_config()
            .context("default output config")?;
        let cfg = pick_config(device, &default, rate);
        if cfg.sample_rate() != rate {
            bail!("it does not play at the microphone's rate, {rate} Hz");
        }
        let channels = cfg.channels() as usize;
        if channels == 0 || channels > MAX_OUT_CHANNELS {
            bail!("unsupported output channel count {channels}");
        }
        let most = rate as usize * BEHIND_MS / 1000;
        let (heard, cons) = RingBuffer::<f32>::new((most + BLOCK) * 4);
        let gain = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let player = Player {
            cons,
            channels,
            gain: gain.clone(),
        };
        // As little at once as the system gives; where it does not say, its own.
        let mut asked = cfg.config();
        asked.buffer_size = super::soon(&cfg);
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => build::<f32>(device, &asked, player)?,
            SampleFormat::I16 => build::<i16>(device, &asked, player)?,
            SampleFormat::I32 => build::<i32>(device, &asked, player)?,
            SampleFormat::U16 => build::<u16>(device, &asked, player)?,
            SampleFormat::F64 => build::<f64>(device, &asked, player)?,
            other => bail!("unsupported device sample format {other:?}"),
        };
        stream.play().context("start stream")?;

        let quit = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            ear: mic.ear(),
            channels: mic.channels,
            from: (from[0], from[from.len() - 1]),
            heard,
            most,
            quit: quit.clone(),
        };
        let worker = thread::Builder::new()
            .name("auriscope-monitor".into())
            .spawn(move || worker.run(through))
            .context("spawn the monitor")?;
        Ok(Self {
            _stream: stream,
            gain,
            quit,
            worker: Some(worker),
            device_name: super::name_of(device),
        })
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Ordering::Relaxed);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.join().ok();
        }
    }
}

/// Between the microphone and the output: not in a callback, so that what is
/// done to the sound may take a lock or make something new.
struct Worker {
    ear: Ear,
    channels: usize,
    /// The channels that are left and right.
    from: (usize, usize),
    heard: Producer<f32>,
    most: usize,
    quit: Arc<AtomicBool>,
}

impl Worker {
    fn run(mut self, mut through: impl Through) {
        let mut ring = self.ear.ring.lock().unwrap_or_else(|e| e.into_inner());
        self.ear.listening.store(true, Ordering::Relaxed);
        let mut buf = vec![vec![0.0f32; BLOCK]; 2];
        let mut frame = vec![0.0f32; self.channels];
        while !self.quit.load(Ordering::Relaxed) {
            let mut have = ring.slots() / self.channels;
            // After a wait what is old goes: the newest is what is heard.
            while have > self.most {
                frame
                    .iter_mut()
                    .for_each(|s| *s = ring.pop().unwrap_or(0.0));
                have -= 1;
            }
            if have == 0 {
                thread::sleep(Duration::from_micros(300));
                continue;
            }
            let n = have.min(BLOCK);
            for i in 0..n {
                frame
                    .iter_mut()
                    .for_each(|s| *s = ring.pop().unwrap_or(0.0));
                (buf[0][i], buf[1][i]) = (frame[self.from.0], frame[self.from.1]);
            }
            through(&mut buf, n);
            // The output is behind: this block is not heard.
            let waiting = (self.heard.buffer().capacity() - self.heard.slots()) / 2;
            if waiting > self.most {
                continue;
            }
            for i in 0..n {
                self.heard.push(buf[0][i]).ok();
                self.heard.push(buf[1][i]).ok();
            }
        }
        self.ear.listening.store(false, Ordering::Relaxed);
        while ring.pop().is_ok() {}
    }
}

/// The realtime side of the output.
struct Player {
    /// Left and right, one after the other.
    cons: Consumer<f32>,
    channels: usize,
    gain: Arc<AtomicU32>,
}

impl Player {
    fn play<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T]) {
        let gain = f32::from_bits(self.gain.load(Ordering::Relaxed));
        for frame in out.chunks_mut(self.channels) {
            // Both or none: left stays left.
            let (l, r) = match self.cons.slots() >= 2 {
                true => (
                    self.cons.pop().unwrap_or(0.0),
                    self.cons.pop().unwrap_or(0.0),
                ),
                false => (0.0, 0.0),
            };
            let (l, r) = (l * gain, r * gain);
            for (c, s) in frame.iter_mut().enumerate() {
                *s = T::from_sample(match (c, self.channels) {
                    (0, 1) => (l + r) * 0.5,
                    (0, _) => l,
                    (1, _) => r,
                    _ => 0.0,
                });
            }
        }
    }
}

fn build<T>(
    device: &cpal::Device,
    cfg: &cpal::StreamConfig,
    mut player: Player,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream::<T, _, _>(
            *cfg,
            move |out: &mut [T], _| player.play(out),
            |e| log::error!("monitor stream error: {e}"),
            None,
        )
        .context("build output stream")
}
