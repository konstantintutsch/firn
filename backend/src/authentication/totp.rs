//! A second step when signing in with a password: a code from an
//! authenticator app, after RFC 6238 with 6 digits every 30 seconds. The
//! secret is only stored encrypted with the key from APP_SECRET.

use std::time::{Duration, Instant};

use rand::RngCore;
use totp_rs::{Builder, Totp};

use uuid::Uuid;

use crate::database;
use crate::endpoints::ApiError;
use crate::models::{TotpSetup, User};
use crate::secret;
use crate::state::AppState;

use super::oidc::{Auth, MAX_PENDING_LOGINS};
use super::password::{check_current_password, require_enabled};
use super::session::{NewSession, start_session};

/// Holds the sign-in that waits for a code, after the password was right.
pub const TOTP_COOKIE: &str = "firn_totp";
/// How long a person has to enter the code after the password.
pub(crate) const CODE_TIMEOUT: Duration = Duration::from_secs(300);
/// Codes that can be tried before the password is needed again.
const MAX_CODE_ATTEMPTS: u32 = 5;
/// What the authenticator app shows above the code.
const ISSUER: &str = "Firn";
/// 160 bits, which RFC 4226 recommends.
const SECRET_BYTES: usize = 20;

pub(crate) struct PendingCode {
    user_id: Uuid,
    started: Instant,
    attempts: u32,
}

/// Allows codes from one step before and after the current one, for clocks
/// that are a little off. The name is only needed for the QR code.
fn totp(secret: Vec<u8>, account_name: &str) -> anyhow::Result<Totp> {
    Ok(Builder::new()
        .with_secret(secret)
        .with_issuer(Some(ISSUER))
        .with_account_name(account_name)
        .build()?)
}

/// Apps often show codes in groups, like `123 456`.
fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The time step of a code that is valid now, if there is one.
fn check_code(totp: &Totp, code: &str) -> Option<i64> {
    let step = totp.check_current(&normalize_code(code))?;
    i64::try_from(step).ok()
}

/// The username to show in the app. A code is only asked for with the
/// password, so the account needs one.
fn account_name(user: &User) -> Result<&str, ApiError> {
    match (&user.username, &user.password_hash) {
        (Some(username), Some(_)) => Ok(username),
        _ => Err(ApiError::Conflict("add a password first")),
    }
}

/// Saves a new random secret for the account, in place of one that was never
/// confirmed. Signing in only needs codes from it once [`enable_totp`]
/// confirms one. Turn two-factor authentication off first to replace a
/// confirmed secret.
pub(crate) async fn totp_setup(state: &AppState, user: &User) -> Result<TotpSetup, ApiError> {
    require_enabled(state)?;
    let mut secret = vec![0; SECRET_BYTES];
    rand::rng().fill_bytes(&mut secret);
    let totp = totp(secret, account_name(user)?)?;
    let sealed = state.auth.secret_box.encrypt(totp.secret().as_bytes())?;
    if !database::set_new_totp(&state.pool, user.id, &sealed.ciphertext, &sealed.nonce).await? {
        return Err(ApiError::Conflict(
            "two-factor authentication is on already",
        ));
    }
    Ok(TotpSetup {
        secret: totp.secret().to_base32(),
        url: totp.to_url().map_err(anyhow::Error::from)?,
        qr_png: totp.to_qr_base64().map_err(anyhow::Error::from)?,
    })
}

/// Confirms the secret from [`totp_setup`] once the app shows a valid code
/// for it, so that signing in with the password also needs a code from then on.
pub(crate) async fn enable_totp(
    state: &AppState,
    user: &User,
    code: &str,
    current_password: &str,
) -> Result<(), ApiError> {
    require_enabled(state)?;
    account_name(user)?;
    check_current_password(user, Some(current_password)).await?;
    if user.totp {
        return Err(ApiError::Conflict(
            "two-factor authentication is on already",
        ));
    }
    let (Some(ciphertext), Some(nonce)) = (&user.totp_secret_ciphertext, &user.totp_secret_nonce)
    else {
        return Err(ApiError::Conflict("set up two-factor authentication first"));
    };
    let secret = state.auth.secret_box.decrypt(ciphertext, nonce)?;
    let step =
        check_code(&totp(secret, "")?, code).ok_or(ApiError::BadRequest("the code is wrong"))?;
    // The confirming code counts as used, so that it cannot also sign in.
    if !database::confirm_totp(&state.pool, user.id, ciphertext, step).await? {
        return Err(ApiError::Conflict(
            "the setup changed. Scan the new QR code",
        ));
    }
    tracing::info!(user_id = %user.id, "turned on two-factor authentication");
    Ok(())
}

