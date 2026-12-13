//! Weather at the start of activities, from Open-Meteo, for those that Garmin
//! lists none for. A single queue asks for one activity at a time, with a pause
//! in between, to stay below Open-Meteo's limits for free use.
//!
//! See <https://open-meteo.com/en/docs/historical-weather-api>.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::Notify;

use crate::database::{self, Pool, WeatherWanted};

pub const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
pub const ARCHIVE_URL: &str = "https://archive-api.open-meteo.com/v1/archive";
/// The forecast API keeps about three months of past weather, and the archive
/// lags a few days behind. Newer activities ask the forecast API.
const FORECAST_DAYS: i64 = 60;
const TIMEOUT: Duration = Duration::from_secs(30);
/// Activities read from the database at once.
const BATCH: i64 = 50;
/// The wait after a rate limit without `Retry-After`. Open-Meteo counts per minute, hour and day.
const RATE_LIMIT_WAIT: Duration = Duration::from_secs(3600);
/// The wait after Open-Meteo could not be reached, or the database failed.
const ERROR_WAIT: Duration = Duration::from_secs(300);
const HOURLY: &str = "temperature_2m,relative_humidity_2m,wind_speed_10m,weather_code";

#[derive(Debug, thiserror::Error)]
pub enum WeatherError {
    #[error("Open-Meteo rate limited this client")]
    RateLimited(Option<Duration>),
    /// The request itself is wrong, so asking again would not help.
    #[error("Open-Meteo refused the request with HTTP {0}")]
    Refused(StatusCode),
    #[error("Open-Meteo answered with HTTP {0}")]
    Status(StatusCode),
    #[error("could not reach Open-Meteo: {0}")]
    Http(#[from] reqwest::Error),
}

pub struct OpenMeteo {
    http: Client,
    forecast_url: String,
    archive_url: String,
}

#[derive(Deserialize)]
struct Response {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f64>>,
    relative_humidity_2m: Vec<Option<f64>>,
    wind_speed_10m: Vec<Option<f64>>,
    weather_code: Vec<Option<u8>>,
}

impl OpenMeteo {
    pub fn new(forecast_url: &str, archive_url: &str) -> Result<Self, WeatherError> {
        let http = Client::builder()
            .user_agent(concat!("firn/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            forecast_url: forecast_url.to_owned(),
            archive_url: archive_url.to_owned(),
        })
    }

    /// The weather in the hour closest to `at`, in Garmin's shape and units
    /// (°F and mph), so that both look alike. `None` if Open-Meteo has none.
    pub async fn weather_at(
        &self,
        lat: f64,
        lon: f64,
        at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<Value>, WeatherError> {
        let hour = (at + TimeDelta::minutes(30))
            .duration_trunc(TimeDelta::hours(1))
            .unwrap_or(at);
        let url = if now - hour < TimeDelta::days(FORECAST_DAYS) {
            &self.forecast_url
        } else {
            &self.archive_url
        };
        let date = hour.format("%Y-%m-%d").to_string();
        // About a kilometer, finer than the weather models, and all that leaves this server.
        let round = |degrees: f64| format!("{:.2}", degrees);
        let response = self
            .http
            .get(url)
            .query(&[
                ("latitude", round(lat)),
                ("longitude", round(lon)),
                ("start_date", date.clone()),
                ("end_date", date),
                ("hourly", HOURLY.to_owned()),
                ("temperature_unit", "fahrenheit".to_owned()),
                ("wind_speed_unit", "mph".to_owned()),
                ("timezone", "GMT".to_owned()),
            ])
            .send()
            .await?;
        match response.status() {
            status if status.is_success() => {}
            StatusCode::TOO_MANY_REQUESTS => {
                let wait = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()?.trim().parse().ok())
                    .map(Duration::from_secs);
                return Err(WeatherError::RateLimited(wait));
            }
            status if status.is_client_error() => return Err(WeatherError::Refused(status)),
            status => return Err(WeatherError::Status(status)),
        }
        let body: Response = response.json().await?;
        Ok(hour_of(
            &body.hourly,
            &hour.format("%Y-%m-%dT%H:%M").to_string(),
        ))
    }
}

fn hour_of(hourly: &Hourly, time: &str) -> Option<Value> {
    let index = hourly.time.iter().position(|each| each == time)?;
    let at = |values: &[Option<f64>]| values.get(index).copied().flatten();
    let mut weather = Map::new();
    if let Some(temp) = at(&hourly.temperature_2m) {
        weather.insert("temp".into(), json!((temp * 10.0).round() / 10.0));
    }
    if let Some(wind) = at(&hourly.wind_speed_10m) {
        weather.insert("windSpeed".into(), json!((wind * 10.0).round() / 10.0));
    }
    if let Some(humidity) = at(&hourly.relative_humidity_2m) {
        weather.insert("relativeHumidity".into(), json!(humidity.round()));
    }
    if let Some(desc) = hourly
        .weather_code
        .get(index)
        .copied()
        .flatten()
        .and_then(conditions)
    {
        weather.insert("weatherTypeDTO".into(), json!({ "desc": desc }));
    }
    if weather.is_empty() {
        return None;
    }
    weather.insert("source".into(), json!("open-meteo"));
    Some(Value::Object(weather))
}

/// The WMO weather code that Open-Meteo sends, in words like Garmin's.
fn conditions(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51..=55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80..=82 => "Rain showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm with hail",
        _ => return None,
    })
}

