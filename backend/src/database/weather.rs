use anyhow::Result;
use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Double, Timestamptz};
use diesel_async::RunQueryDsl;
use serde_json::Value;
use uuid::Uuid;

use super::Pool;
use crate::database::schema::activities;

/// An activity that waits for weather from Open-Meteo.
#[derive(Debug, QueryableByName)]
pub struct WeatherWanted {
    #[diesel(sql_type = diesel::sql_types::Uuid)]
    pub id: Uuid,
    #[diesel(sql_type = Timestamptz)]
    pub started_at: DateTime<Utc>,
    #[diesel(sql_type = Double)]
    pub lat: f64,
    #[diesel(sql_type = Double)]
    pub lon: f64,
}

/// Up to `limit` activities with a start position and no weather, which
/// Open-Meteo was not asked about yet. The newest first, since those are looked at most.
pub async fn without_weather_check(pool: &Pool, limit: i64) -> Result<Vec<WeatherWanted>> {
    Ok(diesel::sql_query(
        "SELECT id, started_at,
                (summary ->> 'startLatitude')::float8 AS lat,
                (summary ->> 'startLongitude')::float8 AS lon
         FROM activities
         WHERE weather IS NULL
           AND weather_checked_at IS NULL
           AND jsonb_typeof(summary -> 'startLatitude') = 'number'
           AND jsonb_typeof(summary -> 'startLongitude') = 'number'
         ORDER BY started_at DESC
         LIMIT $1",
    )
    .bind::<BigInt, _>(limit)
    .load(&mut pool.get().await?)
    .await?)
}

/// Saves what Open-Meteo answered, and marks the activity as asked about.
pub async fn save_fetched_weather(pool: &Pool, id: Uuid, weather: Option<&Value>) -> Result<()> {
    diesel::update(activities::table.find(id))
        .set((
            activities::fetched_weather.eq(weather),
            activities::weather_checked_at.eq(diesel::dsl::now),
        ))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}
