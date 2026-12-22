//! The sound generator. Everything is synthesised; no audio files ship with the app.
//!
//! Layers (continuous, faded by [`Ambience`]):
//! * **rain**: pink noise band-limited to a hiss, plus individual droplet ticks,
//! * **wind**: brown noise through a slowly sweeping band-pass, with gusts,
//! * **crickets** (night): 3 crickets, each a ~4.5 kHz tone gated into chirp pulses,
//! * **birds** (day): phrases of frequency-swept chirps from a few birds around the house.
//!
//! One-shots ([`Sfx`]): page turn / page lift (filtered paper rustle), light switch click,
//! and thunder (a delayed crack + long low rumble).
//!
//! Outdoor layers go through a low-pass "window glass" filter, so they sound like they're
//! outside the room; the page and switch are dry and close.

use std::f32::consts::TAU;
use std::sync::Arc;

use crate::samples::{Clip, SampleBank, Slot};

/// Continuous sound levels (0..1), derived from the room environment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ambience {
    pub rain: f32,
    pub wind: f32,
    pub crickets: f32,
    pub birds: f32,
    /// Train carriage: rumble and the clack of the rail joints.
    pub rails: f32,
    /// Cabin: a crackling log fire.
    pub fire: f32,
    /// Café: soft murmur of other people and the odd clink of a cup.
    pub cafe: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sfx {
    /// A page being turned (flip or release).
    PageTurn,
    /// Picking up the corner of a page.
    PageLift,
    /// Lamp or ceiling light switch.
    Switch { on: bool },
    /// Thunder after a lightning flash: `delay` seconds later, `loudness` 0..1.
    Thunder { delay: f32, loudness: f32 },
    /// A soft two-note bell (focus timer): rising for "break time", falling for
    /// "back to focus".
    Chime { rising: bool },
    /// The cat purring when stroked.
    Purr,
}

// ------------------------------------------------------------------ DSP helpers

#[derive(Clone)]
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        // xorshift32 → [-1, 1)
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

/// One-pole low-pass.
#[derive(Clone, Copy, Default)]
struct OnePole {
    y: f32,
}

impl OnePole {
    fn lp(&mut self, x: f32, cutoff: f32, sr: f32) -> f32 {
        let a = 1.0 - (-TAU * cutoff / sr).exp();
        self.y += a * (x - self.y);
        self.y
    }

    fn hp(&mut self, x: f32, cutoff: f32, sr: f32) -> f32 {
        x - self.lp(x, cutoff, sr)
    }
}

/// State-variable filter (band-pass output).
#[derive(Clone, Copy, Default)]
struct Svf {
    low: f32,
    band: f32,
}

impl Svf {
    fn bp(&mut self, x: f32, freq: f32, q: f32, sr: f32) -> f32 {
        let f = 2.0 * (std::f32::consts::PI * freq.min(sr * 0.2) / sr).sin();
        let high = x - self.low - self.band / q;
        self.band += f * high;
        self.low += f * self.band;
        self.band
    }
}

/// Paul Kellet's economy pink-noise filter.
#[derive(Clone, Copy, Default)]
struct Pink {
    b: [f32; 3],
}

impl Pink {
    fn next(&mut self, white: f32) -> f32 {
        self.b[0] = 0.99765 * self.b[0] + white * 0.099_046;
        self.b[1] = 0.963 * self.b[1] + white * 0.296_516_4;
        self.b[2] = 0.57 * self.b[2] + white * 1.052_691_3;
        (self.b[0] + self.b[1] + self.b[2] + white * 0.1848) * 0.25
    }
}

#[derive(Clone, Copy, Default)]
struct Brown {
    y: f32,
}

impl Brown {
    fn next(&mut self, white: f32) -> f32 {
        self.y = (self.y + white * 0.02) * 0.998;
        self.y * 3.5
    }
}

// ------------------------------------------------------------------ room beds

/// Continuous indoor sounds for the room themes (all synthesised).
#[derive(Default)]
struct Beds {
    // Train.
    rumble: [OnePole; 2],
    rail_t: f32,
    clack_env: f32,
    clack_lp: OnePole,
    // Fire.
    roar: [OnePole; 2],
    pop_env: f32,
    pop_wait: f32,
    pop_hp: OnePole,
    // Café.
    murmur: [OnePole; 3],
    murmur_t: f32,
    clink_t: f32,
    clink_f: f32,
    clink_wait: f32,
}

