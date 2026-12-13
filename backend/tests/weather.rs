mod common;

use std::time::Duration;

use chrono::{TimeZone, Utc};
use firn::database::{self, Pool};
use firn::weather::{OpenMeteo, Stop, drain};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn add_activity(pool: &Pool, id: i64, extra: Value) -> uuid::Uuid {
    let mut summary = json!({
        "activityId": id,
        "startTimeGMT": "2026-03-01 08:20:00",
        "activityType": {"typeKey": "running"},
    });
    summary
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    common::add_activity(
        pool,
        firn::garmin::Activity {
            id,
            name: format!("Run {id}"),
            activity_type: "running".into(),
            started_at: Utc.with_ymd_and_hms(2026, 3, 1, 8, 20, 0).unwrap(),
            distance_m: Some(5000.0),
            duration_s: Some(1800.0),
            has_track: true,
            summary,
        },
    )
    .await
}

async fn weather_of(pool: &Pool, id: uuid::Uuid) -> Value {
    #[derive(diesel::QueryableByName)]
    struct Row {
        #[diesel(sql_type = diesel::sql_types::Nullable<diesel::sql_types::Jsonb>)]
        weather: Option<Value>,
    }
    let row: Row = diesel_async::RunQueryDsl::get_result(
        diesel::sql_query("SELECT weather FROM activities WHERE id = $1")
            .bind::<diesel::sql_types::Uuid, _>(id),
        &mut pool.get().await.unwrap(),
    )
    .await
    .unwrap();
    row.weather.unwrap_or(Value::Null)
}

fn hourly() -> Value {
    json!({"hourly": {
        "time": ["2026-03-01T07:00", "2026-03-01T08:00"],
        "temperature_2m": [39.0, 41.0],
        "relative_humidity_2m": [85, 80],
        "wind_speed_10m": [4.0, 6.0],
        "weather_code": [3, 61],
    }})
}

fn client(server: &MockServer) -> OpenMeteo {
    let base = server.uri();
    OpenMeteo::new(&format!("{base}/forecast"), &format!("{base}/archive")).unwrap()
}

#[tokio::test]
async fn activities_without_weather_get_it_from_open_meteo_once() {
    let pool = common::test_pool().await;
    let server = MockServer::start().await;
    let position = json!({"startLatitude": 52.5163, "startLongitude": 13.3777});
    let asked = add_activity(&pool, 1, position.clone()).await;
    let mut from_garmin = position.clone();
    from_garmin["weather"] = json!({"temp": 50.0});
    let garmin = add_activity(&pool, 2, from_garmin).await;
    let indoor = add_activity(&pool, 3, json!({})).await;

    // Rounded to two decimals, and for the hour closest to the start. The run is
    // older than the forecast API keeps, so the archive answers.
    Mock::given(method("GET"))
        .and(path("/archive"))
        .and(query_param("latitude", "52.52"))
        .and(query_param("longitude", "13.38"))
        .and(query_param("start_date", "2026-03-01"))
        .and(query_param("temperature_unit", "fahrenheit"))
        .respond_with(ResponseTemplate::new(200).set_body_json(hourly()))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(
        drain(&pool, &client(&server), Duration::ZERO)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        drain(&pool, &client(&server), Duration::ZERO)
            .await
            .unwrap(),
        0
    );

    assert_eq!(
        weather_of(&pool, asked).await,
        json!({
            "temp": 41.0,
            "windSpeed": 6.0,
            "relativeHumidity": 80.0,
            "weatherTypeDTO": {"desc": "Light rain"},
            "source": "open-meteo",
        })
    );
    assert_eq!(weather_of(&pool, garmin).await, json!({"temp": 50.0}));
    assert_eq!(weather_of(&pool, indoor).await, Value::Null);
}

#[tokio::test]
async fn a_rate_limit_stops_the_queue_and_keeps_the_activity_waiting() {
    let pool = common::test_pool().await;
    let server = MockServer::start().await;
    add_activity(
        &pool,
        1,
        json!({"startLatitude": 52.5, "startLongitude": 13.4}),
    )
    .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "60"))
        .mount(&server)
        .await;

    let stop = drain(&pool, &client(&server), Duration::ZERO).await;
    assert!(matches!(stop, Err(Stop::RateLimited(Some(wait))) if wait == Duration::from_secs(60)));
    assert_eq!(
        database::without_weather_check(&pool, 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_refused_request_is_not_asked_again() {
    let pool = common::test_pool().await;
    let server = MockServer::start().await;
    let id = add_activity(
        &pool,
        1,
        json!({"startLatitude": 52.5, "startLongitude": 13.4}),
    )
    .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": true})))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(
        drain(&pool, &client(&server), Duration::ZERO)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        drain(&pool, &client(&server), Duration::ZERO)
            .await
            .unwrap(),
        0
    );
    assert_eq!(weather_of(&pool, id).await, Value::Null);
}
