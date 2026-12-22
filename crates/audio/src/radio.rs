//! The desk radio: endless, generated background music, so there is nothing to
//! license and no two evenings sound the same.
//!
//! * **Lofi**: swung boom-bap drums, a warm electric piano playing jazzy 7th-chord
//!   progressions, a round bass, the odd melody note and vinyl crackle, through a soft
//!   low-pass, as if from a small radio. A new progression and key every couple of
//!   minutes.
//! * **Ambient**: slow evolving pads and sparse glassy notes, no drums.

use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Station {
    #[default]
    Off,
    Lofi,
    Ambient,
}

impl Station {
    pub const ALL: [Self; 3] = [Self::Off, Self::Lofi, Self::Ambient];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Lofi => "Lofi beats",
            Self::Ambient => "Ambient",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Lofi => "lofi",
            Self::Ambient => "ambient",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == s)
    }
}

#[derive(Clone)]
struct Rng(u32);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next_u32() % 1_000_000) as f32 / 1_000_000.0
    }
    fn noise(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.next_u32() as usize % xs.len()]
    }
}

fn midi_hz(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}

/// Chord shapes as semitones above the root (7th chords, jazz-style voicings).
const MAJ7: [i32; 4] = [0, 4, 7, 11];
const MIN7: [i32; 4] = [0, 3, 7, 10];
const DOM7: [i32; 4] = [0, 4, 7, 10];
const MIN9: [i32; 4] = [0, 3, 10, 14];
const MAJ9: [i32; 4] = [0, 7, 11, 14];

/// Progressions: (degree in semitones from the key, chord).
const PROGRESSIONS: [[(i32, [i32; 4]); 4]; 6] = [
    [(2, MIN7), (7, DOM7), (0, MAJ7), (9, MIN7)], // ii V I vi
    [(0, MAJ7), (4, MIN7), (9, MIN9), (5, MAJ9)], // I iii vi IV
    [(9, MIN9), (5, MAJ7), (0, MAJ9), (7, DOM7)], // vi IV I V
    [(5, MAJ7), (4, MIN7), (2, MIN7), (0, MAJ9)], // IV iii ii I
    [(0, MIN9), (5, MIN7), (10, DOM7), (3, MAJ7)], // i iv bVII bIII
    [(2, MIN9), (7, DOM7), (4, MIN7), (9, MIN7)], // ii V iii vi
];

/// A sound playing on the radio.
enum Note {
    /// FM electric piano: a bell-like attack mellowing into a sine.
    Piano {
        t: f32,
        delay: f32,
        freq: f32,
        amp: f32,
        pan: f32,
        pc: f32,
        pm: f32,
    },
    Bass {
        t: f32,
        delay: f32,
        freq: f32,
        amp: f32,
        dur: f32,
        phase: f32,
    },
    Kick {
        t: f32,
        delay: f32,
        amp: f32,
        phase: f32,
    },
    Snare {
        t: f32,
        delay: f32,
        amp: f32,
        bp: f32,
        bp2: f32,
        phase: f32,
    },
    Hat {
        t: f32,
        delay: f32,
        amp: f32,
        hp: f32,
    },
    /// Ambient pad: a few detuned sines with a slow swell.
    Pad {
        t: f32,
        freq: f32,
        amp: f32,
        dur: f32,
        phases: [f32; 3],
        pan: f32,
    },
}

