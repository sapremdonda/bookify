//! Maps what happens in the app to sounds: weather & time of day → ambience, page-turn
//! state changes → paper sounds, light switches → clicks, lightning → thunder.

use audio::{Ambience, Audio, Sfx};
use book_state::Library;
use render_3d::{Environment, PageTurner, Weather};

/// Continuous sound levels for the current room environment.
pub fn ambience(env: &Environment) -> Ambience {
    let p = env.params();
    let w = env.settings.weather;
    let night = p.night;
    let day = 1.0 - night;
    let hour = env.hour();
    // Birds sing most around dawn and in the early morning.
    let dawn_chorus = if (5.0..10.0).contains(&hour) {
        1.0
    } else {
        0.55
    };
    let wind = match w {
        Weather::Clear => 0.06,
        Weather::Cloudy => 0.22,
        Weather::Rain => 0.2,
        Weather::Storm => 0.85,
        Weather::Snow => 0.42,
        Weather::Fog => 0.08,
    };
    let quiet_weather = (1.0 - p.rain).max(0.0)
        * (1.0 - p.snow * 0.8)
        * if w == Weather::Storm { 0.0 } else { 1.0 };
    let theme = env.settings.theme;
    let on = |t: render_3d::RoomTheme| if theme == t { 1.0 } else { 0.0 };
    // On a moving train the outdoors is mostly drowned out.
    let outdoors = if theme == render_3d::RoomTheme::Train {
        0.35
    } else {
        1.0
    };
    Ambience {
        rails: on(render_3d::RoomTheme::Train),
        fire: on(render_3d::RoomTheme::Cabin),
        cafe: on(render_3d::RoomTheme::Cafe),
        rain: p.rain,
        wind,
        crickets: (night * quiet_weather * if w == Weather::Snow { 0.0 } else { 1.0 } * outdoors)
            .clamp(0.0, 1.0),
        birds: (day * dawn_chorus * quiet_weather * (1.0 - p.fog * 0.5) * outdoors).clamp(0.0, 1.0),
    }
}

/// During focus-timer breaks the outdoors gets livelier: birds by day, crickets by
/// night (`mix` 0..1 eases in and out).
pub fn with_break(mut a: Ambience, env: &Environment, mix: f32) -> Ambience {
    if mix <= 0.0 {
        return a;
    }
    let night = env.params().night;
    a.birds += (1.0 - a.birds).min(0.75 * (1.0 - night)) * mix;
    a.crickets += (1.0 - a.crickets).min(0.6 * night) * mix;
    a
}

/// Detects the moments a page sound should play from the turner's state each frame.
#[derive(Default)]
pub struct PageSounds {
    /// (sheet, dragging) of the turn seen last frame.
    last: Option<(usize, bool)>,
}

impl PageSounds {
    pub fn update(&mut self, turner: Option<&PageTurner>, audio: &Audio) {
        let now = turner
            .and_then(|t| t.active())
            .map(|a| (a.sheet, a.is_dragging()));
        let sfx = match (self.last, now) {
            (None, Some((_, true))) => Some(Sfx::PageLift), // picked up a corner
            (None, Some((_, false))) => Some(Sfx::PageTurn), // flip started
            (Some((_, true)), Some((_, false))) => Some(Sfx::PageTurn), // let go
            (Some((a, false)), Some((b, false))) if a != b => Some(Sfx::PageTurn), // next queued flip
            _ => None,
        };
        if let Some(s) = sfx {
            audio.play(s);
        }
        self.last = now;
    }
}

/// Thunder follows each lightning flash after the time sound takes to arrive.
pub fn thunder(env: &mut Environment, audio: &Audio) {
    if let Some(loudness) = env.take_lightning() {
        // Close strikes (loud) arrive sooner: ~0.3 s; distant ones a few seconds later.
        let delay = 0.3 + (1.0 - loudness) * 3.0;
        audio.play(Sfx::Thunder { delay, loudness });
    }
}

pub fn load_settings(lib: &Library) -> (f32, bool) {
    let volume = lib
        .setting("audio.volume")
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.8);
    let muted = lib
        .setting("audio.muted")
        .ok()
        .flatten()
        .is_some_and(|v| v == "1");
    (volume, muted)
}

/// Saved radio station and volume.
pub fn load_radio(lib: &Library) -> (audio::Station, f32) {
    let station = lib
        .setting("radio.station")
        .ok()
        .flatten()
        .and_then(|v| audio::Station::from_key(&v))
        .unwrap_or_default();
    let volume = lib
        .setting("radio.volume")
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.5);
    (station, volume)
}

pub fn save_radio(lib: &Library, station: audio::Station, volume: f32) {
    let _ = lib.set_setting("radio.station", station.key());
    let _ = lib.set_setting("radio.volume", &format!("{volume:.3}"));
}

pub fn save_settings(lib: &Library, audio: &Audio) {
    let _ = lib.set_setting("audio.volume", &format!("{:.3}", audio.volume()));
    let _ = lib.set_setting("audio.muted", if audio.muted() { "1" } else { "0" });
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_3d::EnvSettings;

    fn env(hour: f32, weather: Weather) -> Environment {
        let mut e = Environment::new(
            EnvSettings {
                follow_clock: false,
                hour,
                weather,
                ..Default::default()
            },
            hour,
        );
        for _ in 0..200 {
            e.update(0.05);
        }
        e
    }

    #[test]
    fn crickets_at_night_birds_by_day() {
        let night = ambience(&env(23.0, Weather::Clear));
        let morning = ambience(&env(7.0, Weather::Clear));
        assert!(night.crickets > 0.8 && night.birds < 0.05);
        assert!(morning.birds > 0.8 && morning.crickets < 0.05);
    }

    #[test]
    fn rain_silences_birds_and_storms_are_windy() {
        let rain = ambience(&env(12.0, Weather::Rain));
        assert!(rain.rain > 0.5 && rain.birds < 0.3);
        let storm = ambience(&env(23.0, Weather::Storm));
        assert!(storm.wind > 0.5 && storm.crickets == 0.0);
    }
}
