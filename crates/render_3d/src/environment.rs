//! The room's environment: time of day, weather and the two room lights.
//!
//! [`EnvSettings`] is what the reader controls (and what gets saved). [`Environment`]
//! turns it into smoothly animated shader parameters ([`EnvParams`]) every frame, so
//! switching the lamp, scrubbing the time or changing the weather fades rather than pops.

use std::f32::consts::PI;

use glam::{Vec3, Vec4};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Weather {
    #[default]
    Clear,
    Cloudy,
    Rain,
    Storm,
    Snow,
    Fog,
}

impl Weather {
    pub const ALL: [Weather; 6] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Snow,
        Self::Fog,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Cloudy => "Cloudy",
            Self::Rain => "Rain",
            Self::Storm => "Storm",
            Self::Snow => "Snow",
            Self::Fog => "Fog",
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|w| *w == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    /// Stable string for persistence.
    pub fn key(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Snow => "snow",
            Self::Fog => "fog",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.key() == s)
    }

    /// (cloud cover, rain, snow, fog) targets.
    fn amounts(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Clear => (0.12, 0.0, 0.0, 0.0),
            Self::Cloudy => (0.75, 0.0, 0.0, 0.08),
            Self::Rain => (0.92, 0.7, 0.0, 0.2),
            Self::Storm => (1.0, 1.0, 0.0, 0.3),
            Self::Snow => (0.85, 0.0, 0.8, 0.25),
            Self::Fog => (0.6, 0.0, 0.0, 0.85),
        }
    }
}

/// Time of year: follow the calendar, or pick one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeasonSetting {
    #[default]
    Auto,
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl SeasonSetting {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Spring,
        Self::Summer,
        Self::Autumn,
        Self::Winter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "By the calendar",
            Self::Spring => "Spring",
            Self::Summer => "Summer",
            Self::Autumn => "Autumn",
            Self::Winter => "Winter",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Spring => "spring",
            Self::Summer => "summer",
            Self::Autumn => "autumn",
            Self::Winter => "winter",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == s)
    }

    /// Season as a number: 0 spring, 1 summer, 2 autumn, 3 winter (fractions blend).
    pub fn value(self, calendar: f32) -> f32 {
        match self {
            Self::Auto => calendar.rem_euclid(4.0),
            Self::Spring => 0.0,
            Self::Summer => 1.0,
            Self::Autumn => 2.0,
            Self::Winter => 3.0,
        }
    }
}

/// The calendar's season for a day of the year (1..366): the spring equinox (about
/// day 79) is 0.0, midsummer 1.0, and so on. The southern hemisphere is half a year
/// ahead.
pub fn calendar_season(day_of_year: u32, southern: bool) -> f32 {
    let s = (day_of_year as f32 - 79.0) / 365.25 * 4.0 + if southern { 2.0 } else { 0.0 };
    s.rem_euclid(4.0)
}

/// −1 deep winter … +1 high summer.
fn summer_amount(season: f32) -> f32 {
    ((season - 1.0) * std::f32::consts::FRAC_PI_2).cos()
}

/// What the reader controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvSettings {
    /// Use the computer's local time for the sky.
    pub follow_clock: bool,
    /// Hour of day 0..24 when not following the clock.
    pub hour: f32,
    pub weather: Weather,
    pub lamp_on: bool,
    /// Desk lamp brightness 0..1.
    pub lamp: f32,
    pub ceiling_on: bool,
    pub ceiling: f32,
    /// Warmer, lower-contrast pages for reading in the dark.
    pub night_paper: bool,
    /// Dark-ink pages: light text on dark paper (overrides night paper).
    pub dark_ink: bool,
    pub season: SeasonSetting,
    /// The cat asleep on the windowsill.
    pub cat: bool,
    pub theme: crate::room::RoomTheme,
}

impl Default for EnvSettings {
    fn default() -> Self {
        Self {
            follow_clock: true,
            hour: 15.0,
            weather: Weather::Clear,
            lamp_on: true,
            lamp: 0.8,
            ceiling_on: false,
            ceiling: 0.7,
            night_paper: false,
            dark_ink: false,
            season: SeasonSetting::Auto,
            cat: true,
            theme: crate::room::RoomTheme::Bedroom,
        }
    }
}

