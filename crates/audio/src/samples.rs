//! Recorded sounds: decoding, resampling and the per-sound bank.
//!
//! A sound file is matched to a [`Slot`] by its name: `crickets.ogg`, `thunder_2.wav`,
//! `page_turn-soft.flac` … (the slot name, optionally followed by `_`, `-`, a space or
//! digits). Several files for one slot are picked at random. Supported: OGG Vorbis, WAV,
//! FLAC, MP3.
//!
//! Sources, later ones replacing earlier ones per slot:
//! 1. files in the repository's `assets/sounds/` (embedded into the exe at build time),
//! 2. files in the user's `sounds` folder (loaded at launch, for trying recordings
//!    without rebuilding).

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    Rain,
    Wind,
    Thunder,
    Crickets,
    Birds,
    PageTurn,
    PageLift,
    SwitchOn,
    SwitchOff,
}

impl Slot {
    pub const ALL: [Slot; 9] = [
        Slot::Rain,
        Slot::Wind,
        Slot::Thunder,
        Slot::Crickets,
        Slot::Birds,
        Slot::PageTurn,
        Slot::PageLift,
        Slot::SwitchOn,
        Slot::SwitchOff,
    ];

    pub fn file_stem(self) -> &'static str {
        match self {
            Slot::Rain => "rain",
            Slot::Wind => "wind",
            Slot::Thunder => "thunder",
            Slot::Crickets => "crickets",
            Slot::Birds => "birds",
            Slot::PageTurn => "page_turn",
            Slot::PageLift => "page_lift",
            Slot::SwitchOn => "switch_on",
            Slot::SwitchOff => "switch_off",
        }
    }

    /// Continuous background layers loop; the rest are one-shots.
    pub fn loops(self) -> bool {
        matches!(self, Slot::Rain | Slot::Wind | Slot::Crickets | Slot::Birds)
    }
}

/// Which slot(s) a file name belongs to. `switch.ogg` serves both switch slots.
pub fn slots_for_file(name: &str) -> Vec<Slot> {
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase().replace([' ', '-'], "_"))
        .unwrap_or_default();
    let matches = |prefix: &str| {
        stem == prefix
            || stem.strip_prefix(prefix).is_some_and(|rest| {
                rest.starts_with('_') || rest.starts_with(|c: char| c.is_ascii_digit())
            })
    };
    // Longest names first so `page_turn` isn't mistaken for something shorter.
    let mut slots: Vec<Slot> = Slot::ALL
        .into_iter()
        .filter(|s| matches(s.file_stem()))
        .collect();
    if slots.is_empty() && matches("switch") {
        slots = vec![Slot::SwitchOn, Slot::SwitchOff];
    }
    slots
}

pub fn is_audio_file(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "ogg" | "oga" | "wav" | "flac" | "mp3")
}

/// A decoded sound: stereo frames at the output sample rate.
#[derive(Debug, Clone)]
pub struct Clip {
    pub frames: Vec<[f32; 2]>,
}

impl Clip {
    pub fn duration_secs(&self, sample_rate: u32) -> f32 {
        self.frames.len() as f32 / sample_rate as f32
    }
}

/// Decode an audio file to interleaved f32 samples. Returns (samples, channels, rate).
pub fn decode(bytes: Vec<u8>, name: &str) -> Result<(Vec<f32>, usize, u32), String> {
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(name).extension() {
        hint.with_extension(&ext.to_string_lossy());
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("{name}: unrecognised audio ({e})"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| format!("{name}: no audio track"))?;
    let track_id = track.id;
    let rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| format!("{name}: unknown sample rate"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("{name}: {e}"))?;

    let mut out = Vec::new();
    let mut channels = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("{name}: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                channels = spec.channels.count();
                let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                sb.copy_interleaved_ref(buf);
                out.extend_from_slice(sb.samples());
            }
            Err(SymError::DecodeError(_)) => continue, // skip a corrupt packet
            Err(e) => return Err(format!("{name}: {e}")),
        }
        // Cap at 10 minutes of audio so a mistaken huge file can't eat all memory.
        if out.len() > rate as usize * 2 * 600 {
            break;
        }
    }
    if channels == 0 || out.is_empty() {
        return Err(format!("{name}: no audio decoded"));
    }
    Ok((out, channels, rate))
}

