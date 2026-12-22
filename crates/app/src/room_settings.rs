//! Room environment settings: persistence in the library and HUD conversions.

use book_state::Library;
use render_3d::{EnvSettings, RoomTheme, SeasonSetting, Weather};
use ui_hud::RoomControls;

/// Local time of day in hours (0..24).
pub fn local_hour() -> f32 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    now.hour() as f32 + now.minute() as f32 / 60.0 + now.second() as f32 / 3600.0
}

/// Today's season by the calendar (`southern` hemisphere flips it).
pub fn calendar_season(southern: bool) -> f32 {
    use chrono::Datelike;
    render_3d::calendar_season(chrono::Local::now().ordinal(), southern)
}

pub fn weather_names() -> Vec<&'static str> {
    Weather::ALL.iter().map(|w| w.label()).collect()
}

pub fn to_controls(s: &EnvSettings) -> RoomControls {
    RoomControls {
        follow_clock: s.follow_clock,
        hour: s.hour,
        weather: Weather::ALL
            .iter()
            .position(|w| *w == s.weather)
            .unwrap_or(0),
        lamp_on: s.lamp_on,
        lamp: s.lamp,
        ceiling_on: s.ceiling_on,
        ceiling: s.ceiling,
        night_paper: s.night_paper,
        dark_ink: s.dark_ink,
        season: SeasonSetting::ALL
            .iter()
            .position(|v| *v == s.season)
            .unwrap_or(0),
        cat: s.cat,
        theme: RoomTheme::ALL
            .iter()
            .position(|v| *v == s.theme)
            .unwrap_or(0),
    }
}

pub fn from_controls(c: &RoomControls) -> EnvSettings {
    EnvSettings {
        follow_clock: c.follow_clock,
        hour: c.hour,
        weather: Weather::ALL.get(c.weather).copied().unwrap_or_default(),
        lamp_on: c.lamp_on,
        lamp: c.lamp,
        ceiling_on: c.ceiling_on,
        ceiling: c.ceiling,
        night_paper: c.night_paper,
        dark_ink: c.dark_ink,
        season: SeasonSetting::ALL
            .get(c.season)
            .copied()
            .unwrap_or_default(),
        cat: c.cat,
        theme: RoomTheme::ALL.get(c.theme).copied().unwrap_or_default(),
    }
}

pub fn load(lib: &Library) -> EnvSettings {
    let d = EnvSettings::default();
    let get = |k: &str| lib.setting(&format!("room.{k}")).ok().flatten();
    let b = |k: &str, def: bool| get(k).map_or(def, |v| v == "1");
    let f = |k: &str, def: f32| get(k).and_then(|v| v.parse().ok()).unwrap_or(def);
    EnvSettings {
        follow_clock: b("follow_clock", d.follow_clock),
        hour: f("hour", d.hour),
        weather: get("weather")
            .and_then(|w| Weather::from_key(&w))
            .unwrap_or(d.weather),
        lamp_on: b("lamp_on", d.lamp_on),
        lamp: f("lamp", d.lamp),
        ceiling_on: b("ceiling_on", d.ceiling_on),
        ceiling: f("ceiling", d.ceiling),
        night_paper: b("night_paper", d.night_paper),
        dark_ink: b("dark_ink", d.dark_ink),
        season: get("season")
            .and_then(|v| SeasonSetting::from_key(&v))
            .unwrap_or(d.season),
        cat: b("cat", d.cat),
        theme: get("theme")
            .and_then(|v| RoomTheme::from_key(&v))
            .unwrap_or(d.theme),
    }
}

pub fn save(lib: &Library, s: &EnvSettings) {
    let bit = |v: bool| if v { "1" } else { "0" };
    let pairs = [
        ("follow_clock", bit(s.follow_clock).to_string()),
        ("hour", format!("{:.3}", s.hour)),
        ("weather", s.weather.key().to_string()),
        ("lamp_on", bit(s.lamp_on).to_string()),
        ("lamp", format!("{:.3}", s.lamp)),
        ("ceiling_on", bit(s.ceiling_on).to_string()),
        ("ceiling", format!("{:.3}", s.ceiling)),
        ("night_paper", bit(s.night_paper).to_string()),
        ("dark_ink", bit(s.dark_ink).to_string()),
        ("season", s.season.key().to_string()),
        ("cat", bit(s.cat).to_string()),
        ("theme", s.theme.key().to_string()),
    ];
    for (k, v) in pairs {
        if let Err(e) = lib.set_setting(&format!("room.{k}"), &v) {
            log::warn!("saving room setting {k} failed: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_save_and_load() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(load(&lib), EnvSettings::default());
        let s = EnvSettings {
            follow_clock: false,
            hour: 21.5,
            weather: Weather::Snow,
            lamp_on: false,
            lamp: 0.4,
            ceiling_on: true,
            ceiling: 0.9,
            night_paper: true,
            dark_ink: true,
            season: SeasonSetting::Autumn,
            cat: false,
            theme: RoomTheme::Train,
        };
        save(&lib, &s);
        assert_eq!(load(&lib), s);
        assert_eq!(from_controls(&to_controls(&s)), s);
    }
}