/// Values fed to the shader (all already smoothed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvParams {
    /// Direction *towards* the sun or, at night, the moon.
    pub sun_dir: Vec3,
    /// Colour × intensity of direct sun/moon light entering through the window.
    pub sun_color: Vec3,
    pub sky_zenith: Vec3,
    pub sky_horizon: Vec3,
    /// 0 = full day, 1 = deep night (stars, moon, city lights).
    pub night: f32,
    pub cloud: f32,
    pub rain: f32,
    pub snow: f32,
    pub fog: f32,
    /// Lightning flash brightness (storms).
    pub flash: f32,
    /// Indirect light (sky bounce + light bounce).
    pub ambient: Vec3,
    /// Diffuse skylight entering through the window (window acts as an area light).
    pub window_light: Vec3,
    pub lamp: f32,
    pub lamp_color: Vec3,
    pub ceiling: f32,
    pub ceiling_color: Vec3,
    pub paper_tint: Vec3,
    pub contrast: f32,
    /// 0 normal pages … 1 dark-ink (inverted) pages.
    pub dark_ink: f32,
    /// 0 spring, 1 summer, 2 autumn, 3 winter (fractions blend).
    pub season: f32,
    /// Snow lying outside, 0..1.
    pub ground_snow: f32,
    /// Seconds, for animating clouds / rain / snow.
    pub time: f32,
    pub desk_color: Vec3,
    pub cover_color: Vec3,
}

