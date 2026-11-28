//! `/api/auth`: signing in through the OpenID Connect provider or with a
//! password, and out.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, require_header};
use crate::authentication::{self, LOGIN_COOKIE, SESSION_COOKIE, SESSION_DAYS, cookie, redirect};
use crate::database;
use crate::models::{AuthMethods, CallbackQuery, ErrorBody, PasswordCredentials};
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
        (status = 204, description = "Signed in. The session is in a cookie"),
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
    let token = authentication::password_login(&state, &body.username, &body.password).await?;
    Ok(signed_in(&state, &token))
}

/// Creates an account that signs in with a password, and starts a session.
///
/// Requires the `X-Requested-With` header.
#[utoipa::path(
    post,
    path = "/api/auth/password/signup",
    request_body = PasswordCredentials,
    responses(
        (status = 204, description = "Created and signed in. The session is in a cookie"),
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
    let token = authentication::password_signup(&state, &body.username, &body.password).await?;
    Ok(signed_in(&state, &token))
}

fn signed_in(state: &AppState, token: &str) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        state
            .auth
            .cookie(SESSION_COOKIE, token, SESSION_DAYS * 24 * 3600, "/"),
    );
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
        Ok(token) => {
            let session = state
                .auth
                .cookie(SESSION_COOKIE, &token, SESSION_DAYS * 24 * 3600, "/");
            redirect("/", vec![clear_login, session])
        }
        Err(error) => {
            tracing::warn!("sign-in failed: {error:#}");
            redirect("/?login=failed", vec![clear_login])
        }
    }
}

/// Ends the session.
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
    if let Some(token) = cookie(&headers, SESSION_COOKIE) {
        database::delete_session(&state.pool, &secret::sha256(token)).await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, state.auth.cookie(SESSION_COOKIE, "", 0, "/"));
    Ok(response)
}