impl Beds {
    fn next(&mut self, a: &Ambience, rng: &mut Rng, sr: f32, dt: f32) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        if a.rails > 0.001 {
            // Low rumble…
            let r0 = self.rumble[0].lp(rng.next(), 90.0, sr);
            let r = self.rumble[1].lp(r0, 70.0, sr) * 2.2;
            // …and the da-dum of the bogies over each rail joint (two axles, ~1.1 s).
            self.rail_t += dt;
            let period = 1.1;
            if self.rail_t >= period {
                self.rail_t -= period;
            }
            let hits = [0.0, 0.13, 0.55, 0.68];
            if hits.iter().any(|h| (self.rail_t - h).abs() < dt * 0.5) {
                self.clack_env = 1.0;
            }
            self.clack_env *= 1.0 - dt * 28.0;
            let clack = self.clack_lp.lp(rng.next(), 400.0, sr) * self.clack_env * 1.6;
            let v = (r + clack) * a.rails * 0.5;
            out[0] += v;
            out[1] += v * 0.95;
        }
        if a.fire > 0.001 {
            let f0 = self.roar[0].lp(rng.next(), 250.0, sr);
            let roar = self.roar[1].lp(f0, 180.0, sr) * 1.2;
            self.pop_wait -= dt;
            if self.pop_wait <= 0.0 {
                self.pop_wait = rng.range(0.03, 0.6);
                self.pop_env = rng.range(0.3, 1.0);
            }
            self.pop_env *= 1.0 - dt * 160.0;
            let pop = self.pop_hp.hp(rng.next(), 1500.0, sr) * self.pop_env;
            let v = (roar + pop * 0.5) * a.fire * 0.45;
            // The fireplace is to the reader's right.
            out[0] += v * 0.6;
            out[1] += v;
        }
        if a.cafe > 0.001 {
            // Murmur: speech-band noise swelling and fading like distant conversation.
            self.murmur_t += dt;
            let n = rng.next();
            let hi = self.murmur[1].lp(n, 1100.0, sr);
            let band = hi - self.murmur[0].lp(n, 250.0, sr);
            let swell = 0.55
                + 0.25 * (self.murmur_t * 0.9).sin()
                + 0.2 * (self.murmur_t * 2.3 + 1.0).sin() * (self.murmur_t * 0.37).sin();
            let voice = self.murmur[2].lp(band * swell, 900.0, sr) * 0.9;
            // Clinks: a short high ring now and then.
            self.clink_wait -= dt;
            if self.clink_wait <= 0.0 {
                self.clink_wait = rng.range(2.0, 9.0);
                self.clink_t = 0.0;
                self.clink_f = rng.range(2600.0, 4200.0);
            }
            self.clink_t += dt;
            let clink = (self.clink_t * self.clink_f * std::f32::consts::TAU).sin()
                * (-self.clink_t * 30.0).exp()
                * 0.05;
            let v = voice * a.cafe * 0.6;
            out[0] += v + clink * a.cafe;
            out[1] += v * 0.9 + clink * a.cafe * 0.6;
        }
        out
    }
}

// ------------------------------------------------------------------ voices

enum Voice {
    /// Paper rustle: band-passed noise with a flutter envelope.
    Paper {
        t: f32,
        dur: f32,
        gain: f32,
        centre: f32,
        bp: Svf,
        hp: OnePole,
        lp: OnePole,
        crackle: f32,
    },
    Switch {
        t: f32,
        on: bool,
        bp: Svf,
    },
    Thunder {
        t: f32,
        delay: f32,
        loud: f32,
        lp1: OnePole,
        lp2: OnePole,
        crack: OnePole,
        brown: Brown,
    },
    Chirp {
        t: f32,
        dur: f32,
        f0: f32,
        f1: f32,
        gain: f32,
        pan: f32,
        phase: f32,
    },
    /// A small bell: a few inharmonic partials with exponential decay.
    Bell {
        t: f32,
        freq: f32,
        gain: f32,
        phases: [f32; 3],
    },
    /// A purr: low rumbling noise pulsing ~25 times a second, rising and falling with
    /// each breath.
    Purr {
        t: f32,
        lp1: OnePole,
        lp2: OnePole,
    },
    /// A recorded one-shot (thunder, page, switch).
    Clip {
        clip: Arc<Clip>,
        pos: f64,
        rate: f64,
        gain: f32,
        delay: f32,
        outdoor: bool,
    },
}

