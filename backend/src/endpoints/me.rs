//! `/api/me`: the signed-in account, its password, its two-factor
//! authentication and its Garmin key.

use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, require_header};
use crate::authentication::{self, CurrentUser};
use crate::database;
use crate::garmin::{GarminClient, GarminError};
use crate::models::{
    DisableTotp, EnableTotp, ErrorBody, GarminKey, Me, SetPassword, SetUsername, TotpSetup,
};
use crate::state::AppState;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(me, delete_me))
        .routes(routes!(set_garmin_key, delete_garmin_key))
        // With a limit for each client, to slow down guessing the current password.
        .merge(authentication::limited(
            OpenApiRouter::new()
                .routes(routes!(set_username))
                .routes(routes!(set_password, delete_password))
                .routes(routes!(totp_setup))
                .routes(routes!(enable_totp, disable_totp)),
        ))
}

/// Deletes the account with all its activities, files, health data and
/// sessions, and signs out. This cannot be undone.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    delete,
    path = "/api/me",
    responses(
        (status = 204, description = "The account is deleted"),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The header is missing", body = ErrorBody),
    )
)]
pub(super) async fn delete_me(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_header(&headers)?;
    state.cancel_sync(user.id);
    // The files first: once the rows are gone, nothing says which files were the account's.
    for id in database::activity_ids(&state.pool, user.id).await? {
        state.files.remove_activity(id).await?;
    }
    database::delete_user(&state.pool, user.id).await?;
    state.forget_tracks(user.id);
    tracing::info!(user_id = %user.id, "deleted an account");
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in state.auth.clear_session_cookies() {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    Ok(response)
}

/// The signed-in account.
#[utoipa::path(
    get,
    path = "/api/me",
    responses(
        (status = 200, body = Me),
        (status = 401, description = "Not signed in", body = ErrorBody),
    )
)]
pub(super) async fn me(
    State(state): State<AppState>,
    user: CurrentUser,
) -> Result<Json<Me>, ApiError> {
    let user = user.load(&state).await?;
    Ok(Json(Me {
        id: user.id,
        can_change_username: !authentication::username_locked(&state, &user),
        name: user.name,
        email: user.email,
        username: user.username,
        has_garmin_key: user.garmin_api_key.is_some(),
        has_password: user.password_hash.is_some(),
        has_oidc: user.oidc_subject.is_some(),
        has_totp: user.totp,
    }))
}

/// Sets the account's username, or changes it. Needs the current password if
/// the account has one. The username of an account that signs in through
/// OpenID Connect comes from the provider and cannot change here.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    put,
    path = "/api/me/username",
    request_body = SetUsername,
    responses(
        (status = 204, description = "Saved"),
        (status = 400, description = "The username is not allowed", body = ErrorBody),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The current password is wrong, the username comes from the provider, passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 409, description = "The username is taken", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn set_username(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<SetUsername>,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    authentication::change_username(
        &state,
        &user.load(&state).await?,
        &body.username,
        body.current_password.as_deref(),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets the account's password, or changes it, and ends its other sessions.
/// Their access tokens keep working until they expire.
/// Needs a username, and the current password if the account has one.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    put,
    path = "/api/me/password",
    request_body = SetPassword,
    responses(
        (status = 204, description = "Saved"),
        (status = 400, description = "The password is not allowed, or the account has no username yet", body = ErrorBody),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The current password is wrong, passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 409, description = "The provider gave no username", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn set_password(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<SetPassword>,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    authentication::change_password(
        &state,
        &user.load(&state).await?,
        user.session_id,
        body.current_password.as_deref(),
        &body.new_password,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes the account's password and its two-factor authentication, and
/// keeps the username. Only for accounts that can also sign in through OpenID
/// Connect.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    delete,
    path = "/api/me/password",
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The X-Requested-With header is missing", body = ErrorBody),
        (status = 409, description = "The account has no other way to sign in", body = ErrorBody),
    )
)]
pub(super) async fn delete_password(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    if user.load(&state).await?.oidc_subject.is_none() {
        return Err(ApiError::Conflict(
            "the account has no other way to sign in",
        ));
    }
    database::remove_password(&state.pool, user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes a new TOTP secret for an authenticator app, with a QR code, in place
/// of one that was never confirmed. Signing in only needs codes from it once
/// `PUT /api/me/totp` confirms one.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    post,
    path = "/api/me/totp/setup",
    responses(
        (status = 200, body = TotpSetup),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "Passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 409, description = "The account has no password, or two-factor authentication is on already", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn totp_setup(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
) -> Result<Json<TotpSetup>, ApiError> {
    require_header(&headers)?;
    Ok(Json(
        authentication::totp_setup(&state, &user.load(&state).await?).await?,
    ))
}

/// Turns on two-factor authentication with the secret from
/// `POST /api/me/totp/setup`, once a code from it is right. From then on,
/// signing in with the password also needs a code.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    put,
    path = "/api/me/totp",
    request_body = EnableTotp,
    responses(
        (status = 204, description = "Turned on"),
        (status = 400, description = "The code is wrong", body = ErrorBody),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The current password is wrong, passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 409, description = "The account has no password or no new secret, two-factor authentication is on already, or another setup replaced the secret", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn enable_totp(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<EnableTotp>,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    let user = user.load(&state).await?;
    authentication::enable_totp(&state, &user, &body.code, &body.current_password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Turns off two-factor authentication, so that the password alone signs in.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    delete,
    path = "/api/me/totp",
    request_body = DisableTotp,
    responses(
        (status = 204, description = "Turned off"),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The current password is wrong, passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn disable_totp(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<DisableTotp>,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    let user = user.load(&state).await?;
    authentication::disable_totp(&state, &user, &body.current_password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Saves the account's Garmin Personal API key, after checking that Garmin accepts it.
#[utoipa::path(
    put,
    path = "/api/me/garmin-key",
    request_body = GarminKey,
    responses(
        (status = 204, description = "Saved"),
        (status = 400, description = "Garmin refused the key", body = ErrorBody),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The X-Requested-With header is missing", body = ErrorBody),
    )
)]
pub(super) async fn set_garmin_key(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    Json(body): Json<GarminKey>,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    let key = body.api_key.trim();
    if key.is_empty() {
        return Err(ApiError::BadRequest("the API key is empty"));
    }
    let mut client = GarminClient::new(&state.garmin.base_url, key)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    match client.verify_key().await {
        Ok(()) => {}
        Err(GarminError::InvalidApiKey) => {
            return Err(ApiError::BadRequest("Garmin refused this API key"));
        }
        Err(error) => return Err(ApiError::BadGateway(error.to_string())),
    }
    database::set_garmin_key(
        &state.pool,
        user.id,
        Some(&state.auth.secret_box.seal(key)?),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Forgets the account's Garmin key. Saved data stays.
#[utoipa::path(
    delete,
    path = "/api/me/garmin-key",
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "Not signed in", body = ErrorBody),
        (status = 403, description = "The X-Requested-With header is missing", body = ErrorBody),
    )
)]
pub(super) async fn delete_garmin_key(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    require_header(&headers)?;
    database::set_garmin_key(&state.pool, user.id, None).await?;
    // Without the key, a running sync should not keep using it.
    state.cancel_sync(user.id);
    Ok(StatusCode::NO_CONTENT)
}
