ALTER TABLE activities DROP COLUMN weather;
ALTER TABLE activities
    ADD COLUMN weather JSONB
        GENERATED ALWAYS AS (COALESCE(details -> 'weather', summary -> 'weather')) STORED;
ALTER TABLE activities
    DROP COLUMN fetched_weather,
    DROP COLUMN weather_checked_at;