impl EnvParams {
    /// Rough brightness of the room, used to pick a dark or light UI theme.
    pub fn room_brightness(&self) -> f32 {
        let a = self.ambient + self.window_light * 0.5 + self.lamp_color * self.lamp * 0.25;
        a.dot(Vec3::new(0.3, 0.59, 0.11)) + self.ceiling * 0.3
    }
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Sun (or moon) direction for an hour of the day. The window faces +Y; the sun rises on
/// the left (−X) and sets on the right (+X), always on the window's side of the house.
pub fn celestial_dir(hour: f32) -> (Vec3, f32) {
    celestial_dir_in(hour, 0.0)
}

/// Sun (or moon) direction at `hour` in a season (0 spring … 3 winter): long high days
/// in summer, short low ones in winter.
pub fn celestial_dir_in(hour: f32, season: f32) -> (Vec3, f32) {
    let k = summer_amount(season);
    let sunrise = 6.0 - 1.3 * k;
    let sunset = 18.0 + 2.3 * k;
    let day_len = sunset - sunrise;
    let day_phase = (hour - sunrise) / day_len; // 0 at sunrise, 1 at sunset
    let (phase, is_moon) = if (0.0..=1.0).contains(&day_phase) {
        (day_phase, false)
    } else {
        // Moon: the same arc through the night.
        (((hour - sunset).rem_euclid(24.0)) / (24.0 - day_len), true)
    };
    let max_el: f32 = if is_moon {
        45f32.to_radians()
    } else {
        (60.0 + 12.0 * k).to_radians()
    };
    let el = (phase * PI).sin() * max_el;
    let az = phase * PI; // 0 → left, π → right
    let horizontal = Vec3::new(-az.cos(), 0.75 + 0.25 * az.sin(), 0.0).normalize();
    let dir = (horizontal * el.cos() + Vec3::Z * el.sin()).normalize();
    // Signed sun elevation (radians), negative at night.
    let sun_el = if is_moon {
        -(phase * PI).sin() * 0.6
    } else {
        el
    };
    (dir, sun_el)
}

fn targets(s: &EnvSettings, hour: f32, calendar_season: f32) -> EnvParams {
    let (cloud, rain, snow, fog) = s.weather.amounts();
    let season = s.season.value(calendar_season);
    let (dir, sun_el) = celestial_dir_in(hour, season);
    let winter = (-summer_amount(season)).max(0.0);
    let ground_snow = (snow * 0.9 + winter * winter * 0.55 * (1.0 - rain)).clamp(0.0, 1.0);
    // Day factor from sun elevation, with twilight around the horizon.
    let day = smooth01((sun_el + 0.12) / 0.35);
    let golden = smooth01(1.0 - (sun_el - 0.05).abs() / 0.3) * day; // low sun
    let night = 1.0 - day;

    let overcast = cloud.powf(1.5);
    let clear_zenith = Vec3::new(0.18, 0.38, 0.82).lerp(Vec3::new(0.25, 0.3, 0.55), golden);
    let clear_horizon = Vec3::new(0.72, 0.82, 0.95).lerp(Vec3::new(1.0, 0.62, 0.35), golden);
    let grey = Vec3::splat(0.47);
    let day_zenith = clear_zenith.lerp(grey * 0.85, overcast);
    let day_horizon = clear_horizon.lerp(grey, overcast);
    let night_zenith = Vec3::new(0.008, 0.012, 0.035);
    let night_horizon = Vec3::new(0.03, 0.04, 0.08);
    let sky_zenith = night_zenith.lerp(day_zenith, day);
    let sky_horizon = night_horizon.lerp(day_horizon, day);

    let sun_tint = Vec3::new(1.0, 0.95, 0.86).lerp(Vec3::new(1.0, 0.6, 0.3), golden);
    let sun_strength = day * 1.5 * (1.0 - 0.92 * overcast) * (1.0 - 0.6 * fog);
    let moon_strength = night * 0.18 * (1.0 - 0.9 * overcast);
    let sun_color = sun_tint * sun_strength + Vec3::new(0.55, 0.65, 0.9) * moon_strength;

    let sky_avg = (sky_zenith + sky_horizon) * 0.5;
    let window_light = sky_avg * (0.7 + 0.5 * overcast * day);

    let lamp = if s.lamp_on {
        s.lamp.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ceiling = if s.ceiling_on {
        s.ceiling.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let lamp_color = Vec3::new(1.0, 0.78, 0.5);
    let ceiling_color = Vec3::new(1.0, 0.93, 0.82);
    let ambient = sky_avg * 0.12
        + lamp_color * lamp * 0.045
        + ceiling_color * ceiling * 0.16
        + Vec3::splat(0.008);

    let (paper_tint, contrast) = if s.night_paper {
        (Vec3::new(0.95, 0.83, 0.66), 0.82)
    } else {
        (Vec3::new(1.0, 0.975, 0.93), 1.0)
    };

    EnvParams {
        sun_dir: dir,
        sun_color,
        sky_zenith,
        sky_horizon,
        night,
        cloud,
        rain,
        snow,
        fog,
        flash: 0.0,
        ambient,
        window_light,
        lamp,
        lamp_color,
        ceiling,
        ceiling_color,
        paper_tint,
        contrast,
        dark_ink: if s.dark_ink { 1.0 } else { 0.0 },
        season,
        ground_snow,
        time: 0.0,
        desk_color: Vec3::new(0.34, 0.21, 0.12),
        cover_color: Vec3::new(0.32, 0.07, 0.06),
    }
}

impl EnvParams {
    fn approach(&mut self, goal: &EnvParams, k: f32) {
        let l3 = |a: &mut Vec3, b: Vec3| *a = a.lerp(b, k);
        let l1 = |a: &mut f32, b: f32| *a += (b - *a) * k;
        // The sky direction is set directly (it is already continuous in time).
        self.sun_dir = goal.sun_dir;
        l3(&mut self.sun_color, goal.sun_color);
        l3(&mut self.sky_zenith, goal.sky_zenith);
        l3(&mut self.sky_horizon, goal.sky_horizon);
        l1(&mut self.night, goal.night);
        l1(&mut self.cloud, goal.cloud);
        l1(&mut self.rain, goal.rain);
        l1(&mut self.snow, goal.snow);
        l1(&mut self.fog, goal.fog);
        l3(&mut self.ambient, goal.ambient);
        l3(&mut self.window_light, goal.window_light);
        l1(&mut self.lamp, goal.lamp);
        l1(&mut self.ceiling, goal.ceiling);
        l3(&mut self.paper_tint, goal.paper_tint);
        l1(&mut self.contrast, goal.contrast);
        l1(&mut self.dark_ink, goal.dark_ink);
        // Seasons are cyclic: take the short way round (winter → spring).
        let mut ds = goal.season - self.season;
        if ds > 2.0 {
            ds -= 4.0;
        } else if ds < -2.0 {
            ds += 4.0;
        }
        self.season = (self.season + ds * k).rem_euclid(4.0);
        // Snow settles and melts slowly.
        self.ground_snow += (goal.ground_snow - self.ground_snow) * k * 0.15;
    }
}

/// Animated environment state.
#[derive(Debug, Clone)]
pub struct Environment {
    pub settings: EnvSettings,
    current: EnvParams,
    time: f32,
    next_flash: f32,
    flash: f32,
    rng: u32,
    /// Set when a lightning flash starts; taken by the sound engine for thunder.
    lightning: Option<f32>,
    /// Hour used when `follow_clock` is set (fed by the app from the local clock).
    clock_hour: f32,
    /// Temporary lamp/ceiling dimming 0..1 (focus-timer breaks); not a saved setting.
    pub dim: f32,
    /// The calendar's season (fed by the app from the date), for `SeasonSetting::Auto`.
    pub calendar_season: f32,
}

impl Environment {
    pub fn new(settings: EnvSettings, clock_hour: f32) -> Self {
        let hour = if settings.follow_clock {
            clock_hour
        } else {
            settings.hour
        };
        Self {
            current: targets(&settings, hour, 0.5),
            settings,
            time: 0.0,
            next_flash: 6.0,
            flash: 0.0,
            rng: 0x9e37_79b9,
            lightning: None,
            dim: 0.0,
            calendar_season: 0.5,
            clock_hour,
        }
    }

    /// Jump straight to the current settings (no easing), e.g. at start-up.
    pub fn snap(&mut self) {
        let time = self.current.time;
        self.current = targets(&self.settings, self.hour(), self.calendar_season);
        self.current.time = time;
    }

    pub fn params(&self) -> &EnvParams {
        &self.current
    }

    pub fn set_clock_hour(&mut self, hour: f32) {
        self.clock_hour = hour.rem_euclid(24.0);
    }

    /// The hour currently shown in the sky.
    pub fn hour(&self) -> f32 {
        if self.settings.follow_clock {
            self.clock_hour
        } else {
            self.settings.hour.rem_euclid(24.0)
        }
    }

    /// Whether the scene needs continuous redraws (moving clouds, rain, snow…).
    /// A lightning flash that just happened (its loudness 0..1), if any. Each flash is
    /// returned once.
    pub fn take_lightning(&mut self) -> Option<f32> {
        self.lightning.take()
    }

    /// Whether it is day (0) or night (1) outside, smoothed.
    pub fn night(&self) -> f32 {
        self.current.night
    }

    pub fn is_animated(&self) -> bool {
        let w = self.settings.weather;
        w != Weather::Clear || self.current.cloud > 0.2 || self.flash > 0.0
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Advance by `dt` seconds. Returns `true` while values are still changing.
    pub fn update(&mut self, dt: f32) -> bool {
        self.time = (self.time + dt) % 3600.0;
        let mut goal = targets(&self.settings, self.hour(), self.calendar_season);
        let keep = 1.0 - 0.65 * self.dim.clamp(0.0, 1.0);
        goal.lamp *= keep;
        goal.ceiling *= keep;
        goal.ambient *= 1.0 - 0.3 * self.dim.clamp(0.0, 1.0);
        let before = self.current;
        self.current.approach(&goal, 1.0 - (-dt * 4.0).exp());

        // Lightning: a flash every 4–14 s during storms (sometimes a quick second one).
        if self.settings.weather == Weather::Storm {
            self.next_flash -= dt;
            if self.next_flash <= 0.0 {
                self.flash = 1.0;
                // Loudness 0.4..1: some strikes are close, some far away.
                let loudness = 0.4 + self.rand() * 0.6;
                self.lightning = Some(loudness);
                self.next_flash = if self.rand() < 0.35 {
                    0.25
                } else {
                    4.0 + self.rand() * 10.0
                };
            }
        }
        self.flash = (self.flash - dt * 3.5).max(0.0);
        self.current.flash = self.flash * (0.6 + 0.4 * (self.time * 37.0).sin().abs());
        self.current.time = self.time;

        let moving = (before.ambient - self.current.ambient).length() > 1e-4
            || (before.lamp - self.current.lamp).abs() > 1e-4
            || (before.ceiling - self.current.ceiling).abs() > 1e-4
            || (before.sun_color - self.current.sun_color).length() > 1e-4;
        moving || self.is_animated()
    }
}

/// Pack helpers used by the renderer.
pub(crate) fn v4(v: Vec3, w: f32) -> [f32; 4] {
    Vec4::new(v.x, v.y, v.z, w).into()
}

/// Local hour from seconds since the Unix epoch and a UTC offset (seconds).
pub fn hour_from_unix(secs: i64, utc_offset_secs: i64) -> f32 {
    let local = (secs + utc_offset_secs).rem_euclid(86_400);
    local as f32 / 3600.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_is_up_at_noon_and_down_at_midnight() {
        let (noon, el_noon) = celestial_dir(12.0);
        assert!(noon.z > 0.8 && el_noon > 0.9);
        let (_, el_night) = celestial_dir(0.0);
        assert!(el_night < 0.0);
        // Always on the window side of the house.
        for h in [6.5, 9.0, 12.0, 15.0, 17.5, 21.0, 2.0] {
            assert!(celestial_dir(h).0.y > 0.2, "hour {h}");
        }
    }

    #[test]
    fn night_is_dark_and_lamp_matters() {
        let mut s = EnvSettings {
            follow_clock: false,
            hour: 23.0,
            lamp_on: false,
            ..Default::default()
        };
        let dark = targets(&s, 23.0, 0.5);
        s.lamp_on = true;
        let lit = targets(&s, 23.0, 0.5);
        assert!(dark.night > 0.9);
        assert!(lit.room_brightness() > dark.room_brightness() * 2.0);
        let day = targets(&EnvSettings::default(), 12.0, 0.5);
        assert!(day.room_brightness() > dark.room_brightness() * 5.0);
    }

    #[test]
    fn environment_fades_towards_settings() {
        let mut env = Environment::new(
            EnvSettings {
                follow_clock: false,
                hour: 12.0,
                ..Default::default()
            },
            0.0,
        );
        env.settings.lamp_on = false;
        for _ in 0..10 {
            env.update(0.016);
        }
        let mid = env.params().lamp;
        assert!(mid > 0.0 && mid < 0.8);
        for _ in 0..200 {
            env.update(0.016);
        }
        assert!(env.params().lamp < 0.01);
    }

    #[test]
    fn weather_keys_roundtrip() {
        for w in Weather::ALL {
            assert_eq!(Weather::from_key(w.key()), Some(w));
        }
        assert_eq!(Weather::Fog.next(), Weather::Clear);
    }

    #[test]
    fn hour_from_unix_handles_offsets() {
        assert!((hour_from_unix(0, 0) - 0.0).abs() < 1e-6);
        assert!((hour_from_unix(3600 * 5, 3600 * 2) - 7.0).abs() < 1e-6);
        assert!((hour_from_unix(3600, -3600 * 3) - 22.0).abs() < 1e-6);
    }

    #[test]
    fn seasons_change_day_length_and_snow() {
        // Summer: the sun is up at 20:00; winter: down by 17:00.
        assert!(celestial_dir_in(20.0, 1.0).1 > 0.0);
        assert!(celestial_dir_in(17.0, 3.0).1 < 0.0);
        let (_, noon_summer) = celestial_dir_in(13.0, 1.0);
        let (_, noon_winter) = celestial_dir_in(12.0, 3.0);
        assert!(noon_summer > noon_winter + 0.2);
        let winter = EnvSettings {
            season: SeasonSetting::Winter,
            ..Default::default()
        };
        assert!(targets(&winter, 12.0, 0.0).ground_snow > 0.3);
        assert_eq!(targets(&EnvSettings::default(), 12.0, 1.0).ground_snow, 0.0);
        // Calendar: late June is summer, late December winter (north), and the reverse south.
        assert!((calendar_season(172, false) - 1.0).abs() < 0.05);
        assert!((calendar_season(355, false) - 3.0).abs() < 0.05);
        assert!((calendar_season(172, true) - 3.0).abs() < 0.05);
    }
}
