//! Opt-in live weather: the real weather of the reader's town, from Open-Meteo
//! (free, no account or key). Only the town name, and then its coordinates, are sent,
//! once every 15 minutes, from a background thread.

use std::sync::Arc;
use std::time::Duration;

use render_3d::Weather;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;

pub const REFRESH: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub weather: Weather,
    pub description: &'static str,
    pub temperature_c: f32,
    /// "Oslo, Norway"
    pub place: String,
    /// Below the equator (seasons are the other way round).
    pub southern: bool,
}

impl Report {
    pub fn summary(&self) -> String {
        format!(
            "{}, {:.0} °C in {}",
            self.description, self.temperature_c, self.place
        )
    }
}

/// WMO weather code → the room's weather and a short description.
pub fn from_wmo(code: u32) -> (Weather, &'static str) {
    match code {
        0 => (Weather::Clear, "Clear"),
        1 => (Weather::Clear, "Mostly clear"),
        2 => (Weather::Cloudy, "Partly cloudy"),
        3 => (Weather::Cloudy, "Overcast"),
        45 | 48 => (Weather::Fog, "Fog"),
        51..=57 => (Weather::Rain, "Drizzle"),
        61..=67 => (Weather::Rain, "Rain"),
        71..=77 => (Weather::Snow, "Snow"),
        80..=82 => (Weather::Rain, "Showers"),
        85 | 86 => (Weather::Snow, "Snow showers"),
        95..=99 => (Weather::Storm, "Thunderstorm"),
        _ => (Weather::Cloudy, "Cloudy"),
    }
}

fn agent() -> ureq::Agent {
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(ring))
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .user_agent("Bookify")
        .timeout_global(Some(Duration::from_secs(20)))
        // Report HTTP errors ourselves, in plain words.
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<serde_json::Value, String> {
    let mut resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("couldn't reach the weather service ({e})"))?;
    match resp.status().as_u16() {
        200..=299 => {}
        429 => return Err("the weather service is busy; trying again in a few minutes".into()),
        code => {
            return Err(format!(
                "the weather service answered with an error ({code})"
            ))
        }
    }
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("unexpected reply ({e})"))?;
    serde_json::from_str(&text).map_err(|e| format!("unexpected reply ({e})"))
}

/// Look up `city` and fetch its current weather.
pub fn fetch(city: &str) -> Result<Report, String> {
    let agent = agent();
    let geo = get_json(
        &agent,
        &format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=en&format=json",
            encode(city.trim())
        ),
    )?;
    let place = geo["results"]
        .get(0)
        .ok_or_else(|| format!("couldn't find a place called \"{}\"", city.trim()))?;
    let lat = place["latitude"].as_f64().ok_or("no latitude")?;
    let lon = place["longitude"].as_f64().ok_or("no longitude")?;
    let name = place["name"].as_str().unwrap_or(city).to_owned();
    let country = place["country"].as_str().unwrap_or("");
    let now = get_json(
        &agent,
        &format!(
            "https://api.open-meteo.com/v1/forecast?latitude={lat:.3}&longitude={lon:.3}&current=temperature_2m,weather_code"
        ),
    )?;
    let current = &now["current"];
    let code = current["weather_code"]
        .as_u64()
        .ok_or("no weather in the reply")? as u32;
    let (weather, description) = from_wmo(code);
    Ok(Report {
        weather,
        description,
        temperature_c: current["temperature_2m"].as_f64().unwrap_or(0.0) as f32,
        place: if country.is_empty() {
            name
        } else {
            format!("{name}, {country}")
        },
        southern: lat < 0.0,
    })
}

/// Fetch in the background; the result arrives as a [`UserEvent::LiveWeather`].
pub fn fetch_in_background(city: String, proxy: EventLoopProxy<UserEvent>) {
    std::thread::Builder::new()
        .name("live-weather".into())
        .spawn(move || {
            let result = fetch(&city);
            match &result {
                Ok(r) => log::info!("live weather: {}", r.summary()),
                Err(e) => log::warn!("live weather: {e}"),
            }
            let _ = proxy.send_event(UserEvent::LiveWeather(result));
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_map_to_room_weather() {
        assert_eq!(from_wmo(0).0, Weather::Clear);
        assert_eq!(from_wmo(63).0, Weather::Rain);
        assert_eq!(from_wmo(75).0, Weather::Snow);
        assert_eq!(from_wmo(96).0, Weather::Storm);
        assert_eq!(from_wmo(45).0, Weather::Fog);
        assert_eq!(encode("São Paulo"), "S%C3%A3o%20Paulo");
    }
}
