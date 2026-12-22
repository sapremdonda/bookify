//! Render each sound to a WAV file (no audio device needed):
//!
//! ```text
//! cargo run -p audio --example render_wav -- out_dir [--recorded]
//! ```

use std::io::Write;
use std::path::Path;

use audio::{Ambience, Sfx, Synth};

const SR: u32 = 44_100;
/// `--recorded`: use the recordings built into the binary instead of synthesis.
static RECORDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    let data_len = (samples.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // stereo
    f.write_all(&SR.to_le_bytes())?;
    f.write_all(&(SR * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in samples {
        f.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    Ok(())
}

fn render(name: &str, out: &Path, secs: f32, setup: impl FnOnce(&mut Synth)) {
    let mut synth = Synth::new(SR);
    if RECORDED.load(std::sync::atomic::Ordering::Relaxed) {
        let (bank, problems) = audio::embedded_bank(SR);
        assert!(problems.is_empty(), "{problems:?}");
        synth.set_bank(std::sync::Arc::new(bank));
    }
    synth.volume = 1.0;
    // Let the master volume settle before anything plays (the app is already running).
    let mut warmup = vec![0.0; SR as usize / 5 * 2];
    synth.render(&mut warmup, 2);
    setup(&mut synth);
    let mut buf = vec![0.0; (SR as f32 * secs) as usize * 2];
    synth.render(&mut buf, 2);
    let path = out.join(format!("{name}.wav"));
    write_wav(&path, &buf).unwrap();
    println!("wrote {}", path.display());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    RECORDED.store(
        args.iter().any(|a| a == "--recorded"),
        std::sync::atomic::Ordering::Relaxed,
    );
    let out = std::path::PathBuf::from(
        args.iter()
            .find(|a| !a.starts_with("--"))
            .cloned()
            .unwrap_or_else(|| "sounds".into()),
    );
    std::fs::create_dir_all(&out).unwrap();
    let amb = |a: Ambience| move |s: &mut Synth| s.set_ambience(a);
    render(
        "rain",
        &out,
        8.0,
        amb(Ambience {
            rain: 0.7,
            wind: 0.1,
            ..Default::default()
        }),
    );
    render("storm", &out, 10.0, |s| {
        s.set_ambience(Ambience {
            rain: 1.0,
            wind: 0.7,
            ..Default::default()
        });
        s.trigger(Sfx::Thunder {
            delay: 3.0,
            loudness: 1.0,
        });
    });
    render(
        "snow_wind",
        &out,
        8.0,
        amb(Ambience {
            wind: 0.45,
            ..Default::default()
        }),
    );
    render(
        "night_crickets",
        &out,
        8.0,
        amb(Ambience {
            crickets: 1.0,
            ..Default::default()
        }),
    );
    render(
        "day_birds",
        &out,
        10.0,
        amb(Ambience {
            birds: 1.0,
            ..Default::default()
        }),
    );
    render("page_turn", &out, 1.5, |s| {
        s.trigger(Sfx::PageLift);
        s.trigger(Sfx::PageTurn);
    });
    render("switches", &out, 1.0, |s| {
        s.trigger(Sfx::Switch { on: true });
    });
    // The radio's two generated stations.
    for (name, station) in [
        ("radio_lofi", audio::Station::Lofi),
        ("radio_ambient", audio::Station::Ambient),
    ] {
        let t = std::time::Instant::now();
        render(name, &out, 30.0, |s| {
            s.radio.set_station(station);
            s.radio_volume = 1.0;
        });
        println!(
            "  ({name}: 30 s rendered in {:.0} ms)",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
    render("purr", &out, 5.0, |s| s.trigger(Sfx::Purr));
    // A reading scene: night crickets, a page turn every 2 s, the lamp switched off at the end.
    render("scene_night_reading", &out, 8.0, |s| {
        s.set_ambience(Ambience {
            crickets: 1.0,
            wind: 0.06,
            ..Default::default()
        });
    });
}