impl Voice {
    /// Returns (left, right, outdoor) and whether the voice is finished.
    fn sample(&mut self, rng: &mut Rng, sr: f32) -> ((f32, f32, bool), bool) {
        let dt = 1.0 / sr;
        match self {
            Voice::Clip {
                clip,
                pos,
                rate,
                gain,
                delay,
                outdoor,
            } => {
                if *delay > 0.0 {
                    *delay -= dt;
                    return ((0.0, 0.0, *outdoor), false);
                }
                let n = clip.frames.len();
                let i = *pos as usize;
                if i + 1 >= n {
                    return ((0.0, 0.0, *outdoor), true);
                }
                let t = (*pos - i as f64) as f32;
                let (a, b) = (clip.frames[i], clip.frames[i + 1]);
                *pos += *rate;
                let l = (a[0] + (b[0] - a[0]) * t) * *gain;
                let r = (a[1] + (b[1] - a[1]) * t) * *gain;
                ((l, r, *outdoor), false)
            }
            Voice::Paper {
                t,
                dur,
                gain,
                centre,
                bp,
                hp,
                lp,
                crackle,
            } => {
                *t += dt;
                let x = *t / *dur;
                // Quick attack, uneven body ("flutter"), soft tail.
                let env = (x * 25.0).min(1.0) * (1.0 - x).max(0.0).powf(1.6);
                let flutter = 0.55 + 0.45 * (*t * TAU * 23.0).sin() * (*t * TAU * 7.0).sin();
                // Sparse crackles: the fibres of the page rubbing.
                *crackle *= 0.9;
                if rng.unit() < 0.004 {
                    *crackle = rng.range(0.5, 1.0);
                }
                let n = rng.next() * (0.5 + *crackle * 2.5);
                let c = *centre * (1.0 + 0.35 * (*t * 9.0).sin());
                let band = bp.bp(n, c, 2.2, sr);
                let s = lp.lp(hp.hp(band, 900.0, sr), 7000.0, sr) * env * flutter * *gain;
                ((s, s * 0.9, false), x >= 1.0)
            }
            Voice::Switch { t, on, bp } => {
                *t += dt;
                let click = if *t < 0.003 {
                    rng.next() * (1.0 - *t / 0.003)
                } else {
                    0.0
                };
                let tick_f = if *on { 2400.0 } else { 1900.0 };
                let ring = (*t * TAU * tick_f).sin() * (-*t * 260.0).exp() * 0.5;
                let thunk = (*t * TAU * 140.0).sin() * (-*t * 70.0).exp() * 0.6;
                let body = bp.bp(click, 3500.0, 2.0, sr);
                let s = (click * 0.8 + body * 1.5 + ring + thunk) * 3.0;
                ((s, s, false), *t > 0.12)
            }
            Voice::Thunder {
                t,
                delay,
                loud,
                lp1,
                lp2,
                crack,
                brown,
            } => {
                *t += dt;
                let tt = *t - *delay;
                if tt < 0.0 {
                    return ((0.0, 0.0, true), false);
                }
                let dur = 4.5 + *loud * 2.0;
                // Rumble: brown noise, double low-passed, with rolling swells.
                let env = (tt / 0.15).min(1.0) * (-tt * 1.1 / (*loud + 0.4)).exp();
                let roll = 0.55 + 0.45 * (tt * 2.3).sin().abs() * (tt * 0.9 + 1.0).sin().abs();
                let r = lp2.lp(lp1.lp(brown.next(rng.next()), 180.0, sr), 120.0, sr) * 2.5;
                // Close strikes start with a sharp crack.
                let c = if tt < 0.35 {
                    crack.hp(rng.next(), 1500.0, sr) * (1.0 - tt / 0.35).powi(3) * *loud
                } else {
                    0.0
                };
                let s = (r * env * roll + c * 0.5) * *loud * 0.7;
                ((s, s * 0.95, true), tt > dur)
            }
            Voice::Chirp {
                t,
                dur,
                f0,
                f1,
                gain,
                pan,
                phase,
            } => {
                *t += dt;
                if *t < 0.0 {
                    // Scheduled for later in a phrase: silent until it starts.
                    return ((0.0, 0.0, true), false);
                }
                let x = *t / *dur;
                let f = *f0 + (*f1 - *f0) * x;
                *phase += TAU * f / sr;
                let env = (x * std::f32::consts::PI).sin().powi(2);
                let s = phase.sin() * env * *gain;
                ((s * (1.0 - *pan), s * (1.0 + *pan), true), x >= 1.0)
            }
            Voice::Purr { t, lp1, lp2 } => {
                *t += dt;
                const DUR: f32 = 4.2;
                let noise = rng.next();
                let rumble = lp2.lp(lp1.lp(noise, 180.0, sr), 140.0, sr);
                let pulse = (0.5 + 0.5 * (*t * TAU * 24.0).sin()).powi(3);
                // Breathing in (quieter) and out (louder), ~1.4 s a breath.
                let breath = 0.55 + 0.45 * (*t * TAU / 1.4).sin().abs();
                let env = (*t / 0.3).min(1.0) * ((DUR - *t) / 0.6).clamp(0.0, 1.0);
                let s = rumble * pulse * breath * env * 3.2;
                ((s, s, false), *t >= DUR)
            }
            Voice::Bell {
                t,
                freq,
                gain,
                phases,
            } => {
                *t += dt;
                if *t < 0.0 {
                    return ((0.0, 0.0, false), false);
                }
                const PARTIALS: [(f32, f32, f32); 3] =
                    [(1.0, 1.0, 1.6), (2.76, 0.35, 3.2), (5.4, 0.12, 6.0)];
                let attack = (*t / 0.004).min(1.0);
                let mut s = 0.0;
                for (p, (ratio, amp, decay)) in phases.iter_mut().zip(PARTIALS) {
                    *p = (*p + TAU * *freq * ratio / sr) % TAU;
                    s += p.sin() * amp * (-*t * decay).exp();
                }
                let s = s * attack * *gain;
                ((s, s, false), *t > 3.0)
            }
        }
    }
}

