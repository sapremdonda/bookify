//! Interactive page-turn state machine.
//!
//! The turn always involves *one sheet*: the one between spread `sheet` and
//! `sheet + 1`. At θ = 0 that sheet lies on the right (spread `sheet` is showing), at
//! θ = π it lies on the left (spread `sheet + 1`). Turning forward from spread `k`
//! uses sheet `k`; turning backward from spread `k` uses sheet `k - 1`.
//!
//! Inputs:
//! * drag: [`PageTurner::begin_drag`] → [`PageTurner::drag_to`] → [`PageTurner::release`]
//! * click / wheel / arrow keys: [`PageTurner::flip`] (rapid presses queue up and
//!   speed the animation, so holding → skims through the book)
//!
//! [`PageTurner::update`] advances time and reports when the displayed spread changes.

use std::f32::consts::PI;

use crate::geometry::{solve_theta_for_edge, BookGeometry, CurlParams, TurnDir};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Following the mouse: θ chases the value that puts the held edge under the cursor
    /// (`edge_x`, world units, spine at 0).
    Dragging { target_theta: f32, edge_x: f32 },
    /// Easing from `from` to `to` over `duration` seconds.
    Animating {
        from: f32,
        to: f32,
        elapsed: f32,
        duration: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveTurn {
    /// The sheet between spread `sheet` and `sheet + 1`.
    pub sheet: usize,
    pub curl: CurlParams,
    phase: Phase,
}

impl ActiveTurn {
    /// Progress 0..1 from spread `sheet` (0) to `sheet + 1` (1).
    pub fn progress(&self) -> f32 {
        self.curl.theta / PI
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.phase, Phase::Dragging { .. })
    }
}

/// Emitted by [`PageTurner::update`] when a turn finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnSettled {
    /// The spread that is now fully visible.
    pub spread: usize,
    /// `false` if the reader let go early and the page fell back.
    pub turned: bool,
}

#[derive(Debug, Clone)]
pub struct PageTurner {
    active: Option<ActiveTurn>,
    /// Extra flips requested while animating (+ forward, − backward).
    queued: i32,
    /// Spread shown when nothing is turning.
    spread: usize,
    last_spread: usize,
    /// Seconds for a full, unhurried turn.
    pub turn_duration: f32,
}

impl PageTurner {
    pub fn new(spread: usize, last_spread: usize) -> Self {
        Self {
            active: None,
            queued: 0,
            spread,
            last_spread,
            turn_duration: 0.75,
        }
    }

    pub fn active(&self) -> Option<&ActiveTurn> {
        self.active.as_ref()
    }

    pub fn spread(&self) -> usize {
        self.spread
    }

    pub fn is_idle(&self) -> bool {
        self.active.is_none()
    }

    /// Jump without animation (TOC / page jump / opening a book).
    pub fn jump_to(&mut self, spread: usize, last_spread: usize) {
        self.active = None;
        self.queued = 0;
        self.last_spread = last_spread;
        self.spread = spread.min(last_spread);
    }

    /// Spread that will be showing once everything in flight has settled.
    pub fn destination(&self) -> usize {
        let base = match &self.active {
            Some(t) => match t.phase {
                Phase::Animating { to, .. } if to > PI * 0.5 => t.sheet + 1,
                Phase::Animating { .. } => t.sheet,
                Phase::Dragging { .. } => self.spread,
            },
            None => self.spread,
        };
        (base as i64 + self.queued as i64).clamp(0, self.last_spread as i64) as usize
    }

    fn can_turn(&self, from: usize, dir: TurnDir) -> bool {
        match dir {
            TurnDir::Forward => from < self.last_spread,
            TurnDir::Backward => from > 0,
        }
    }

