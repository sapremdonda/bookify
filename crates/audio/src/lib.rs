//! `audio` — Bookify's sound: weather, crickets, birds, page turns and light switches.
//!
//! All sound is synthesised in [`synth`]; this module plays it on the default output
//! device with `cpal` (WASAPI on Windows). If there is no usable device the app keeps
//! running silently.
//!
//! The UI thread never blocks on the audio thread: changes are posted to a small shared
//! struct that the audio callback picks up with `try_lock` at the start of each buffer.

pub mod synth;

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;

pub use synth::{Ambience, Sfx, Synth};

#[derive(Default)]
struct Control {
    ambience: Option<Ambience>,
    sfx: Vec<Sfx>,
    volume: Option<f32>,
    muted: Option<bool>,
}

pub struct Audio {
    control: Arc<Mutex<Control>>,
    // Kept alive for as long as sound should play. `cpal::Stream` is not `Send` on every
    // platform, so `Audio` lives on the UI thread.
    stream: Option<cpal::Stream>,
    last_ambience: Ambience,
    muted: bool,
    volume: f32,
}

impl Audio {
    /// Open the default output device. Never fails: without a device, sound is a no-op.
    pub fn start(volume: f32, muted: bool) -> Self {
        let control = Arc::new(Mutex::new(Control {
            volume: Some(volume),
            muted: Some(muted),
            ..Default::default()
        }));
        let stream = match open_stream(control.clone()) {
            Ok(s) => Some(s),
            Err(e) => {
                log::warn!("sound disabled: {e}");
                None
            }
        };
        Self {
            control,
            stream,
            last_ambience: Ambience::default(),
            muted,
            volume,
        }
    }

    pub fn is_available(&self) -> bool {
        self.stream.is_some()
    }

    pub fn set_ambience(&mut self, a: Ambience) {
        // Only post meaningful changes (the environment updates every frame).
        let d = (a.rain - self.last_ambience.rain).abs()
            + (a.wind - self.last_ambience.wind).abs()
            + (a.crickets - self.last_ambience.crickets).abs()
            + (a.birds - self.last_ambience.birds).abs();
        if d > 0.01 {
            self.last_ambience = a;
            self.control.lock().ambience = Some(a);
        }
    }

    pub fn play(&self, sfx: Sfx) {
        if self.stream.is_some() && !self.muted {
            let mut c = self.control.lock();
            if c.sfx.len() < 32 {
                c.sfx.push(sfx);
            }
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        self.control.lock().muted = Some(muted);
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.control.lock().volume = Some(self.volume);
    }
}

/// Everything the audio callback owns.
struct Callback {
    control: Arc<Mutex<Control>>,
    synth: Synth,
    scratch: Vec<f32>,
    channels: usize,
}

impl Callback {
    /// Apply pending changes (without ever blocking) and render `len` samples.
    fn fill(&mut self, len: usize) -> &[f32] {
        if let Some(mut c) = self.control.try_lock() {
            if let Some(a) = c.ambience.take() {
                self.synth.set_ambience(a);
            }
            if let Some(v) = c.volume.take() {
                self.synth.volume = v;
            }
            if let Some(m) = c.muted.take() {
                self.synth.muted = m;
            }
            for s in c.sfx.drain(..) {
                self.synth.trigger(s);
            }
        }
        self.scratch.resize(len, 0.0);
        self.synth.render(&mut self.scratch, self.channels);
        &self.scratch
    }
}

fn open_stream(control: Arc<Mutex<Control>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or("no audio output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let channels = config.channels as usize;
    let mut state = Callback {
        control,
        synth: Synth::new(config.sample_rate),
        scratch: Vec::new(),
        channels,
    };

    let err = |e: cpal::Error| log::warn!("audio stream error: {e}");
    // One arm runs, so `state` is moved into exactly one callback.
    macro_rules! build {
        ($t:ty) => {
            device.build_output_stream::<$t, _, _>(
                config.clone(),
                move |out: &mut [$t], _| {
                    let src = state.fill(out.len());
                    for (o, s) in out.iter_mut().zip(src) {
                        *o = <$t as cpal::Sample>::from_sample(*s);
                    }
                },
                err,
                None,
            )
        };
    }
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => build!(f32),
        cpal::SampleFormat::I16 => build!(i16),
        cpal::SampleFormat::U16 => build!(u16),
        cpal::SampleFormat::I32 => build!(i32),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    log::info!(
        "sound: {} Hz, {} channel(s), {:?}",
        config.sample_rate,
        channels,
        supported.sample_format()
    );
    Ok(stream)
}
