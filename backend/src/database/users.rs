use anyhow::Result;
use diesel::prelude::*;
use diesel::result::{DatabaseErrorKind, Error as DieselError};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use serde_json::Value;

use uuid::Uuid;

use super::Pool;
use crate::database::schema::{activities, users};
use crate::models::User;

/// Finds or creates the account of an OpenID Connect identity. The first account
/// claims the activities that were saved before accounts existed.
///
/// The account takes the provider's `username`, which must already be
/// lowercase. If another account has it, the unique rule on usernames fails
/// the sign-in. The identity is only ever linked
/// by issuer and subject, never by username, so that a provider cannot sign in
/// to an account with a password that happens to have the same name.
pub async fn sign_in_user(
    pool: &Pool,
    issuer: &str,
    subject: &str,
    email: Option<&str>,
    name: Option<&str>,
    username: Option<&str>,
) -> Result<(User, bool)> {
    let mut connection = pool.get().await?;
    let result = connection
        .transaction::<_, DieselError, _>(async |connection| {
            lock_users(&mut *connection).await?;
            let existing: Option<User> = users::table
                .filter(users::oidc_issuer.eq(issuer))
                .filter(users::oidc_subject.eq(subject))
                .select(User::as_select())
                .first(&mut *connection)
                .await
                .optional()?;
            if let Some(user) = existing {
                // Keeps the old username if the provider has none, since a password needs one.
                let user = diesel::update(users::table.find(user.id))
                    .set((
                        users::email.eq(email),
                        users::name.eq(name),
                        users::username.eq(username.or(user.username.as_deref())),
                    ))
                    .returning(User::as_returning())
                    .get_result(&mut *connection)
                    .await?;
                return Ok((user, false));
            }
            let is_first = is_first_account(&mut *connection).await?;
            let user = diesel::insert_into(users::table)
                .values((
                    users::oidc_issuer.eq(issuer),
                    users::oidc_subject.eq(subject),
                    users::email.eq(email),
                    users::name.eq(name),
                    users::username.eq(username),
                ))
                .returning(User::as_returning())
                .get_result(&mut *connection)
                .await?;
            if is_first {
                claim_activities(&mut *connection, user.id).await?;
            }
            Ok((user, is_first))
        })
        .await?;
    Ok(result)
}