    fn start(&mut self, dir: TurnDir, grab_v: f32, lift: f32, phase_drag: bool) -> bool {
        if !self.can_turn(self.spread, dir) {
            return false;
        }
        let (sheet, theta) = match dir {
            TurnDir::Forward => (self.spread, 0.0),
            TurnDir::Backward => (self.spread - 1, PI),
        };
        let to = if dir == TurnDir::Forward { PI } else { 0.0 };
        self.active = Some(ActiveTurn {
            sheet,
            curl: CurlParams {
                theta,
                dir,
                lift,
                grab_v,
            },
            phase: if phase_drag {
                Phase::Dragging {
                    target_theta: theta,
                    edge_x: if dir == TurnDir::Forward {
                        f32::INFINITY
                    } else {
                        f32::NEG_INFINITY
                    },
                }
            } else {
                Phase::Animating {
                    from: theta,
                    to,
                    elapsed: 0.0,
                    duration: self.turn_duration,
                }
            },
        });
        true
    }

    /// Animated flip (keyboard / wheel / click). Returns `false` at either end of the book.
    pub fn flip(&mut self, dir: TurnDir) -> bool {
        if self.active.is_some() {
            let dest = self.destination();
            if !self.can_turn(dest, dir) {
                return false;
            }
            self.queued += dir.sign() as i32;
            return true;
        }
        // Held slightly below centre so the bottom corner leads a little.
        self.start(dir, 0.3, 0.0, false)
    }

    /// Start dragging. `side` is which page was grabbed; `grab_v` is 0 (bottom) ..= 1 (top).
    pub fn begin_drag(&mut self, side: TurnDir, grab_v: f32) -> bool {
        if self.active.is_some() {
            return false;
        }
        self.start(side, grab_v.clamp(0.0, 1.0), 1.0, true)
    }

    /// Move the held edge towards world-space `x` (spine at 0).
    pub fn drag_to(&mut self, x: f32, geom: &BookGeometry) {
        if let Some(t) = &mut self.active {
            if let Phase::Dragging {
                target_theta,
                edge_x,
            } = &mut t.phase
            {
                let probe = CurlParams {
                    lift: 1.0,
                    ..t.curl
                };
                *target_theta = solve_theta_for_edge(x, probe, geom.page_w);
                *edge_x = x;
            }
        }
    }

    /// Let go. `velocity_x` (world units / second) lets a quick flick complete the turn
    /// even if the page has not crossed the spine yet.
    pub fn release(&mut self, velocity_x: f32) {
        let duration = self.turn_duration;
        if let Some(t) = &mut self.active {
            if let Phase::Dragging { edge_x, .. } = t.phase {
                let theta = t.curl.theta;
                const FLICK: f32 = 1.2;
                // Complete if the held edge was carried across the spine (unless flicked
                // back), or flicked hard enough in the turn direction.
                let complete = match t.curl.dir {
                    TurnDir::Forward => velocity_x < -FLICK || (edge_x < 0.0 && velocity_x < FLICK),
                    TurnDir::Backward => {
                        velocity_x > FLICK || (edge_x > 0.0 && velocity_x > -FLICK)
                    }
                };
                let forward_end = (t.curl.dir == TurnDir::Forward) == complete;
                let to = if forward_end { PI } else { 0.0 };
                let dist = (to - theta).abs() / PI;
                t.phase = Phase::Animating {
                    from: theta,
                    to,
                    elapsed: 0.0,
                    duration: (duration * dist.sqrt()).max(0.12),
                };
            }
        }
    }