impl Note {
    /// (left, right), finished
    fn sample(&mut self, rng: &mut Rng, sr: f32) -> ([f32; 2], bool) {
        let dt = 1.0 / sr;
        let waiting = |t: &mut f32, delay: &mut f32| {
            if *delay > 0.0 {
                *delay -= dt;
                true
            } else {
                *t += dt;
                false
            }
        };
        match self {
            Note::Piano {
                t,
                delay,
                freq,
                amp,
                pan,
                pc,
                pm,
            } => {
                if waiting(t, delay) {
                    return ([0.0; 2], false);
                }
                *pm = (*pm + TAU * *freq / sr) % TAU;
                let index = 1.6 * (-*t * 7.0).exp() + 0.25;
                *pc = (*pc + TAU * *freq / sr) % TAU;
                let s = (*pc + index * pm.sin()).sin();
                let env = (*t / 0.004).min(1.0) * (-*t * 0.9).exp();
                let v = s * env * *amp;
                ([v * (1.0 - *pan), v * (1.0 + *pan)], *t > 4.5)
            }
            Note::Bass {
                t,
                delay,
                freq,
                amp,
                dur,
                phase,
            } => {
                if waiting(t, delay) {
                    return ([0.0; 2], false);
                }
                *phase = (*phase + TAU * *freq / sr) % TAU;
                let s = phase.sin() + 0.25 * (2.0 * *phase).sin();
                let env = (*t / 0.01).min(1.0) * (1.0 - (*t / *dur).clamp(0.0, 1.0)).powf(0.6);
                let v = (s * 1.3).tanh() * env * *amp;
                ([v, v], *t > *dur)
            }
            Note::Kick {
                t,
                delay,
                amp,
                phase,
            } => {
                if waiting(t, delay) {
                    return ([0.0; 2], false);
                }
                let f = 46.0 + 80.0 * (-*t * 28.0).exp();
                *phase = (*phase + TAU * f / sr) % TAU;
                let v = phase.sin() * (-*t * 9.0).exp() * *amp;
                ([v, v], *t > 0.45)
            }
            Note::Snare {
                t,
                delay,
                amp,
                bp,
                bp2,
                phase,
            } => {
                if waiting(t, delay) {
                    return ([0.0; 2], false);
                }
                // Band-limited noise (two one-pole stages) plus a short body tone.
                let n = rng.noise();
                *bp += (n - *bp) * 0.35;
                *bp2 += (*bp - *bp2) * 0.2;
                let noise = *bp - *bp2;
                *phase = (*phase + TAU * 185.0 / sr) % TAU;
                let v = (noise * 2.2 * (-*t * 16.0).exp() + phase.sin() * 0.5 * (-*t * 30.0).exp())
                    * *amp;
                ([v * 0.95, v], *t > 0.3)
            }
            Note::Hat { t, delay, amp, hp } => {
                if waiting(t, delay) {
                    return ([0.0; 2], false);
                }
                let n = rng.noise();
                let hi = n - *hp;
                *hp += (n - *hp) * 0.25;
                let v = hi * (-*t * 55.0).exp() * *amp;
                ([v * 1.1, v * 0.9], *t > 0.12)
            }
            Note::Pad {
                t,
                freq,
                amp,
                dur,
                phases,
                pan,
            } => {
                *t += dt;
                let mut s = 0.0;
                for (k, p) in phases.iter_mut().enumerate() {
                    let detune = [1.0, 1.0035, 0.9968][k];
                    *p = (*p + TAU * *freq * detune / sr) % TAU;
                    s += p.sin();
                }
                let x = (*t / *dur).clamp(0.0, 1.0);
                let env = (x * std::f32::consts::PI).sin().powi(2);
                let v = s / 3.0 * env * *amp;
                ([v * (1.0 - *pan), v * (1.0 + *pan)], *t > *dur)
            }
        }
    }
}

pub struct Radio {
    pub station: Station,
    sr: f32,
    rng: Rng,
    notes: Vec<Note>,
    /// Lofi clock: seconds into the current 16th note, which 16th, which bar.
    step_t: f32,
    step: u32,
    bar: u32,
    bpm: f32,
    key: i32,
    progression: usize,
    /// Ambient clock.
    pad_wait: f32,
    glass_wait: f32,
    // Master colour: warm low-pass, gentle saturation, vinyl.
    lp: [f32; 2],
    crackle_wait: f32,
    hiss_lp: f32,
    gain: f32,
}

impl Radio {
    pub fn new(sample_rate: u32) -> Self {
        let mut r = Self {
            station: Station::Off,
            sr: sample_rate as f32,
            rng: Rng(0x2545_f491),
            notes: Vec::new(),
            step_t: 0.0,
            step: 0,
            bar: 0,
            bpm: 74.0,
            key: 0,
            progression: 0,
            pad_wait: 0.0,
            glass_wait: 2.0,
            lp: [0.0; 2],
            crackle_wait: 0.0,
            hiss_lp: 0.0,
            gain: 0.0,
        };
        r.new_song();
        r
    }

    pub fn set_station(&mut self, s: Station) {
        if s != self.station {
            self.station = s;
            self.notes.clear();
            self.step = 0;
            self.step_t = 0.0;
            self.bar = 0;
            self.pad_wait = 0.0;
            self.new_song();
            if s == Station::Lofi {
                self.lofi_step();
            }
        }
    }

    fn new_song(&mut self) {
        self.key = self.rng.next_u32() as i32 % 12;
        self.progression = self.rng.next_u32() as usize % PROGRESSIONS.len();
        self.bpm = 68.0 + self.rng.unit() * 14.0;
    }