/// Removes the secret, so that the password alone signs in again.
pub(crate) async fn disable_totp(
    state: &AppState,
    user: &User,
    current_password: &str,
) -> Result<(), ApiError> {
    require_enabled(state)?;
    check_current_password(user, Some(current_password)).await?;
    database::remove_totp(&state.pool, user.id).await?;
    tracing::info!(user_id = %user.id, "turned off two-factor authentication");
    Ok(())
}

pub(super) fn needs_code(user: &User) -> bool {
    user.totp
}

/// Remembers a sign-in whose password was right, and returns the token that
/// [`code_login`] finishes it with.
pub(super) fn begin_code_login(auth: &Auth, user_id: Uuid) -> Result<String, ApiError> {
    let token = secret::random_token();
    let mut pending = auth.pending_codes.lock().unwrap();
    pending.retain(|_, login| login.started.elapsed() < CODE_TIMEOUT);
    if pending.len() >= MAX_PENDING_LOGINS {
        return Err(ApiError::TooManyRequests(
            "too many sign-ins at once. Try again in a few minutes",
        ));
    }
    pending.insert(
        token.clone(),
        PendingCode {
            user_id,
            started: Instant::now(),
            attempts: 0,
        },
    );
    Ok(token)
}

/// Finishes a sign-in from [`begin_code_login`] with the code from the
/// authenticator app, and starts a session. Each code
/// only signs in once, and after a few wrong codes the password is needed again.
pub(crate) async fn code_login(
    state: &AppState,
    token: Option<&str>,
    code: &str,
) -> Result<NewSession, ApiError> {
    require_enabled(state)?;
    let token = token.ok_or(ApiError::LoginExpired)?;
    // Counts the attempt before checking it, so that requests at once cannot
    // try more codes than allowed.
    let user_id = {
        let mut pending = state.auth.pending_codes.lock().unwrap();
        let login = pending
            .get_mut(token)
            .filter(|login| login.started.elapsed() < CODE_TIMEOUT)
            .ok_or(ApiError::LoginExpired)?;
        login.attempts += 1;
        let user_id = login.user_id;
        if login.attempts >= MAX_CODE_ATTEMPTS {
            pending.remove(token);
        }
        user_id
    };
    let user = database::user_by_id(&state.pool, user_id)
        .await?
        .ok_or(ApiError::LoginExpired)?;
    if !code_is_right(state, &user, code).await? {
        return Err(ApiError::WrongCode);
    }
    state.auth.pending_codes.lock().unwrap().remove(token);
    tracing::info!(%user_id, "signed in with a password and a code");
    Ok(start_session(state, user_id).await?)
}

/// Marks the code's time step as used if it is right. Right without two-factor
/// authentication, which the account may have turned off after the password
/// was checked.
async fn code_is_right(state: &AppState, user: &User, code: &str) -> anyhow::Result<bool> {
    let (true, Some(ciphertext), Some(nonce)) = (
        user.totp,
        &user.totp_secret_ciphertext,
        &user.totp_secret_nonce,
    ) else {
        return Ok(true);
    };
    let secret = state.auth.secret_box.decrypt(ciphertext, nonce)?;
    let Some(step) = check_code(&totp(secret, "")?, code) else {
        return Ok(false);
    };
    database::use_totp_step(&state.pool, user.id, step).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_totp() -> Totp {
        totp(vec![7; SECRET_BYTES], "alice").unwrap()
    }

    #[test]
    fn accepts_the_current_code_with_spaces() {
        let totp = test_totp();
        let code = totp.generate_current().to_string();
        let spaced = format!("{} {}", &code[..3], &code[3..]);
        assert!(check_code(&totp, &spaced).is_some());
    }

    #[test]
    fn refuses_other_codes() {
        let totp = test_totp();
        let code = totp.generate_current().to_string();
        let wrong = format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000);
        assert!(check_code(&totp, &wrong).is_none());
        assert!(check_code(&totp, "").is_none());
        assert!(check_code(&totp, "abcdef").is_none());
    }

    #[test]
    fn names_firn_and_the_account_in_the_url() {
        let url = test_totp().to_url().unwrap();
        assert!(url.starts_with("otpauth://totp/Firn:alice?"));
        assert!(url.contains("issuer=Firn"));
    }
}