/// Wakes the queue, for example after a sync added activities.
#[derive(Clone, Default)]
pub struct WeatherQueue(Arc<Notify>);

impl WeatherQueue {
    pub fn wake(&self) {
        // Keeps the wake-up if the queue is busy, so that none is lost.
        self.0.notify_one();
    }
}

/// Asks Open-Meteo about every activity without weather, one at a time, then
/// sleeps until woken. Runs until the server stops.
pub async fn run_queue(pool: Pool, client: OpenMeteo, pause: Duration, queue: WeatherQueue) {
    loop {
        match drain(&pool, &client, pause).await {
            Ok(0) => queue.0.notified().await,
            Ok(fetched) => tracing::info!(fetched, "fetched weather from Open-Meteo"),
            Err(Stop::RateLimited(wait)) => {
                let wait = wait.unwrap_or(RATE_LIMIT_WAIT);
                tracing::warn!(?wait, "Open-Meteo rate limited the weather queue");
                tokio::time::sleep(wait).await;
            }
            Err(Stop::Failed(error)) => {
                tracing::warn!("weather queue paused: {error:#}");
                tokio::time::sleep(ERROR_WAIT).await;
            }
        }
    }
}

/// Why `drain` stopped before the queue was empty.
#[derive(Debug)]
pub enum Stop {
    RateLimited(Option<Duration>),
    Failed(anyhow::Error),
}

/// Asks about the activities that wait, with `pause` after each request. The
/// number that were asked about, which is 0 once none wait.
pub async fn drain(pool: &Pool, client: &OpenMeteo, pause: Duration) -> Result<usize, Stop> {
    let mut asked = 0;
    loop {
        let wanted = database::without_weather_check(pool, BATCH)
            .await
            .map_err(Stop::Failed)?;
        if wanted.is_empty() {
            return Ok(asked);
        }
        for activity in wanted {
            fetch_one(pool, client, &activity).await?;
            asked += 1;
            tokio::time::sleep(pause).await;
        }
    }
}

async fn fetch_one(pool: &Pool, client: &OpenMeteo, activity: &WeatherWanted) -> Result<(), Stop> {
    let weather = match client
        .weather_at(activity.lat, activity.lon, activity.started_at, Utc::now())
        .await
    {
        Ok(weather) => weather,
        Err(WeatherError::RateLimited(wait)) => return Err(Stop::RateLimited(wait)),
        // A position or date that Open-Meteo has no weather for. Asking again would not help.
        Err(error @ WeatherError::Refused(_)) => {
            tracing::warn!(id = %activity.id, %error, "no weather for the activity");
            None
        }
        Err(WeatherError::Http(error)) if error.is_decode() => {
            tracing::warn!(id = %activity.id, %error, "no weather for the activity");
            None
        }
        Err(error) => return Err(Stop::Failed(error.into())),
    };
    database::save_fetched_weather(pool, activity.id, weather.as_ref())
        .await
        .map_err(Stop::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hourly() -> Hourly {
        Hourly {
            time: vec!["2026-03-01T08:00".into(), "2026-03-01T09:00".into()],
            temperature_2m: vec![Some(41.04), Some(43.0)],
            relative_humidity_2m: vec![Some(80.4), None],
            wind_speed_10m: vec![Some(6.26), None],
            weather_code: vec![Some(61), None],
        }
    }

    #[test]
    fn reads_the_hour_in_garmins_shape() {
        assert_eq!(
            hour_of(&hourly(), "2026-03-01T08:00"),
            Some(json!({
                "temp": 41.0,
                "windSpeed": 6.3,
                "relativeHumidity": 80.0,
                "weatherTypeDTO": {"desc": "Light rain"},
                "source": "open-meteo",
            }))
        );
        assert_eq!(
            hour_of(&hourly(), "2026-03-01T09:00"),
            Some(json!({"temp": 43.0, "source": "open-meteo"}))
        );
    }

    #[test]
    fn missing_hour_or_values_are_no_weather() {
        assert_eq!(hour_of(&hourly(), "2026-03-01T10:00"), None);
        let empty = Hourly {
            time: vec!["2026-03-01T08:00".into()],
            temperature_2m: vec![None],
            relative_humidity_2m: vec![None],
            wind_speed_10m: vec![None],
            weather_code: vec![Some(200)],
        };
        assert_eq!(hour_of(&empty, "2026-03-01T08:00"), None);
    }
}