/// Plays a recorded loop forever.
struct LoopPlayer {
    clip: Arc<Clip>,
    pos: usize,
}

impl LoopPlayer {
    fn next(&mut self) -> [f32; 2] {
        let f = self.clip.frames[self.pos];
        self.pos = (self.pos + 1) % self.clip.frames.len();
        f
    }
}

struct Cricket {
    freq: f32,
    pan: f32,
    /// Seconds until the next chirp.
    wait: f32,
    /// Remaining pulses in the current chirp, and time into the current pulse.
    pulses: u32,
    pulse_t: f32,
    phase: f32,
    gain: f32,
}

// ------------------------------------------------------------------ synth

pub struct Synth {
    sr: f32,
    rng: Rng,
    target: Ambience,
    level: Ambience,
    voices: Vec<Voice>,
    crickets: Vec<Cricket>,
    bird_wait: f32,
    // rain
    rain_pink: Pink,
    rain_hp: OnePole,
    rain_lp: OnePole,
    drop_wait: f32,
    // wind
    wind_brown: Brown,
    wind_bp: Svf,
    wind_t: f32,
    // window glass (outdoor low-pass), per channel
    glass: [OnePole; 2],
    /// Smoothed master gain (volume × not muted).
    gain: f32,
    pub volume: f32,
    pub muted: bool,
    /// Recorded sounds; any slot present here replaces its synthesised version.
    bank: Option<Arc<SampleBank>>,
    rain_loop: Option<LoopPlayer>,
    wind_loop: Option<LoopPlayer>,
    cricket_loop: Option<LoopPlayer>,
    bird_loop: Option<LoopPlayer>,
    /// Indoor sound beds for the room themes.
    beds: Beds,
    /// Background music (indoors, dry).
    pub radio: crate::radio::Radio,
    pub radio_volume: f32,
}

