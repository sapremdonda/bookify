//! `audio` — Bookify's sound: weather, crickets, birds, page turns and light switches.
//!
//! Each sound can be a **recording** (see [`samples`]: files in `assets/sounds/`, embedded
//! at build time, or in the user's `sounds` folder) or, where no recording exists, a
//! **synthesised** fallback ([`synth`]). Sound plays on the default output device with
//! `cpal` (WASAPI on Windows); without a usable device the app keeps running silently.
//!
//! Everything audio runs on a dedicated `audio` thread (see [`Audio::start`]). The UI
//! thread never blocks on it: changes are posted to a small shared
//! struct that the audio callback picks up with `try_lock` at the start of each buffer.

pub mod radio;
pub mod samples;
pub mod synth;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_sounds.rs"));
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;

pub use radio::Station;
pub use samples::{SampleBank, Slot};
pub use synth::{Ambience, Sfx, Synth};

#[derive(Default)]
struct Control {
    ambience: Option<Ambience>,
    sfx: Vec<Sfx>,
    volume: Option<f32>,
    muted: Option<bool>,
    bank: Option<Arc<SampleBank>>,
    radio: Option<(Station, f32)>,
}

pub struct Audio {
    control: Arc<Mutex<Control>>,
    /// Set by the audio thread once the output device is open.
    available: Arc<AtomicBool>,
    /// Dropping this ends the audio thread (and closes the device).
    _stop: mpsc::Sender<()>,
    last_ambience: Ambience,
    muted: bool,
    volume: f32,
    /// Which sounds are recorded vs synthesised (shown in the help window).
    summary: Arc<Mutex<String>>,
}

impl Audio {
    /// Open the default output device. Never fails: without a device, sound is a no-op.
    ///
    /// Recordings (embedded ones, then any in `user_sounds`) are decoded on a background
    /// thread and swapped in when ready; until then the synthesised sounds play.
    pub fn start(volume: f32, muted: bool, user_sounds: Option<PathBuf>) -> Self {
        let control = Arc::new(Mutex::new(Control {
            volume: Some(volume),
            muted: Some(muted),
            ..Default::default()
        }));
        let summary = Arc::new(Mutex::new(String::from("starting sound…")));
        let available = Arc::new(AtomicBool::new(false));
        let (stop, stopped) = mpsc::channel::<()>();

        // The output device lives on its own thread. On Windows, WASAPI initialises COM
        // in multithreaded mode on whichever thread opens it; doing that on the UI thread
        // conflicts with the window's drag-and-drop and the file dialog (which need COM
        // in single-threaded mode) and can freeze the window. It also means a slow or
        // misbehaving audio driver can never block the UI.
        {
            let (control, summary, available) =
                (control.clone(), summary.clone(), available.clone());
            let spawned = std::thread::Builder::new()
                .name("audio".into())
                .spawn(move || {
                    match open_stream(control.clone()) {
                        Ok((stream, rate)) => {
                            available.store(true, Ordering::Release);
                            *summary.lock() = "loading sounds…".into();
                            load_bank(rate, user_sounds, &control, &summary);
                            // Keep the stream alive until `Audio` is dropped.
                            let _ = stopped.recv();
                            drop(stream);
                        }
                        Err(e) => {
                            log::warn!("sound disabled: {e}");
                            *summary.lock() = format!("no sound: {e}");
                        }
                    }
                });
            if let Err(e) = spawned {
                log::warn!("could not start the audio thread: {e}");
            }
        }
        Self {
            control,
            available,
            _stop: stop,
            last_ambience: Ambience::default(),
            muted,
            volume,
            summary,
        }
    }

    /// No sound at all (e.g. `--no-sound`); the audio device is never opened.
    pub fn disabled(reason: &str) -> Self {
        let (stop, _) = mpsc::channel();
        Self {
            control: Arc::new(Mutex::new(Control::default())),
            available: Arc::new(AtomicBool::new(false)),
            _stop: stop,
            last_ambience: Ambience::default(),
            muted: true,
            volume: 0.0,
            summary: Arc::new(Mutex::new(reason.to_owned())),
        }
    }

    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    /// e.g. "recorded: crickets, thunder · synthesised: wind".
    pub fn summary(&self) -> String {
        self.summary.lock().clone()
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
        if self.is_available() && !self.muted {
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

    /// Tune the radio (or turn it off) and set its own volume (under the master volume).
    pub fn set_radio(&mut self, station: Station, volume: f32) {
        self.control.lock().radio = Some((station, volume.clamp(0.0, 1.0)));
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        self.control.lock().volume = Some(self.volume);
    }
}

/// The recordings built into this binary, decoded at `rate` (also used by tests and the
/// `render_wav` example).
pub fn embedded_bank(rate: u32) -> (SampleBank, Vec<String>) {
    let embedded: Vec<(String, Vec<u8>)> = embedded::EMBEDDED
        .iter()
        .map(|(n, b)| (n.to_string(), b.to_vec()))
        .collect();
    SampleBank::load(&[embedded], rate)
}

fn load_bank(
    rate: u32,
    user_sounds: Option<PathBuf>,
    control: &Mutex<Control>,
    summary: &Mutex<String>,
) {
    let started = std::time::Instant::now();
    let embedded: Vec<(String, Vec<u8>)> = embedded::EMBEDDED
        .iter()
        .map(|(n, b)| (n.to_string(), b.to_vec()))
        .collect();
    let user = user_sounds
        .as_deref()
        .map(samples::read_folder)
        .unwrap_or_default();
    let (bank, problems) = SampleBank::load(&[embedded, user], rate);
    for p in &problems {
        log::warn!("sound file skipped: {p}");
    }
    let text = bank.summary();
    log::info!("sounds ({:?}): {text}", started.elapsed());
    *summary.lock() = text;
    control.lock().bank = Some(Arc::new(bank));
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
            if let Some(bank) = c.bank.take() {
                self.synth.set_bank(bank);
            }
            if let Some((station, volume)) = c.radio.take() {
                self.synth.radio.set_station(station);
                self.synth.radio_volume = volume;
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

fn open_stream(control: Arc<Mutex<Control>>) -> Result<(cpal::Stream, u32), String> {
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
    Ok((stream, config.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every recording committed to `assets/sounds/` must decode and map to a sound,
    /// so a broken or misnamed file fails CI instead of silently falling back.
    #[test]
    fn embedded_recordings_decode() {
        for (name, bytes) in embedded::EMBEDDED {
            assert!(
                !samples::slots_for_file(name).is_empty(),
                "{name}: name doesn't match any sound (see assets/sounds/README.md)"
            );
            samples::decode(bytes.to_vec(), name).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}
