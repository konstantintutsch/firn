//! Sign-in with a username and a password, which is only stored as an Argon2id hash.

use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use const_format::concatcp;
use uuid::Uuid;

use crate::database;
use crate::endpoints::ApiError;
use crate::models::User;
use crate::state::AppState;

use super::session::{NewSession, start_session};
use super::totp::{begin_code_login, needs_code};

/// Shorter passwords are too easy to guess.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// Longer passwords take long to hash, which anyone could ask for.
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MAX_USERNAME_CHARS: usize = 64;

pub struct PasswordSettings {
    /// Whether accounts can sign in with a password. Can only be off with OpenID Connect.
    pub enabled: bool,
    /// Whether anyone who reaches Firn can create an account with a password.
    pub signup: bool,
}

impl Default for PasswordSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            signup: true,
        }
    }
}

/// Checked against when the username is unknown, so that the answer takes as
/// long as for a wrong password and does not tell which usernames exist.
static UNKNOWN_USER_HASH: LazyLock<String> =
    LazyLock::new(|| hash("a password that nobody has").expect("hashing works"));

/// An Argon2id hash with a random salt, in the PHC string format.
fn hash(password: &str) -> anyhow::Result<String> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|error| anyhow::anyhow!("could not hash the password: {error}"))?
        .to_string())
}

/// Takes the parameters from the hash, so that hashes made with others still work.
fn verify(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

/// Hashing takes a while on purpose, so it runs off the async threads.
pub(crate) async fn hash_password(password: &str) -> anyhow::Result<String> {
    let password = password.to_owned();
    tokio::task::spawn_blocking(move || hash(&password)).await?
}

pub(crate) async fn verify_password(password: &str, hash: Option<&str>) -> anyhow::Result<bool> {
    let password = password.to_owned();
    let hash = hash.map(str::to_owned);
    Ok(tokio::task::spawn_blocking(move || match hash {
        Some(hash) => verify(&password, &hash),
        None => {
            verify(&password, &UNKNOWN_USER_HASH);
            false
        }
    })
    .await?)
}

/// Lowercase, so that case does not matter when signing in.
pub(crate) fn normalize_username(username: &str) -> Result<String, ApiError> {
    let username = username.trim().to_lowercase();
    if username.is_empty() {
        return Err(ApiError::BadRequest("the username is empty"));
    }
    if username.chars().count() > MAX_USERNAME_CHARS {
        return Err(ApiError::BadRequest(concatcp!(
            "the username is longer than ",
            MAX_USERNAME_CHARS,
            " characters"
        )));
    }
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '@');
    if !username.chars().all(allowed) {
        return Err(ApiError::BadRequest(
            "the username may only contain letters, digits and . _ - @",
        ));
    }
    Ok(username)
}

pub(crate) fn check_new_password(password: &str) -> Result<(), ApiError> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(ApiError::BadRequest(concatcp!(
            "the password needs at least ",
            MIN_PASSWORD_CHARS,
            " characters"
        )));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::BadRequest("the password is too long"));
    }
    Ok(())
}

pub(super) fn require_enabled(state: &AppState) -> Result<(), ApiError> {
    if state.auth.password.enabled {
        Ok(())
    } else {
        Err(ApiError::Forbidden(
            "signing in with a password is turned off",
        ))
    }
}

/// The username of an account that signs in through OpenID Connect comes from
/// the provider, as long as OpenID Connect is set up.
pub(crate) fn username_locked(state: &AppState, user: &User) -> bool {
    user.oidc_subject.is_some() && state.auth.has_oidc()
}

/// What a right password leads to.
pub(crate) enum PasswordLogin {
    /// A new session of the account.
    Session(NewSession),
    /// The account also needs a code from its authenticator app. The token
    /// finishes the sign-in with [`super::code_login`].
    CodeRequired(String),
}

