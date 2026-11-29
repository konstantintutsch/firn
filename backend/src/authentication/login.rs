use std::time::Instant;

use anyhow::Context;
use axum::http::HeaderMap;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use serde::Deserialize;

use crate::database;
use crate::endpoints::ApiError;
use crate::models::CallbackQuery;
use crate::secret::{self};
use crate::state::AppState;

use super::oidc::{Auth, LOGIN_TIMEOUT, MAX_PENDING_LOGINS, PendingLogin};
use super::password::normalize_username;
use super::session::{NewSession, cookie, redirect, start_session};

pub(crate) const LOGIN_COOKIE: &str = "firn_login";

/// Remembers a new sign-in and answers with the redirect to the provider.
pub(crate) async fn begin_login(auth: &Auth) -> Result<Response, ApiError> {
    let Some(oidc) = &auth.oidc else {
        return Err(ApiError::Conflict(
            "OpenID Connect is not set up. Set OIDC_ISSUER and OIDC_CLIENT_ID in .env",
        ));
    };
    let discovery = auth.discovery(oidc).await?;

    let login_state = secret::random_token();
    let nonce = secret::random_token();
    let verifier = secret::random_token();
    let challenge = secret::code_challenge(&verifier);
    {
        let mut pending = auth.pending.lock().unwrap();
        pending.retain(|_, login| login.started.elapsed() < LOGIN_TIMEOUT);
        if pending.len() >= MAX_PENDING_LOGINS {
            return Err(ApiError::TooManyRequests(
                "too many sign-ins at once. Try again in a few minutes",
            ));
        }
        pending.insert(
            login_state.clone(),
            PendingLogin {
                nonce: nonce.clone(),
                verifier,
                started: Instant::now(),
            },
        );
    }

    let mut url = reqwest::Url::parse(&discovery.authorization_endpoint)
        .map_err(|error| anyhow::anyhow!("invalid authorization endpoint: {error}"))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &oidc.client_id)
        .append_pair("redirect_uri", &auth.redirect_url())
        .append_pair("scope", "openid email profile")
        .append_pair("state", &login_state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    // Ties the login to this browser, so that a link from someone else cannot finish it.
    let cookie = auth.cookie(
        LOGIN_COOKIE,
        &login_state,
        LOGIN_TIMEOUT.as_secs() as i64,
        "/api/auth",
    );
    Ok(redirect(url.as_str(), vec![cookie]))
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
    access_token: Option<String>,
}

/// The profile claims, which some providers like Authelia only return here.
#[derive(Deserialize)]
struct UserInfo {
    sub: String,
    email: Option<String>,
    name: Option<String>,
    preferred_username: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    azp: Option<String>,
    email: Option<String>,
    name: Option<String>,
    preferred_username: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, client_id: &str) -> bool {
        match self {
            Audience::One(audience) => audience == client_id,
            Audience::Many(audiences) => audiences.iter().any(|audience| audience == client_id),
        }
    }

    fn is_many(&self) -> bool {
        matches!(self, Audience::Many(audiences) if audiences.len() > 1)
    }
}

/// Starts a session of the account that signed in.
pub(crate) async fn finish_login(
    state: &AppState,
    headers: &HeaderMap,
    query: CallbackQuery,
) -> anyhow::Result<NewSession> {
    let auth = &state.auth;
    let oidc = auth.oidc.as_ref().context("OpenID Connect is not set up")?;
    if let Some(error) = query.error {
        anyhow::bail!("the provider answered {error}");
    }
    let code = query.code.context("no code")?;
    let login_state = query.state.context("no state")?;
    if cookie(headers, LOGIN_COOKIE) != Some(login_state.as_str()) {
        anyhow::bail!("the state does not belong to this browser");
    }
    let pending = auth
        .pending
        .lock()
        .unwrap()
        .remove(&login_state)
        .filter(|login| login.started.elapsed() < LOGIN_TIMEOUT)
        .context("unknown or expired state")?;
    let discovery = auth.discovery(oidc).await?;

    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", pending.verifier.as_str()),
    ];
    let redirect_url = auth.redirect_url();
    form.push(("redirect_uri", &redirect_url));
    let mut request = auth.http.post(&discovery.token_endpoint);
    match &oidc.client_secret {
        Some(secret) => request = request.basic_auth(&oidc.client_id, Some(secret)),
        None => form.push(("client_id", &oidc.client_id)),
    }
    let response = request.form(&form).send().await?;
    if !response.status().is_success() {
        anyhow::bail!("the token endpoint answered HTTP {}", response.status());
    }
    let tokens: TokenResponse = response.json().await?;
    let claims = id_token_claims(&tokens.id_token)?;

    if claims.iss.trim_end_matches('/') != discovery.issuer.trim_end_matches('/') {
        anyhow::bail!("the ID token names another issuer");
    }
    if !claims.aud.contains(&oidc.client_id) {
        anyhow::bail!("the ID token is for another client");
    }
    if claims.aud.is_many() && claims.azp.as_deref() != Some(oidc.client_id.as_str()) {
        anyhow::bail!("the ID token was issued to another client");
    }
    if claims.exp <= Utc::now().timestamp() {
        anyhow::bail!("the ID token has expired");
    }
    if claims.nonce.as_deref() != Some(pending.nonce.as_str()) {
        anyhow::bail!("the ID token has another nonce");
    }

    let mut email = claims.email;
    let mut name = claims.name;
    let mut preferred_username = claims.preferred_username;
    if (email.is_none() || name.is_none() || preferred_username.is_none())
        && let (Some(endpoint), Some(access_token)) =
            (&discovery.userinfo_endpoint, &tokens.access_token)
    {
        let info: UserInfo = auth
            .http
            .get(endpoint)
            .bearer_auth(access_token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if info.sub != claims.sub {
            anyhow::bail!("the user info is about someone else");
        }
        email = email.or(info.email);
        name = name.or(info.name);
        preferred_username = preferred_username.or(info.preferred_username);
    }
    let name = name.or(preferred_username.clone());
    // Names that a password account could not have are left out.
    let username = preferred_username.and_then(|username| normalize_username(&username).ok());

    let (user, _) = database::sign_in_user(
        &state.pool,
        &discovery.issuer,
        &claims.sub,
        email.as_deref(),
        name.as_deref(),
        username.as_deref(),
    )
    .await?;
    tracing::info!(user_id = %user.id, "signed in");
    start_session(state, user.id).await
}

fn id_token_claims(id_token: &str) -> anyhow::Result<Claims> {
    let payload = id_token.split('.').nth(1).context("malformed ID token")?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .context("malformed ID token")?;
    Ok(serde_json::from_slice(&payload)?)
}
