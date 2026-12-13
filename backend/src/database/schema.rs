// @generated automatically by Diesel CLI.

diesel::table! {
    activities (id) {
        id -> Uuid,
        name -> Text,
        activity_type -> Text,
        started_at -> Timestamptz,
        distance_m -> Nullable<Float8>,
        duration_s -> Nullable<Float8>,
        summary -> Jsonb,
        track_synced_at -> Nullable<Timestamptz>,
        original_zip -> Nullable<Bytea>,
        description -> Nullable<Text>,
        location -> Nullable<Text>,
        started_local -> Nullable<Text>,
        search_text -> Nullable<Text>,
        user_id -> Nullable<Uuid>,
        details -> Nullable<Jsonb>,
        workouts -> Nullable<Jsonb>,
        images_synced_at -> Nullable<Timestamptz>,
        vo2_max_checked_at -> Nullable<Timestamptz>,
        vo2_max -> Nullable<Float8>,
        garmin_id -> Int8,
        preview -> Nullable<Jsonb>,
        devices -> Nullable<Jsonb>,
        devices_checked_at -> Nullable<Timestamptz>,
        weather -> Nullable<Jsonb>,
        training_effect_label -> Nullable<Text>,
        aerobic_training_effect -> Nullable<Float8>,
        fetched_weather -> Nullable<Jsonb>,
        weather_checked_at -> Nullable<Timestamptz>,
    }
}

diesel::table! {
    activity_images (activity_id, image_id) {
        activity_id -> Uuid,
        image_id -> Text,
        seq -> Int4,
        content_type -> Text,
        data -> Nullable<Bytea>,
    }
}

diesel::table! {
    daily_metrics (user_id, metric, day, seq) {
        user_id -> Uuid,
        day -> Date,
        metric -> Text,
        value -> Float8,
        seq -> Int4,
        activity_id -> Nullable<Uuid>,
    }
}

diesel::table! {
    garmin_documents (user_id, kind, period) {
        user_id -> Uuid,
        kind -> Text,
        period -> Text,
        data -> Nullable<Jsonb>,
        fetched_at -> Timestamptz,
    }
}

diesel::table! {
    routes (id) {
        id -> Uuid,
        user_id -> Uuid,
        name -> Text,
        description -> Nullable<Text>,
        distance_m -> Float8,
        elevation_gain_m -> Nullable<Float8>,
        points -> Jsonb,
        activity_id -> Nullable<Uuid>,
        created_at -> Timestamptz,
        preview -> Jsonb,
    }
}

diesel::table! {
    sessions (token_hash) {
        token_hash -> Bytea,
        user_id -> Uuid,
        created_at -> Timestamptz,
        expires_at -> Timestamptz,
        id -> Uuid,
    }
}

diesel::table! {
    track_points (activity_id, seq) {
        activity_id -> Uuid,
        seq -> Int4,
        lat -> Float8,
        lon -> Float8,
        x -> Nullable<Float8>,
        y -> Nullable<Float8>,
    }
}

diesel::table! {
    race_results (activity_id) {
        activity_id -> Uuid,
        distance_m -> Float8,
        time_s -> Float8,
        event -> Nullable<Text>,
        results_url -> Nullable<Text>,
        target_time_s -> Nullable<Float8>,
    }
}

diesel::table! {
    users (id) {
        oidc_issuer -> Nullable<Text>,
        oidc_subject -> Nullable<Text>,
        email -> Nullable<Text>,
        name -> Nullable<Text>,
        garmin_api_key -> Nullable<Bytea>,
        created_at -> Timestamptz,
        last_sync -> Nullable<Jsonb>,
        username -> Nullable<Text>,
        password_hash -> Nullable<Text>,
        totp_secret_ciphertext -> Nullable<Bytea>,
        totp_secret_nonce -> Nullable<Bytea>,
        totp -> Bool,
        totp_last_step -> Nullable<Int8>,
        id -> Uuid,
    }
}

diesel::joinable!(activities -> users (user_id));
diesel::joinable!(activity_images -> activities (activity_id));
diesel::joinable!(daily_metrics -> activities (activity_id));
diesel::joinable!(daily_metrics -> users (user_id));
diesel::joinable!(garmin_documents -> users (user_id));
diesel::joinable!(race_results -> activities (activity_id));
diesel::joinable!(routes -> users (user_id));
diesel::joinable!(sessions -> users (user_id));
diesel::joinable!(track_points -> activities (activity_id));

diesel::allow_tables_to_appear_in_same_query!(
    activities,
    activity_images,
    daily_metrics,
    garmin_documents,
    race_results,
    routes,
    sessions,
    track_points,
    users,
);
