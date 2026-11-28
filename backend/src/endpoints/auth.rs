//! `/api/auth`: signing in through the OpenID Connect provider or with a
//! password, getting a new access token, and signing out.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, require_header};
use crate::authentication::{
    self, ACCESS_SECONDS, LOGIN_COOKIE, NewSession, REFRESH_COOKIE, cookie, redirect,
};
use crate::database;
use crate::models::{AccessToken, AuthMethods, CallbackQuery, ErrorBody, PasswordCredentials};
use crate::secret;
use crate::state::AppState;

/// With a limit for each client, to slow down guessing.
pub(super) fn router() -> OpenApiRouter<AppState> {
    authentication::limited(
        OpenApiRouter::new()
            .routes(routes!(methods))
            .routes(routes!(login))
            .routes(routes!(callback))
            .routes(routes!(password_login))
            .routes(routes!(password_signup))
            .routes(routes!(refresh))
            .routes(routes!(logout)),
    )
}

/// How people can sign in, for the sign-in screen. Needs no session.
#[utoipa::path(
    get,
    path = "/api/auth/methods",
    responses((status = 200, body = AuthMethods))
)]
pub(super) async fn methods(State(state): State<AppState>) -> Json<AuthMethods> {
    let password = &state.auth.password;
    Json(AuthMethods {
        oidc: state.auth.has_oidc(),
        password: password.enabled,
        signup: password.enabled && password.signup,
    })
}

/// Signs in with a username and a password, and starts a session.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    post,
    path = "/api/auth/password/login",
    request_body = PasswordCredentials,
    responses(
        (status = 204, description = "Signed in. The access and refresh tokens are in cookies"),
        (status = 401, description = "Wrong username or password", body = ErrorBody),
        (status = 403, description = "Passwords are turned off, or the header is missing", body = ErrorBody),
        (status = 429, description = "Too many sign-ins from this client", body = ErrorBody),
    )
)]
pub(super) async fn password_login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PasswordCredentials>,
) -> Result<Response, ApiError> {
    require_header(&headers)?;
    let session = authentication::password_login(&state, &body.username, &body.password).await?;
    Ok(signed_in(&state, &session))
}

/// Creates an account that signs in with a password, and starts a session.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    post,
    path = "/api/auth/password/signup",
    request_body = PasswordCredentials,
    responses(
        (status = 204, description = "Created and signed in. The access and refresh tokens are in cookies"),
        (status = 400, description = "The username or password is not allowed", body = ErrorBody),
        (status = 403, description = "Creating accounts is turned off, or the header is missing", body = ErrorBody),
        (status = 409, description = "The username is taken", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn password_signup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PasswordCredentials>,
) -> Result<Response, ApiError> {
    require_header(&headers)?;
    let session = authentication::password_signup(&state, &body.username, &body.password).await?;
    Ok(signed_in(&state, &session))
}

fn signed_in(state: &AppState, session: &NewSession) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in state.auth.session_cookies(session) {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    response
}

/// Sends the browser to the OpenID Connect provider to sign in.
#[utoipa::path(
    get,
    path = "/api/auth/login",
    responses(
        (status = 303, description = "Redirects to the provider"),
        (status = 409, description = "OpenID Connect is not set up", body = ErrorBody),
        (status = 429, description = "Too many sign-ins are under way", body = ErrorBody),
    )
)]
pub(super) async fn login(State(state): State<AppState>) -> Result<Response, ApiError> {
    authentication::begin_login(&state.auth).await
}

/// Where the provider sends the browser back to. Starts a session and opens the app.
#[utoipa::path(
    get,
    path = "/api/auth/callback",
    params(CallbackQuery),
    responses((status = 303, description = "Opens the app, with `?login=failed` on failure"))
)]
pub(super) async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let clear_login = state.auth.cookie(LOGIN_COOKIE, "", 0, "/api/auth");
    match authentication::finish_login(&state, &headers, query).await {
        Ok(session) => {
            let mut cookies = state.auth.session_cookies(&session);
            cookies.push(clear_login);
            redirect("/", cookies)
        }
        Err(error) => {
            tracing::warn!("sign-in failed: {error:#}");
            redirect("/?login=failed", vec![clear_login])
        }
    }
}

/// Gives a new access token for the session of the refresh token, which
/// stays the same. Access tokens are valid for 15 minutes.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    post,
    path = "/api/auth/refresh",
    responses(
        (status = 200, description = "The new access token is in a cookie", body = AccessToken),
        (status = 401, description = "No session, or it has ended or expired", body = ErrorBody),
        (status = 403, description = "The X-Requested-With header is missing", body = ErrorBody),
        (status = 429, description = "Too many requests from this client", body = ErrorBody),
    )
)]
pub(super) async fn refresh(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_header(&headers)?;
    let token = cookie(&headers, REFRESH_COOKIE).ok_or(ApiError::Unauthorized)?;
    let access = authentication::refresh_session(&state, token)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let mut response = Json(AccessToken {
        expires_in: ACCESS_SECONDS,
    })
    .into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, state.auth.access_cookie(&access));
    Ok(response)
}

/// Ends the session. Its access token keeps working until it expires.
#[utoipa::path(
    post,
    path = "/api/auth/logout",
    responses(
        (status = 204, description = "Signed out"),
        (status = 403, description = "The X-Requested-With header is missing", body = ErrorBody),
    )
)]
pub(super) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_header(&headers)?;
    if let Some(token) = cookie(&headers, REFRESH_COOKIE) {
        database::delete_session(&state.pool, &secret::sha256(token)).await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in state.auth.clear_session_cookies() {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    Ok(response)
}
