ALTER TABLE users ADD COLUMN old_id BIGSERIAL;

ALTER TABLE sessions ADD COLUMN old_user_id BIGINT;
UPDATE sessions SET old_user_id = users.old_id
    FROM users WHERE users.id = sessions.user_id;
ALTER TABLE sessions DROP COLUMN user_id;
ALTER TABLE sessions RENAME COLUMN old_user_id TO user_id;
ALTER TABLE sessions ALTER COLUMN user_id SET NOT NULL;

ALTER TABLE activities ADD COLUMN old_user_id BIGINT;
UPDATE activities SET old_user_id = users.old_id
    FROM users WHERE users.id = activities.user_id;
ALTER TABLE activities DROP COLUMN user_id;
ALTER TABLE activities RENAME COLUMN old_user_id TO user_id;

ALTER TABLE garmin_documents ADD COLUMN old_user_id BIGINT;
UPDATE garmin_documents SET old_user_id = users.old_id
    FROM users WHERE users.id = garmin_documents.user_id;
ALTER TABLE garmin_documents DROP COLUMN user_id;
ALTER TABLE garmin_documents RENAME COLUMN old_user_id TO user_id;
ALTER TABLE garmin_documents ALTER COLUMN user_id SET NOT NULL;

ALTER TABLE daily_metrics ADD COLUMN old_user_id BIGINT;
UPDATE daily_metrics SET old_user_id = users.old_id
    FROM users WHERE users.id = daily_metrics.user_id;
ALTER TABLE daily_metrics DROP COLUMN user_id;
ALTER TABLE daily_metrics RENAME COLUMN old_user_id TO user_id;
ALTER TABLE daily_metrics ALTER COLUMN user_id SET NOT NULL;

ALTER TABLE routes ADD COLUMN old_user_id BIGINT;
UPDATE routes SET old_user_id = users.old_id
    FROM users WHERE users.id = routes.user_id;
ALTER TABLE routes DROP COLUMN user_id;
ALTER TABLE routes RENAME COLUMN old_user_id TO user_id;
ALTER TABLE routes ALTER COLUMN user_id SET NOT NULL;

ALTER TABLE users DROP COLUMN id;
ALTER TABLE users RENAME COLUMN old_id TO id;
ALTER SEQUENCE users_old_id_seq RENAME TO users_id_seq;
ALTER TABLE users ADD CONSTRAINT users_pkey PRIMARY KEY (id);

ALTER TABLE sessions
    ADD CONSTRAINT sessions_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
CREATE INDEX sessions_user_idx ON sessions (user_id);
ALTER TABLE activities
    ADD CONSTRAINT activities_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
CREATE INDEX activities_user_idx ON activities (user_id, started_at);
ALTER TABLE garmin_documents
    ADD PRIMARY KEY (user_id, kind, period),
    ADD CONSTRAINT garmin_documents_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
ALTER TABLE daily_metrics
    ADD PRIMARY KEY (user_id, metric, day, seq),
    ADD CONSTRAINT daily_metrics_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
ALTER TABLE routes
    ADD CONSTRAINT routes_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
CREATE INDEX routes_user_idx ON routes (user_id, created_at);
