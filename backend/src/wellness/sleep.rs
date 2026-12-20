//! When a night in Garmin's daily sleep document began and ended. Garmin's
//! Personal API gives no timeline of the stages, only their totals.

use chrono::DateTime;
use serde_json::Value;

use crate::models::SleepNight;

/// Local times in the format of the rest of the API, like `2026-04-02 23:15:00`.
const LOCAL_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// Garmin's local timestamps are milliseconds that read as UTC show the local time.
fn local_time(summary: &Value, key: &str) -> Option<String> {
    let time = DateTime::from_timestamp_millis(summary.get(key)?.as_i64()?)?;
    Some(time.naive_utc().format(LOCAL_FORMAT).to_string())
}

/// The night of a `dailySleep` response, in the local time of the night.
pub fn sleep_night(data: &Value) -> SleepNight {
    let summary = data.get("dailySleepDTO").unwrap_or(data);
    SleepNight {
        start: local_time(summary, "sleepStartTimestampLocal"),
        end: local_time(summary, "sleepEndTimestampLocal"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_local_start_and_end() {
        let data = json!({
            "sleepStartTimestampGMT": 1_767_301_200_000_i64,
            "sleepStartTimestampLocal": 1_767_304_800_000_i64,
            "sleepEndTimestampLocal": 1_767_330_000_000_i64,
        });
        let night = sleep_night(&data);
        assert_eq!(night.start.as_deref(), Some("2026-01-01 22:00:00"));
        assert_eq!(night.end.as_deref(), Some("2026-01-02 05:00:00"));
    }

    #[test]
    fn has_no_times_without_them() {
        let night = sleep_night(&json!({"dailySleepDTO": {"sleepTimeSeconds": 27000}}));
        assert_eq!((night.start, night.end), (None, None));
    }
}
