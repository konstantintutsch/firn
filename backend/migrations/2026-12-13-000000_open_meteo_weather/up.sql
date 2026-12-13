-- Weather from Open-Meteo, for activities that Garmin lists none for. The
-- Personal API never does, so most activities get theirs from here.
ALTER TABLE activities
    ADD COLUMN fetched_weather JSONB,
    -- Set when Open-Meteo was asked, also if it had no answer, so that nobody asks twice.
    ADD COLUMN weather_checked_at TIMESTAMPTZ;

-- Garmin's weather stays first. A JSON null from Garmin counts as none.
ALTER TABLE activities DROP COLUMN weather;
ALTER TABLE activities
    ADD COLUMN weather JSONB
        GENERATED ALWAYS AS (COALESCE(
            NULLIF(details -> 'weather', 'null'),
            NULLIF(summary -> 'weather', 'null'),
            fetched_weather
        )) STORED;