    fn chord(&self) -> (i32, [i32; 4]) {
        let (deg, shape) = PROGRESSIONS[self.progression][(self.bar % 4) as usize];
        (48 + (self.key + deg).rem_euclid(12), shape)
    }

    /// One 16th-note step of the lofi pattern.
    fn lofi_step(&mut self) {
        let s = self.step % 16;
        let beat = 60.0 / self.bpm;
        let r = &mut self.rng;
        let humanise = |r: &mut Rng| r.unit() * 0.012;
        // Drums: kick on 1 and the "and" of 3 (sometimes), snare on 2 and 4.
        if s == 0 || (s == 10 && r.unit() < 0.7) || (s == 7 && r.unit() < 0.2) {
            self.notes.push(Note::Kick {
                t: 0.0,
                delay: humanise(r),
                amp: 0.55,
                phase: 0.0,
            });
        }
        if s == 4 || s == 12 {
            self.notes.push(Note::Snare {
                t: 0.0,
                delay: humanise(r) + 0.01,
                amp: 0.28,
                bp: 0.0,
                bp2: 0.0,
                phase: 0.0,
            });
        } else if r.unit() < 0.05 {
            self.notes.push(Note::Snare {
                t: 0.0,
                delay: humanise(r),
                amp: 0.07,
                bp: 0.0,
                bp2: 0.0,
                phase: 0.0,
            });
        }
        if s % 2 == 0 && r.unit() < 0.9 {
            let accent = if s % 4 == 0 { 0.12 } else { 0.07 };
            self.notes.push(Note::Hat {
                t: 0.0,
                delay: humanise(r),
                amp: accent * (0.7 + r.unit() * 0.5),
                hp: 0.0,
            });
        }
        let (root, shape) = self.chord();
        // Bass: root on beat 1, a fifth or octave later in the bar.
        if s == 0 || (s == 8 && self.rng.unit() < 0.6) || (s == 14 && self.rng.unit() < 0.25) {
            let note = match s {
                0 => root - 12,
                8 => root - 12 + self.rng.pick(&[0, 7, 12]),
                _ => root - 12 + self.rng.pick(&[5, 7, 10]),
            };
            self.notes.push(Note::Bass {
                t: 0.0,
                delay: 0.0,
                freq: midi_hz(note as f32),
                amp: 0.3,
                dur: beat * if s == 0 { 1.6 } else { 0.9 },
                phase: 0.0,
            });
        }
        // Piano: the chord on beat 1 (lazily strummed), sometimes pushed on the "and".
        let hit =
            s == 0 || (s == 6 && self.rng.unit() < 0.35) || (s == 11 && self.rng.unit() < 0.2);
        if hit {
            let soft = if s == 0 { 1.0 } else { 0.6 };
            for (i, iv) in shape.iter().enumerate() {
                let n = root + 12 + iv;
                self.notes.push(Note::Piano {
                    t: 0.0,
                    delay: i as f32 * 0.018 + self.rng.unit() * 0.01,
                    freq: midi_hz(n as f32),
                    amp: 0.085 * soft,
                    pan: (i as f32 - 1.5) * 0.18,
                    pc: 0.0,
                    pm: 0.0,
                });
            }
        }
        // A sparse melody from the chord and pentatonic scale, up an octave.
        if s % 2 == 0 && self.rng.unit() < 0.11 {
            let scale = [0, 2, 4, 7, 9, 12, 14];
            let n = 72
                + (self.key + self.rng.pick(&scale)).rem_euclid(12)
                + if self.rng.unit() < 0.3 { 12 } else { 0 };
            self.notes.push(Note::Piano {
                t: 0.0,
                delay: self.rng.unit() * 0.02,
                freq: midi_hz(n as f32),
                amp: 0.06,
                pan: self.rng.noise() * 0.4,
                pc: 0.0,
                pm: 0.0,
            });
        }
    }