/// Creates an account that signs in with a password. `None` if the username is
/// taken. The first account claims the activities that were saved before
/// accounts existed.
pub async fn create_password_user(
    pool: &Pool,
    username: &str,
    password_hash: &str,
) -> Result<Option<User>> {
    let mut connection = pool.get().await?;
    let result = connection
        .transaction::<_, DieselError, _>(async |connection| {
            lock_users(&mut *connection).await?;
            let is_first = is_first_account(&mut *connection).await?;
            let user = diesel::insert_into(users::table)
                .values((
                    users::username.eq(username),
                    users::password_hash.eq(password_hash),
                ))
                .returning(User::as_returning())
                .get_result(&mut *connection)
                .await?;
            if is_first {
                claim_activities(&mut *connection, user.id).await?;
            }
            Ok(user)
        })
        .await;
    match result {
        Ok(user) => Ok(Some(user)),
        Err(DieselError::DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Serializes the creation of accounts, so that only one account can be first.
async fn lock_users(connection: &mut AsyncPgConnection) -> QueryResult<()> {
    diesel::sql_query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(connection)
        .await?;
    Ok(())
}

async fn is_first_account(connection: &mut AsyncPgConnection) -> QueryResult<bool> {
    Ok(users::table.count().get_result::<i64>(connection).await? == 0)
}

async fn claim_activities(connection: &mut AsyncPgConnection, user_id: Uuid) -> QueryResult<()> {
    diesel::update(activities::table.filter(activities::user_id.is_null()))
        .set(activities::user_id.eq(user_id))
        .execute(connection)
        .await?;
    Ok(())
}

pub async fn user_by_id(pool: &Pool, user_id: Uuid) -> Result<Option<User>> {
    Ok(users::table
        .find(user_id)
        .select(User::as_select())
        .first(&mut pool.get().await?)
        .await
        .optional()?)
}

/// The account with this username, which must already be lowercase.
pub async fn user_by_username(pool: &Pool, username: &str) -> Result<Option<User>> {
    Ok(users::table
        .filter(users::username.eq(username))
        .select(User::as_select())
        .first(&mut pool.get().await?)
        .await
        .optional()?)
}

/// Saves a new username, which must already be lowercase. False if it is taken.
pub async fn set_username(pool: &Pool, user_id: Uuid, username: &str) -> Result<bool> {
    let result = diesel::update(users::table.find(user_id))
        .set(users::username.eq(username))
        .execute(&mut pool.get().await?)
        .await;
    match result {
        Ok(_) => Ok(true),
        Err(DieselError::DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Saves a new password hash. The account must have a username, which the
/// database checks.
pub async fn set_password(pool: &Pool, user_id: Uuid, password_hash: &str) -> Result<()> {
    diesel::update(users::table.find(user_id))
        .set(users::password_hash.eq(password_hash))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}

/// Removes the password and the TOTP secret, and keeps the username. Only for
/// accounts that sign in through OpenID Connect, which the database checks.
pub async fn remove_password(pool: &Pool, user_id: Uuid) -> Result<()> {
    diesel::update(users::table.find(user_id))
        .set((users::password_hash.eq(None::<String>), no_totp()))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}

/// Saves a new encrypted TOTP secret that signing in does not need yet.
/// False if signing in already needs codes, whose secret must stay. The
/// account must have a password, which the database checks.
pub async fn set_new_totp(
    pool: &Pool,
    user_id: Uuid,
    ciphertext: &[u8],
    nonce: &[u8],
) -> Result<bool> {
    let updated = diesel::update(users::table.find(user_id).filter(users::totp.eq(false)))
        .set((
            users::totp_secret_ciphertext.eq(ciphertext),
            users::totp_secret_nonce.eq(nonce),
        ))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(updated == 1)
}

/// Makes signing in need codes from the new TOTP secret, with the time step
/// of the code that confirmed it as used. False if the secret is no longer
/// `ciphertext`, because another setup replaced it, or codes are needed already.
pub async fn confirm_totp(
    pool: &Pool,
    user_id: Uuid,
    ciphertext: &[u8],
    confirmed_step: i64,
) -> Result<bool> {
    let updated = diesel::update(
        users::table
            .find(user_id)
            .filter(users::totp.eq(false))
            .filter(users::totp_secret_ciphertext.eq(ciphertext)),
    )
    .set((
        users::totp.eq(true),
        users::totp_last_step.eq(confirmed_step),
    ))
    .execute(&mut pool.get().await?)
    .await?;
    Ok(updated == 1)
}

/// Removes the TOTP secret, so that signing in needs no code.
pub async fn remove_totp(pool: &Pool, user_id: Uuid) -> Result<()> {
    diesel::update(users::table.find(user_id))
        .set(no_totp())
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}

/// The values of an account without TOTP.
#[allow(clippy::type_complexity)]
fn no_totp() -> (
    diesel::dsl::Eq<users::totp_secret_ciphertext, Option<Vec<u8>>>,
    diesel::dsl::Eq<users::totp_secret_nonce, Option<Vec<u8>>>,
    diesel::dsl::Eq<users::totp, bool>,
    diesel::dsl::Eq<users::totp_last_step, Option<i64>>,
) {
    (
        users::totp_secret_ciphertext.eq(None),
        users::totp_secret_nonce.eq(None),
        users::totp.eq(false),
        users::totp_last_step.eq(None),
    )
}

/// Marks a TOTP time step as used. False if it or a later one was used before,
/// so that a code cannot sign in twice, even from two requests at once.
pub async fn use_totp_step(pool: &Pool, user_id: Uuid, step: i64) -> Result<bool> {
    let updated = diesel::update(
        users::table.find(user_id).filter(
            users::totp_last_step
                .is_null()
                .or(users::totp_last_step.lt(step)),
        ),
    )
    .set(users::totp_last_step.eq(step))
    .execute(&mut pool.get().await?)
    .await?;
    Ok(updated == 1)
}

/// The status of the account's last finished sync.
pub async fn last_sync(pool: &Pool, user_id: Uuid) -> Result<Option<Value>> {
    Ok(users::table
        .find(user_id)
        .select(users::last_sync)
        .first(&mut pool.get().await?)
        .await?)
}

pub async fn save_last_sync(pool: &Pool, user_id: Uuid, status: &Value) -> Result<()> {
    diesel::update(users::table.find(user_id))
        .set(users::last_sync.eq(status))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}

/// Deletes an account. Its activities, health data and sessions go with it.
pub async fn delete_user(pool: &Pool, user_id: Uuid) -> Result<()> {
    diesel::delete(users::table.find(user_id))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}

/// The accounts that have a Garmin key, for the automatic sync.
pub async fn users_with_keys(pool: &Pool) -> Result<Vec<User>> {
    Ok(users::table
        .filter(users::garmin_api_key.is_not_null())
        .select(User::as_select())
        .load(&mut pool.get().await?)
        .await?)
}

pub async fn set_garmin_key(pool: &Pool, user_id: Uuid, sealed: Option<&[u8]>) -> Result<()> {
    diesel::update(users::table.find(user_id))
        .set(users::garmin_api_key.eq(sealed))
        .execute(&mut pool.get().await?)
        .await?;
    Ok(())
}
