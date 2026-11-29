use axum::extract::FromRequestParts;
use axum::http::header::{COOKIE, LOCATION, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use uuid::Uuid;

use crate::database;
use crate::endpoints::ApiError;
use crate::models::User;
use crate::secret::{self};
use crate::state::AppState;

use super::oidc::Auth;
use super::token::ACCESS_SECONDS;

/// Holds the access token, which every request to the API needs.
pub const ACCESS_COOKIE: &str = "firn_access";
/// Holds the refresh token, which only gets a new access token.
pub const REFRESH_COOKIE: &str = "firn_refresh";
/// Where the browser sends the refresh token: to sign-in, refresh and sign-out.
pub(crate) const REFRESH_PATH: &str = "/api/auth";
pub(crate) const SESSION_DAYS: i64 = 30;

/// The signed-in account, from a valid access token. Answers 401 without one.
///
/// Checking it needs no database, so the account may have been deleted since.
pub struct CurrentUser {
    pub id: Uuid,
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = cookie(&parts.headers, ACCESS_COOKIE).ok_or(ApiError::Unauthorized)?;
        let claims = state
            .auth
            .access_keys
            .verify(token)
            .ok_or(ApiError::Unauthorized)?;
        Ok(CurrentUser {
            id: claims.user_id,
            session_id: claims.session_id,
        })
    }
}

impl CurrentUser {
    /// The whole account. Answers 401 if it was deleted since the access token was made.
    pub(crate) async fn load(&self, state: &AppState) -> Result<User, ApiError> {
        database::user_by_id(&state.pool, self.id)
            .await?
            .ok_or(ApiError::Unauthorized)
    }
}

/// The tokens of a new session.
pub(crate) struct NewSession {
    refresh: String,
    access: String,
}

/// Starts a session of the account.
pub(crate) async fn start_session(state: &AppState, user_id: Uuid) -> anyhow::Result<NewSession> {
    let refresh = secret::random_token();
    let expires = Utc::now() + chrono::Duration::days(SESSION_DAYS);
    let session_id =
        database::create_session(&state.pool, user_id, &secret::sha256(&refresh), expires).await?;
    let access = state.auth.access_keys.issue(user_id, session_id)?;
    Ok(NewSession { refresh, access })
}

/// A new access token for the session of the refresh token, unless the
/// session has ended or expired.
pub(crate) async fn refresh_session(
    state: &AppState,
    refresh: &str,
) -> anyhow::Result<Option<String>> {
    let Some((session_id, user_id)) =
        database::session_by_token(&state.pool, &secret::sha256(refresh)).await?
    else {
        return Ok(None);
    };
    Ok(Some(state.auth.access_keys.issue(user_id, session_id)?))
}

impl Auth {
    pub(crate) fn access_cookie(&self, access: &str) -> HeaderValue {
        self.cookie(ACCESS_COOKIE, access, ACCESS_SECONDS, "/")
    }

    /// The cookies of both tokens.
    pub(crate) fn session_cookies(&self, session: &NewSession) -> Vec<HeaderValue> {
        vec![
            self.access_cookie(&session.access),
            self.cookie(
                REFRESH_COOKIE,
                &session.refresh,
                SESSION_DAYS * 24 * 3600,
                REFRESH_PATH,
            ),
        ]
    }

    /// Removes the cookies of both tokens.
    pub(crate) fn clear_session_cookies(&self) -> Vec<HeaderValue> {
        vec![
            self.cookie(ACCESS_COOKIE, "", 0, "/"),
            self.cookie(REFRESH_COOKIE, "", 0, REFRESH_PATH),
        ]
    }
}

pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| {
            let (key, value) = pair.trim().split_once('=')?;
            (key == name).then_some(value)
        })
}

pub(crate) fn redirect(location: &str, cookies: Vec<HeaderValue>) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    headers.insert(
        LOCATION,
        HeaderValue::from_str(location).expect("locations are URL-safe"),
    );
    for cookie in cookies {
        headers.append(SET_COOKIE, cookie);
    }
    response
}