    /// Advance by `dt` seconds.
    pub fn update(&mut self, dt: f32) -> Option<TurnSettled> {
        let speedup = 1.0 + self.queued.unsigned_abs().min(4) as f32 * 0.6;
        let t = self.active.as_mut()?;

        // Lift fades in while held, out while animating.
        let lift_goal = if t.is_dragging() { 1.0 } else { 0.0 };
        t.curl.lift += (lift_goal - t.curl.lift) * (1.0 - (-dt * 6.0).exp());

        let finished_forward = match &mut t.phase {
            Phase::Dragging { target_theta, .. } => {
                // Critically-damped-ish chase so mouse jitter doesn't shake the page.
                t.curl.theta += (*target_theta - t.curl.theta) * (1.0 - (-dt * 18.0).exp());
                return None;
            }
            Phase::Animating {
                from,
                to,
                elapsed,
                duration,
            } => {
                *elapsed += dt * speedup;
                let x = (*elapsed / *duration).min(1.0);
                t.curl.theta = *from + (*to - *from) * ease_in_out(x);
                if x < 1.0 {
                    return None;
                }
                *to > PI * 0.5
            }
        };

        let new_spread = if finished_forward {
            t.sheet + 1
        } else {
            t.sheet
        };
        let turned = new_spread != self.spread;
        self.spread = new_spread;
        self.active = None;

        if self.queued != 0 {
            let dir = if self.queued > 0 {
                TurnDir::Forward
            } else {
                TurnDir::Backward
            };
            self.queued -= dir.sign() as i32;
            if !self.start(dir, 0.3, 0.0, false) {
                self.queued = 0;
            }
        }
        Some(TurnSettled {
            spread: self.spread,
            turned,
        })
    }
}

/// Smooth start, slightly faster middle, gentle landing.
fn ease_in_out(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &mut PageTurner, secs: f32) -> Vec<TurnSettled> {
        let mut out = Vec::new();
        let dt = 1.0 / 120.0;
        let mut s = 0.0;
        while s < secs {
            out.extend(t.update(dt));
            s += dt;
        }
        out
    }

    #[test]
    fn flip_forward_and_back() {
        let mut t = PageTurner::new(0, 5);
        assert!(
            !t.flip(TurnDir::Backward),
            "cannot go before the first spread"
        );
        assert!(t.flip(TurnDir::Forward));
        assert_eq!(t.active().unwrap().sheet, 0);
        let ev = run(&mut t, 2.0);
        assert_eq!(
            ev,
            vec![TurnSettled {
                spread: 1,
                turned: true
            }]
        );
        assert!(t.flip(TurnDir::Backward));
        assert_eq!(t.active().unwrap().sheet, 0);
        assert_eq!(
            run(&mut t, 2.0),
            vec![TurnSettled {
                spread: 0,
                turned: true
            }]
        );
    }

    #[test]
    fn queued_flips_chain_and_stop_at_the_end() {
        let mut t = PageTurner::new(0, 3);
        for _ in 0..10 {
            t.flip(TurnDir::Forward);
        }
        assert_eq!(t.destination(), 3);
        let ev = run(&mut t, 5.0);
        assert_eq!(ev.last().unwrap().spread, 3);
        assert_eq!(ev.len(), 3);
        assert!(t.is_idle());
    }

    #[test]
    fn drag_past_spine_completes_short_drag_falls_back() {
        let g = BookGeometry::new(0.75, 100, 0.5);
        let mut t = PageTurner::new(2, 10);
        assert!(t.begin_drag(TurnDir::Forward, 0.1));
        t.drag_to(-0.4, &g);
        run(&mut t, 0.5);
        assert!(t.active().unwrap().progress() > 0.3);
        t.release(0.0);
        assert_eq!(
            run(&mut t, 2.0),
            vec![TurnSettled {
                spread: 3,
                turned: true
            }]
        );

        assert!(t.begin_drag(TurnDir::Forward, 0.9));
        t.drag_to(0.6, &g);
        run(&mut t, 0.3);
        t.release(0.0);
        assert_eq!(
            run(&mut t, 2.0),
            vec![TurnSettled {
                spread: 3,
                turned: false
            }]
        );
    }

    #[test]
    fn flick_completes_turn() {
        let g = BookGeometry::new(0.75, 100, 0.5);
        let mut t = PageTurner::new(4, 10);
        assert!(t.begin_drag(TurnDir::Backward, 0.5));
        t.drag_to(-0.5, &g);
        run(&mut t, 0.2);
        t.release(3.0);
        assert_eq!(
            run(&mut t, 2.0),
            vec![TurnSettled {
                spread: 3,
                turned: true
            }]
        );
    }
}