/// Starts a session of the account, unless it also needs a code.
pub(crate) async fn password_login(
    state: &AppState,
    username: &str,
    password: &str,
) -> Result<PasswordLogin, ApiError> {
    require_enabled(state)?;
    // Names that could not have been saved still cost a hash, like unknown ones.
    let user = match normalize_username(username) {
        Ok(username) if password.len() <= MAX_PASSWORD_BYTES => {
            database::user_by_username(&state.pool, &username).await?
        }
        _ => None,
    };
    let hash = user.as_ref().and_then(|user| user.password_hash.as_deref());
    if !verify_password(password, hash).await? {
        return Err(ApiError::WrongPassword);
    }
    let user = user.expect("only saved accounts have a hash");
    if needs_code(&user) {
        return Ok(PasswordLogin::CodeRequired(begin_code_login(
            &state.auth,
            user.id,
        )?));
    }
    tracing::info!(user_id = %user.id, "signed in with a password");
    Ok(PasswordLogin::Session(start_session(state, user.id).await?))
}

/// Creates an account and starts its first session.
pub(crate) async fn password_signup(
    state: &AppState,
    username: &str,
    password: &str,
) -> Result<NewSession, ApiError> {
    require_enabled(state)?;
    if !state.auth.password.signup {
        return Err(ApiError::Forbidden("creating accounts is turned off"));
    }
    let username = normalize_username(username)?;
    check_new_password(password)?;
    let hash = hash_password(password).await?;
    let user: User = database::create_password_user(&state.pool, &username, &hash)
        .await?
        .ok_or(ApiError::Conflict("this username is taken"))?;
    tracing::info!(user_id = %user.id, "created an account with a password");
    Ok(start_session(state, user.id).await?)
}

/// Checks the current password, if the account has one.
pub(super) async fn check_current_password(
    user: &User,
    current_password: Option<&str>,
) -> Result<(), ApiError> {
    if let Some(hash) = &user.password_hash {
        let current =
            current_password.ok_or(ApiError::Forbidden("the current password is missing"))?;
        if !verify_password(current, Some(hash)).await? {
            return Err(ApiError::Forbidden("the current password is wrong"));
        }
    }
    Ok(())
}

/// Sets or changes the username of the signed-in account. Needs the current
/// password if the account has one, since the username is half of signing in.
pub(crate) async fn change_username(
    state: &AppState,
    user: &User,
    username: &str,
    current_password: Option<&str>,
) -> Result<(), ApiError> {
    require_enabled(state)?;
    if username_locked(state, user) {
        return Err(ApiError::Forbidden(
            "the username comes from the OpenID Connect provider",
        ));
    }
    let username = normalize_username(username)?;
    check_current_password(user, current_password).await?;
    if !database::set_username(&state.pool, user.id, &username).await? {
        return Err(ApiError::Conflict("this username is taken"));
    }
    tracing::info!(user_id = %user.id, "changed the username");
    Ok(())
}

/// Sets or changes the password of the signed-in account, and ends its other
/// sessions. Needs a username, and the current password if the account has one.
pub(crate) async fn change_password(
    state: &AppState,
    user: &User,
    current_session: Uuid,
    current_password: Option<&str>,
    new_password: &str,
) -> Result<(), ApiError> {
    require_enabled(state)?;
    if user.username.is_none() {
        return Err(if username_locked(state, user) {
            ApiError::Conflict("the OpenID Connect provider gave no username")
        } else {
            ApiError::BadRequest("choose a username first")
        });
    }
    check_current_password(user, current_password).await?;
    check_new_password(new_password)?;
    let hash = hash_password(new_password).await?;
    database::set_password(&state.pool, user.id, &hash).await?;
    database::delete_other_sessions(&state.pool, user.id, current_session).await?;
    tracing::info!(user_id = %user.id, "changed the password");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_only_the_right_password() {
        let hash = hash("correct horse").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(!hash.contains("correct horse"));
        assert!(verify("correct horse", &hash));
        assert!(!verify("wrong horse", &hash));
    }

    #[test]
    fn salts_each_hash() {
        assert_ne!(hash("same").unwrap(), hash("same").unwrap());
    }

    #[test]
    fn refuses_malformed_hashes() {
        assert!(!verify("anything", "not a hash"));
    }

    #[test]
    fn lowercases_usernames() {
        assert_eq!(normalize_username("  Alice ").unwrap(), "alice");
        assert!(normalize_username("").is_err());
        assert!(normalize_username("a b").is_err());
        assert!(normalize_username(&"a".repeat(65)).is_err());
    }

    #[test]
    fn refuses_short_passwords() {
        assert!(check_new_password("short").is_err());
        assert!(check_new_password("long enough").is_ok());
        assert!(check_new_password(&"a".repeat(MAX_PASSWORD_BYTES + 1)).is_err());
    }
}