impl Synth {
    pub fn new(sample_rate: u32) -> Self {
        let mut rng = Rng(0x2545_f491);
        let crickets = (0..3)
            .map(|i| Cricket {
                freq: 4300.0 + i as f32 * 260.0 + rng.range(-60.0, 60.0),
                pan: [-0.6, 0.5, 0.1][i],
                wait: rng.range(0.1, 1.5),
                pulses: 0,
                pulse_t: 0.0,
                phase: 0.0,
                gain: [0.08, 0.055, 0.04][i],
            })
            .collect();
        Self {
            sr: sample_rate as f32,
            rng,
            target: Ambience::default(),
            level: Ambience::default(),
            voices: Vec::with_capacity(32),
            crickets,
            bird_wait: 1.0,
            rain_pink: Pink::default(),
            rain_hp: OnePole::default(),
            rain_lp: OnePole::default(),
            drop_wait: 0.0,
            wind_brown: Brown::default(),
            wind_bp: Svf::default(),
            wind_t: 0.0,
            glass: [OnePole::default(); 2],
            gain: 0.0,
            volume: 0.8,
            muted: false,
            bank: None,
            rain_loop: None,
            wind_loop: None,
            cricket_loop: None,
            bird_loop: None,
            beds: Beds::default(),
            radio: crate::radio::Radio::new(sample_rate),
            radio_volume: 0.5,
        }
    }

    fn pick(&mut self, slot: Slot) -> Option<Arc<Clip>> {
        let bank = self.bank.clone()?;
        let clips = bank.get(slot)?;
        let i = (self.rng.unit() * clips.len() as f32) as usize % clips.len();
        Some(clips[i].clone())
    }

    fn start_loop(&mut self, slot: Slot) -> Option<LoopPlayer> {
        let clip = self.pick(slot)?;
        // Start somewhere random so every launch doesn't sound identical.
        let pos = (self.rng.unit() * clip.frames.len() as f32) as usize % clip.frames.len();
        Some(LoopPlayer { clip, pos })
    }

    /// Use recorded sounds where available (called once they've been decoded).
    pub fn set_bank(&mut self, bank: Arc<SampleBank>) {
        self.bank = Some(bank);
        self.rain_loop = self.start_loop(Slot::Rain);
        self.wind_loop = self.start_loop(Slot::Wind);
        self.cricket_loop = self.start_loop(Slot::Crickets);
        self.bird_loop = self.start_loop(Slot::Birds);
    }

    /// A recorded one-shot for `slot` (falling back to `alt`), if any.
    fn clip_voice(
        &mut self,
        slot: Slot,
        alt: Option<Slot>,
        gain: f32,
        rate: f64,
        delay: f32,
        outdoor: bool,
    ) -> Option<Voice> {
        let clip = self.pick(slot).or_else(|| alt.and_then(|a| self.pick(a)))?;
        Some(Voice::Clip {
            clip,
            pos: 0.0,
            rate,
            gain,
            delay,
            outdoor,
        })
    }

    pub fn set_ambience(&mut self, a: Ambience) {
        self.target = a;
    }

    pub fn trigger(&mut self, sfx: Sfx) {
        if self.voices.len() > 48 {
            return;
        }
        // Recordings first.
        let vary = 0.94 + self.rng.unit() as f64 * 0.12; // small pitch/speed variation
        let recorded = match sfx {
            Sfx::PageTurn => self.clip_voice(Slot::PageTurn, None, 0.85, vary, 0.0, false),
            Sfx::PageLift => self
                .clip_voice(Slot::PageLift, None, 0.6, vary, 0.0, false)
                .or_else(|| self.clip_voice(Slot::PageTurn, None, 0.3, vary * 1.15, 0.0, false)),
            Sfx::Switch { on: true } => {
                self.clip_voice(Slot::SwitchOn, Some(Slot::SwitchOff), 0.7, 1.0, 0.0, false)
            }
            Sfx::Switch { on: false } => {
                self.clip_voice(Slot::SwitchOff, Some(Slot::SwitchOn), 0.7, 1.0, 0.0, false)
            }
            Sfx::Thunder { delay, loudness } => self.clip_voice(
                Slot::Thunder,
                None,
                1.35 * loudness.clamp(0.1, 1.0),
                vary,
                delay,
                true,
            ),
            Sfx::Chime { .. } | Sfx::Purr => None,
        };
        if let Some(v) = recorded {
            self.voices.push(v);
            return;
        }
        if let Sfx::Chime { rising } = sfx {
            // E5 → A5 (rising) or A5 → E5 (falling).
            let (a, b) = if rising {
                (659.3, 880.0)
            } else {
                (880.0, 659.3)
            };
            for (i, freq) in [a, b].into_iter().enumerate() {
                self.voices.push(Voice::Bell {
                    t: -0.32 * i as f32,
                    freq,
                    gain: 0.16,
                    phases: [0.0; 3],
                });
            }
            return;
        }
        if sfx == Sfx::Purr {
            self.voices.push(Voice::Purr {
                t: 0.0,
                lp1: OnePole::default(),
                lp2: OnePole::default(),
            });
            return;
        }
        let rng = &mut self.rng;
        let v = match sfx {
            Sfx::PageTurn => Voice::Paper {
                t: 0.0,
                dur: rng.range(0.38, 0.5),
                gain: 0.9,
                centre: rng.range(2200.0, 3000.0),
                bp: Svf::default(),
                hp: OnePole::default(),
                lp: OnePole::default(),
                crackle: 0.0,
            },
            Sfx::PageLift => Voice::Paper {
                t: 0.0,
                dur: 0.18,
                gain: 0.45,
                centre: 3400.0,
                bp: Svf::default(),
                hp: OnePole::default(),
                lp: OnePole::default(),
                crackle: 0.0,
            },
            Sfx::Switch { on } => Voice::Switch {
                t: 0.0,
                on,
                bp: Svf::default(),
            },
            Sfx::Thunder { delay, loudness } => Voice::Thunder {
                t: 0.0,
                delay,
                loud: loudness.clamp(0.1, 1.0),
                lp1: OnePole::default(),
                lp2: OnePole::default(),
                crack: OnePole::default(),
                brown: Brown::default(),
            },
            Sfx::Chime { .. } | Sfx::Purr => unreachable!("handled above"),
        };
        self.voices.push(v);
    }