    fn ambient_tick(&mut self, dt: f32) {
        self.pad_wait -= dt;
        if self.pad_wait <= 0.0 {
            // A new chord every ~9 s, overlapping the last one.
            self.bar += 1;
            if self.bar % 8 == 0 {
                self.new_song();
            }
            let (root, shape) = self.chord();
            for (i, iv) in shape.iter().enumerate() {
                self.notes.push(Note::Pad {
                    t: 0.0,
                    freq: midi_hz((root + iv) as f32),
                    amp: 0.11 - i as f32 * 0.012,
                    dur: 14.0,
                    phases: [
                        self.rng.unit() * TAU,
                        self.rng.unit() * TAU,
                        self.rng.unit() * TAU,
                    ],
                    pan: (i as f32 - 1.5) * 0.25,
                });
            }
            self.pad_wait = 9.0;
        }
        self.glass_wait -= dt;
        if self.glass_wait <= 0.0 {
            let (root, shape) = self.chord();
            let n = root + 24 + self.rng.pick(&shape);
            self.notes.push(Note::Piano {
                t: 0.0,
                delay: 0.0,
                freq: midi_hz(n as f32),
                amp: 0.035,
                pan: self.rng.noise() * 0.6,
                pc: 0.0,
                pm: 0.0,
            });
            self.glass_wait = 1.5 + self.rng.unit() * 4.0;
        }
    }

    /// The next stereo frame (already at radio level, before the master volume).
    pub fn next_frame(&mut self) -> [f32; 2] {
        let dt = 1.0 / self.sr;
        let target = if self.station == Station::Off {
            0.0
        } else {
            1.0
        };
        self.gain += (target - self.gain) * dt / 0.8;
        if self.gain < 1e-4 && self.station == Station::Off {
            self.notes.clear();
            return [0.0; 2];
        }
        match self.station {
            Station::Lofi => {
                let sixteenth = 60.0 / self.bpm / 4.0;
                // Swing: even 16ths are longer than odd ones.
                let len = sixteenth * if self.step % 2 == 0 { 1.16 } else { 0.84 };
                self.step_t += dt;
                if self.step_t >= len {
                    self.step_t -= len;
                    self.step += 1;
                    if self.step % 16 == 0 {
                        self.bar += 1;
                        // A new tune every 32 bars (about two minutes).
                        if self.bar % 32 == 0 {
                            self.new_song();
                        }
                    }
                    self.lofi_step();
                }
            }
            Station::Ambient => self.ambient_tick(dt),
            Station::Off => {}
        }
        let mut mix = [0.0f32; 2];
        let rng = &mut self.rng;
        let sr = self.sr;
        self.notes.retain_mut(|n| {
            let (s, done) = n.sample(rng, sr);
            mix[0] += s[0];
            mix[1] += s[1];
            !done
        });
        if self.notes.len() > 96 {
            self.notes.drain(..self.notes.len() - 96);
        }
        // Vinyl: soft hiss and the odd crackle (lofi only).
        if self.station == Station::Lofi {
            let n = self.rng.noise();
            self.hiss_lp += (n - self.hiss_lp) * 0.08;
            let mut v = self.hiss_lp * 0.012;
            self.crackle_wait -= dt;
            if self.crackle_wait <= 0.0 {
                self.crackle_wait = self.rng.unit() * 0.25;
                v += self.rng.noise() * 0.08;
            }
            mix[0] += v;
            mix[1] += v;
        }
        // Warm it up: low-pass around 3.2 kHz (a bit darker for ambient) and saturate.
        let cutoff = if self.station == Station::Ambient {
            2400.0
        } else {
            3200.0
        };
        let a = 1.0 - (-TAU * cutoff / self.sr).exp();
        for (c, x) in mix.iter_mut().enumerate() {
            self.lp[c] += a * (*x - self.lp[c]);
            *x = (self.lp[c] * 1.4).tanh() * 0.75 * self.gain;
        }
        mix
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(station: Station, secs: f32) -> Vec<[f32; 2]> {
        let mut r = Radio::new(16_000);
        r.set_station(station);
        (0..(16_000.0 * secs) as usize)
            .map(|_| r.next_frame())
            .collect()
    }

    #[test]
    fn stations_make_music_within_range() {
        for st in [Station::Lofi, Station::Ambient] {
            let out = render(st, 12.0);
            let peak = out.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
            let rms =
                (out.iter().flatten().map(|v| v * v).sum::<f32>() / (out.len() * 2) as f32).sqrt();
            assert!(peak < 1.0, "{st:?} peak {peak}");
            assert!(rms > 0.01, "{st:?} is audible: {rms}");
        }
        assert!(render(Station::Off, 1.0).iter().all(|f| f[0] == 0.0));
    }

    #[test]
    fn station_keys_round_trip() {
        for s in Station::ALL {
            assert_eq!(Station::from_key(s.key()), Some(s));
        }
    }
}
