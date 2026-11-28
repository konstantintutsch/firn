use anyhow::Result;
use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use super::Pool;
use crate::database::schema::sessions;

/// Returns the session's ID. Also removes expired sessions of all accounts, so
/// that they do not pile up.
pub async fn create_session(
    pool: &Pool,
    user_id: i64,
    token_hash: &[u8],
    expires_at: DateTime<Utc>,
) -> Result<Uuid> {
    let mut connection = pool.get().await?;
    diesel::delete(sessions::table.filter(sessions::expires_at.le(diesel::dsl::now)))
        .execute(&mut connection)
        .await?;
    let id = Uuid::new_v4();
    diesel::insert_into(sessions::table)
        .values((
            sessions::id.eq(id),
            sessions::token_hash.eq(token_hash),
            sessions::user_id.eq(user_id),
            sessions::expires_at.eq(expires_at),
        ))
        .execute(&mut connection)
        .await?;
    Ok(id)
}

/// The ID and the account of the session with this refresh token, if it has
/// not expired. Sessions go with their account.
pub async fn session_by_token(pool: &Pool, token_hash: &[u8]) -> Result<Option<(Uuid, i64)>> {
    Ok(sessions::table
        .filter(sessions::token_hash.eq(token_hash))
        .filter(sessions::expires_at.gt(diesel::dsl::now))
        .select((sessions::id, sessions::user_id))
        .first(&mut pool.get().await?)
        .await
        .optional()?)
}

/// Also removes expired sessions of all accounts.
pub async fn delete_session(pool: &Pool, token_hash: &[u8]) -> Result<()> {
    diesel::delete(
        sessions::table.filter(
            sessions::token_hash
                .eq(token_hash)
                .or(sessions::expires_at.le(diesel::dsl::now)),
        ),
    )
    .execute(&mut pool.get().await?)
    .await?;
    Ok(())
}

/// Ends all sessions of the account except the one with `keep_id`, after its
/// password changed.
pub async fn delete_other_sessions(pool: &Pool, user_id: i64, keep_id: Uuid) -> Result<()> {
    diesel::delete(
        sessions::table
            .filter(sessions::user_id.eq(user_id))
            .filter(sessions::id.ne(keep_id)),
    )
    .execute(&mut pool.get().await?)
    .await?;
    Ok(())
}