    fn spawn_bird_phrase(&mut self) {
        let rng = &mut self.rng;
        let n = 2 + (rng.unit() * 5.0) as usize;
        let base = rng.range(2400.0, 4200.0);
        let pan = rng.range(-0.8, 0.8);
        let kind = (rng.unit() * 3.0) as u32;
        let mut start = 0.0;
        for i in 0..n {
            let (f0, f1, dur) = match kind {
                0 => (base, base * 1.5, 0.07),       // rising tweets
                1 => (base * 1.4, base * 0.8, 0.11), // falling whistles
                _ => (base * (1.0 + 0.1 * (i % 2) as f32), base * 1.2, 0.05), // trills
            };
            self.voices.push(Voice::Chirp {
                t: -start,
                dur,
                f0,
                f1,
                gain: 0.05 * rng.range(0.6, 1.0),
                pan,
                phase: 0.0,
            });
            start += dur + rng.range(0.03, 0.12);
        }
    }

    /// Fill an interleaved buffer with `channels` channels.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let sr = self.sr;
        let dt = 1.0 / sr;
        let ch = channels.max(1);
        for frame in out.chunks_mut(ch) {
            // Smooth ambience (≈ 1.5 s) and master gain (≈ 50 ms) to avoid jumps/clicks.
            let k = dt / 1.5;
            self.level.rain += (self.target.rain - self.level.rain) * k;
            self.level.wind += (self.target.wind - self.level.wind) * k;
            self.level.crickets += (self.target.crickets - self.level.crickets) * k;
            self.level.birds += (self.target.birds - self.level.birds) * k;
            self.level.rails += (self.target.rails - self.level.rails) * k;
            self.level.fire += (self.target.fire - self.level.fire) * k;
            self.level.cafe += (self.target.cafe - self.level.cafe) * k;
            let goal = if self.muted {
                0.0
            } else {
                self.volume.clamp(0.0, 1.0)
            };
            self.gain += (goal - self.gain) * (dt / 0.05);

            let (mut out_l, mut out_r) = (0.0f32, 0.0f32); // outdoor (through glass)
            let (mut in_l, mut in_r) = (0.0f32, 0.0f32); // indoor (dry)
            let music = self.radio.next_frame();
            in_l += music[0] * self.radio_volume;
            in_r += music[1] * self.radio_volume;
            let bed = self.beds.next(&self.level, &mut self.rng, sr, dt);
            in_l += bed[0];
            in_r += bed[1];

            // Rain hiss + droplets.
            let rain = self.level.rain;
            if let Some(p) = &mut self.rain_loop {
                let f = p.next();
                out_l += f[0] * rain * 0.75;
                out_r += f[1] * rain * 0.75;
            } else if rain > 0.001 {
                let n = self.rain_pink.next(self.rng.next());
                let hiss = self.rain_lp.lp(self.rain_hp.hp(n, 500.0, sr), 6000.0, sr) * rain * 0.32;
                out_l += hiss;
                out_r += hiss * 0.95;
                self.drop_wait -= dt;
                if self.drop_wait <= 0.0 {
                    self.drop_wait = self.rng.range(0.002, 0.08) / (0.2 + rain);
                    let f = self.rng.range(1800.0, 5500.0);
                    self.voices.push(Voice::Chirp {
                        t: 0.0,
                        dur: 0.012,
                        f0: f,
                        f1: f * 0.7,
                        gain: 0.04 * rain * self.rng.range(0.3, 1.0),
                        pan: self.rng.range(-0.9, 0.9),
                        phase: 0.0,
                    });
                }
            }

            // Wind with gusts.
            let wind = self.level.wind;
            if let Some(p) = &mut self.wind_loop {
                let f = p.next();
                out_l += f[0] * wind * 0.7;
                out_r += f[1] * wind * 0.7;
            } else if wind > 0.001 {
                self.wind_t += dt;
                let gust =
                    0.6 + 0.4 * (self.wind_t * 0.23).sin() * (self.wind_t * 0.61 + 1.3).sin();
                let freq = 280.0 + 220.0 * (self.wind_t * 0.17).sin() + 300.0 * gust;
                let b = self.wind_brown.next(self.rng.next());
                let w = self.wind_bp.bp(b, freq, 1.6, sr) * wind * gust * 0.7;
                out_l += w;
                out_r += w * (0.8 + 0.2 * (self.wind_t * 0.3).cos());
            }

            // Crickets.
            let cricket_lvl = self.level.crickets;
            if let Some(p) = &mut self.cricket_loop {
                let f = p.next();
                out_l += f[0] * cricket_lvl * 0.6;
                out_r += f[1] * cricket_lvl * 0.6;
            } else if cricket_lvl > 0.001 {
                for c in &mut self.crickets {
                    if c.pulses == 0 {
                        c.wait -= dt;
                        if c.wait <= 0.0 {
                            c.pulses = 3 + (self.rng.unit() * 2.0) as u32;
                            c.pulse_t = 0.0;
                            c.wait = self.rng.range(0.45, 1.1);
                        }
                        continue;
                    }
                    // Pulses of 18 ms every 33 ms.
                    c.pulse_t += dt;
                    c.phase += TAU * c.freq / sr;
                    let on = c.pulse_t < 0.018;
                    let env = if on {
                        (c.pulse_t / 0.018 * std::f32::consts::PI).sin()
                    } else {
                        0.0
                    };
                    let s = c.phase.sin() * env * c.gain * cricket_lvl;
                    out_l += s * (1.0 - c.pan);
                    out_r += s * (1.0 + c.pan);
                    if c.pulse_t >= 0.033 {
                        c.pulse_t = 0.0;
                        c.pulses -= 1;
                    }
                }
            }

            // Birds.
            if let Some(p) = &mut self.bird_loop {
                let f = p.next();
                out_l += f[0] * self.level.birds * 0.6;
                out_r += f[1] * self.level.birds * 0.6;
            } else if self.level.birds > 0.02 {
                self.bird_wait -= dt;
                if self.bird_wait <= 0.0 {
                    self.bird_wait = self.rng.range(1.0, 5.0) / (0.3 + self.level.birds);
                    self.spawn_bird_phrase();
                }
            }

            // Voices.
            let mut i = 0;
            let birds = self.level.birds.max(0.25);
            while i < self.voices.len() {
                let is_chirp = matches!(self.voices[i], Voice::Chirp { dur, .. } if dur > 0.02);
                let ((l, r, outdoor), done) = self.voices[i].sample(&mut self.rng, sr);
                let scale = if is_chirp { birds } else { 1.0 };
                if outdoor {
                    out_l += l * scale;
                    out_r += r * scale;
                } else {
                    in_l += l;
                    in_r += r;
                }
                if done {
                    self.voices.swap_remove(i);
                } else {
                    i += 1;
                }
            }

            // Window glass: outdoor sound loses its top end.
            // Through the glass: a gentle top-end roll-off (crickets at 4–8 kHz still carry).
            let gl = self.glass[0].lp(out_l, 5500.0, sr);
            let gr = self.glass[1].lp(out_r, 5500.0, sr);
            let mut l = (gl + in_l) * self.gain;
            let mut r = (gr + in_r) * self.gain;
            // Soft clip.
            l = l.tanh();
            r = r.tanh();
            match ch {
                1 => frame[0] = (l + r) * 0.5,
                _ => {
                    frame[0] = l;
                    frame[1] = r;
                    for extra in frame.iter_mut().skip(2) {
                        *extra = 0.0;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn bank_with(slot: Slot, frames: usize) -> Arc<SampleBank> {
        let clip = Arc::new(Clip {
            frames: vec![[0.5, -0.5]; frames],
        });
        let mut clips = HashMap::new();
        clips.insert(slot, vec![clip]);
        Arc::new(SampleBank { clips })
    }

    #[test]
    fn recordings_replace_synthesis() {
        let mut s = Synth::new(8000);
        s.set_bank(bank_with(Slot::PageTurn, 800));
        s.trigger(Sfx::PageTurn);
        assert!(matches!(s.voices[0], Voice::Clip { .. }));
        // Without a recording the synthesised version is used.
        s.trigger(Sfx::Switch { on: true });
        assert!(matches!(s.voices[1], Voice::Switch { .. }));
        let mut buf = vec![0.0; 8000 * 2];
        s.render(&mut buf, 2);
        assert!(s.voices.is_empty(), "both one-shots finished");
    }

    #[test]
    fn recorded_loops_play_at_the_ambience_level() {
        let mut s = Synth::new(8000);
        s.set_bank(bank_with(Slot::Crickets, 100));
        s.set_ambience(Ambience {
            crickets: 1.0,
            ..Default::default()
        });
        let mut buf = vec![0.0; 8000 * 2 * 4];
        s.render(&mut buf, 2);
        assert!(buf[buf.len() - 2].abs() > 0.05);
    }

    fn rms(buf: &[f32]) -> f32 {
        (buf.iter().map(|s| s * s).sum::<f32>() / buf.len() as f32).sqrt()
    }

    fn run(synth: &mut Synth, secs: f32) -> Vec<f32> {
        let mut buf = vec![0.0; (synth.sr * secs) as usize * 2];
        synth.render(&mut buf, 2);
        buf
    }

    #[test]
    fn silent_by_default_and_when_muted() {
        let mut s = Synth::new(48_000);
        assert!(rms(&run(&mut s, 0.5)) < 1e-4);
        s.set_ambience(Ambience {
            rain: 1.0,
            wind: 1.0,
            crickets: 1.0,
            birds: 1.0,
            rails: 1.0,
            fire: 1.0,
            cafe: 1.0,
        });
        s.muted = true;
        let buf = run(&mut s, 2.0);
        assert!(rms(&buf[buf.len() / 2..]) < 1e-4);
    }

    #[test]
    fn layers_and_effects_make_bounded_sound() {
        let mut s = Synth::new(48_000);
        s.set_ambience(Ambience {
            rain: 1.0,
            wind: 0.6,
            crickets: 1.0,
            birds: 1.0,
            rails: 1.0,
            fire: 1.0,
            cafe: 1.0,
        });
        s.trigger(Sfx::PageTurn);
        s.trigger(Sfx::Switch { on: true });
        s.trigger(Sfx::Thunder {
            delay: 0.2,
            loudness: 1.0,
        });
        let buf = run(&mut s, 4.0);
        let level = rms(&buf[buf.len() / 2..]);
        assert!(level > 0.01, "audible: {level}");
        assert!(buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }

    #[test]
    fn one_shots_finish() {
        let mut s = Synth::new(44_100);
        s.trigger(Sfx::PageTurn);
        s.trigger(Sfx::PageLift);
        s.trigger(Sfx::Switch { on: false });
        run(&mut s, 1.0);
        assert!(s.voices.is_empty());
    }

    #[test]
    fn mono_output_works() {
        let mut s = Synth::new(22_050);
        s.trigger(Sfx::PageTurn);
        let mut buf = vec![0.0; 22_050];
        s.render(&mut buf, 1);
        assert!(rms(&buf) > 1e-3);
    }

    #[test]
    fn purr_is_audible_and_ends() {
        let mut s = Synth::new(16000);
        s.trigger(Sfx::Purr);
        let mut buf = vec![0.0; 16000 * 2 * 5];
        s.render(&mut buf, 2);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let rms = (buf.iter().map(|v| v * v).sum::<f32>() / buf.len() as f32).sqrt();
        assert!(peak > 0.02 && peak <= 1.0, "peak {peak}");
        assert!(rms > 0.003, "rms {rms}");
        assert!(s.voices.is_empty());
    }
}