/// Convert to stereo at `target_rate` (linear interpolation) and normalise the level.
/// Loops get their end crossfaded into their start so they repeat without a seam.
pub fn make_clip(
    samples: &[f32],
    channels: usize,
    rate: u32,
    target_rate: u32,
    looped: bool,
) -> Clip {
    let ch = channels.max(1);
    let frames_in = samples.len() / ch;
    let stereo: Vec<[f32; 2]> = (0..frames_in)
        .map(|i| {
            let f = &samples[i * ch..i * ch + ch];
            if ch == 1 {
                [f[0], f[0]]
            } else {
                [f[0], f[1]]
            }
        })
        .collect();
    let ratio = rate as f64 / target_rate as f64;
    let frames_out = ((frames_in as f64) / ratio).floor() as usize;
    let mut frames: Vec<[f32; 2]> = (0..frames_out)
        .map(|i| {
            let pos = i as f64 * ratio;
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(frames_in.saturating_sub(1));
            let t = (pos - i0 as f64) as f32;
            let (a, b) = (stereo[i0.min(frames_in - 1)], stereo[i1]);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect();

    // Level-match recordings so the mixer's balance holds whatever file is used:
    // one-shots by peak (-3 dBFS), loops by average loudness (RMS -18 dBFS, i.e. a
    // steady background), never letting a loop's peaks clip.
    let peak = frames
        .iter()
        .flat_map(|f| f.iter())
        .fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = (frames
        .iter()
        .map(|f| f[0] * f[0] + f[1] * f[1])
        .sum::<f32>()
        / (2 * frames.len().max(1)) as f32)
        .sqrt();
    if peak > 1e-4 {
        if looped {
            // Loudness-match, then soft-limit: a few loud clicks (a branch, a bump of the
            // mic) are tamed instead of turning the whole background down to avoid them.
            let g = 0.126 / rms.max(1e-5);
            for f in &mut frames {
                for s in f.iter_mut() {
                    let x = *s * g;
                    *s = if x.abs() <= 0.6 {
                        x
                    } else {
                        x.signum() * (0.6 + 0.35 * ((x.abs() - 0.6) / 0.35).tanh())
                    };
                }
            }
        } else {
            let g = 0.707 / peak;
            for f in &mut frames {
                f[0] *= g;
                f[1] *= g;
            }
        }
    }

    if looped {
        let fade = (target_rate as usize).min(frames.len() / 3); // up to 1 s
        if fade > 16 {
            let n = frames.len();
            for i in 0..fade {
                let t = i as f32 / fade as f32;
                // Equal-power crossfade of the tail into the head.
                let (gin, gout) = (
                    (t * std::f32::consts::FRAC_PI_2).sin(),
                    (t * std::f32::consts::FRAC_PI_2).cos(),
                );
                let tail = frames[n - fade + i];
                frames[i] = [
                    frames[i][0] * gin + tail[0] * gout,
                    frames[i][1] * gin + tail[1] * gout,
                ];
            }
            frames.truncate(n - fade);
        }
    }
    Clip { frames }
}

/// All loaded recordings, by slot.
#[derive(Debug, Default)]
pub struct SampleBank {
    pub clips: HashMap<Slot, Vec<Arc<Clip>>>,
}

impl SampleBank {
    /// Build from (file name, bytes) pairs. Each source list replaces the slots it
    /// provides in the previous ones.
    pub fn load(sources: &[Vec<(String, Vec<u8>)>], target_rate: u32) -> (Self, Vec<String>) {
        let mut bank = SampleBank::default();
        let mut problems = Vec::new();
        for files in sources {
            let mut layer: HashMap<Slot, Vec<Arc<Clip>>> = HashMap::new();
            for (name, bytes) in files {
                let slots = slots_for_file(name);
                if slots.is_empty() || !is_audio_file(name) {
                    continue;
                }
                match decode(bytes.clone(), name) {
                    Ok((samples, ch, rate)) => {
                        for slot in slots {
                            let clip = make_clip(&samples, ch, rate, target_rate, slot.loops());
                            if clip.frames.len() > target_rate as usize / 50 {
                                layer.entry(slot).or_default().push(Arc::new(clip));
                            }
                        }
                    }
                    Err(e) => problems.push(e),
                }
            }
            bank.clips.extend(layer);
        }
        (bank, problems)
    }

    pub fn get(&self, slot: Slot) -> Option<&[Arc<Clip>]> {
        self.clips
            .get(&slot)
            .map(|v| v.as_slice())
            .filter(|v| !v.is_empty())
    }

    /// e.g. "recorded: crickets, page_turn · synthesised: rain, wind, …"
    pub fn summary(&self) -> String {
        let (rec, syn): (Vec<Slot>, Vec<Slot>) =
            Slot::ALL.iter().partition(|s| self.get(**s).is_some());
        let names = |v: &[Slot]| {
            v.iter()
                .map(|s| s.file_stem())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (rec.is_empty(), syn.is_empty()) {
            (true, _) => "all sounds synthesised (no recordings found)".into(),
            (false, true) => format!("all sounds recorded ({})", names(&rec)),
            (false, false) => format!("recorded: {} · synthesised: {}", names(&rec), names(&syn)),
        }
    }
}

/// Read every audio file in a folder (non-recursive). Missing folder → empty.
pub fn read_folder(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(String, Vec<u8>)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_audio_file(&name) {
                return None;
            }
            std::fs::read(e.path()).ok().map(|b| (name, b))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        v.extend_from_slice(&(channels * 2).to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    #[test]
    fn file_names_map_to_slots() {
        assert_eq!(slots_for_file("crickets.ogg"), vec![Slot::Crickets]);
        assert_eq!(slots_for_file("Thunder_2.WAV"), vec![Slot::Thunder]);
        assert_eq!(slots_for_file("thunder3.mp3"), vec![Slot::Thunder]);
        assert_eq!(slots_for_file("page-turn soft.flac"), vec![Slot::PageTurn]);
        assert_eq!(
            slots_for_file("switch.ogg"),
            vec![Slot::SwitchOn, Slot::SwitchOff]
        );
        assert_eq!(slots_for_file("switch_on.ogg"), vec![Slot::SwitchOn]);
        assert!(slots_for_file("rainbow.ogg").is_empty());
        assert!(slots_for_file("notes.txt").is_empty() || !is_audio_file("notes.txt"));
    }

    #[test]
    fn decodes_wav_resamples_and_loops() {
        let tone: Vec<i16> = (0..22_050)
            .map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16)
            .collect();
        let files = vec![
            ("rain.wav".to_string(), wav(&tone, 1, 22_050)),
            ("page_turn_1.wav".into(), wav(&tone, 1, 22_050)),
        ];
        let (bank, problems) = SampleBank::load(&[files], 44_100);
        assert!(problems.is_empty(), "{problems:?}");
        let rain = &bank.get(Slot::Rain).unwrap()[0];
        let page = &bank.get(Slot::PageTurn).unwrap()[0];
        // 1 s at 22.05 kHz → ~1 s at 44.1 kHz; the loop loses its 1/3 crossfade.
        assert!((page.duration_secs(44_100) - 1.0).abs() < 0.01);
        assert!(rain.duration_secs(44_100) < 0.7);
        let peak = page.frames.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!((peak - 0.707).abs() < 0.01);
        // Loops are matched by loudness: a sine at RMS -18 dBFS.
        let rms = (rain.frames.iter().map(|f| f[0] * f[0]).sum::<f32>() / rain.frames.len() as f32)
            .sqrt();
        assert!((0.11..0.16).contains(&rms), "rms {rms}"); // the crossfade adds a little
        assert!(bank.summary().contains("recorded: rain"));
    }

    #[test]
    fn later_sources_replace_earlier_slots_and_bad_files_are_reported() {
        let tone: Vec<i16> = (0..4000).map(|i| (i % 50 * 300) as i16).collect();
        let a = vec![
            ("thunder_1.wav".to_string(), wav(&tone, 1, 8000)),
            ("thunder_2.wav".into(), wav(&tone, 1, 8000)),
        ];
        let b = vec![
            ("thunder.wav".to_string(), wav(&tone, 2, 8000)),
            ("crickets.ogg".into(), b"not audio".to_vec()),
        ];
        let (bank, problems) = SampleBank::load(&[a, b], 8000);
        assert_eq!(bank.get(Slot::Thunder).unwrap().len(), 1);
        assert_eq!(problems.len(), 1);
    }
}
