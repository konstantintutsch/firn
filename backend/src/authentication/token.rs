//! Short-lived access tokens: JWTs signed with a key derived from APP_SECRET, so
//! that checking one needs no database. Only the refresh token of a session is
//! looked up, to get a new access token.

use chrono::Utc;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// How long an access token is valid. Signing out or changing the password
/// ends sessions, but their access tokens keep working until then.
pub const ACCESS_SECONDS: i64 = 15 * 60;

#[derive(Serialize, Deserialize)]
struct Claims {
    /// The account's ID.
    sub: String,
    /// The session's ID.
    sid: Uuid,
    iat: i64,
    exp: i64,
}

/// Who an access token was given to.
pub struct AccessClaims {
    pub user_id: Uuid,
    pub session_id: Uuid,
}

#[derive(Clone)]
pub struct AccessKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl AccessKeys {
    /// Changing the secret makes all access tokens invalid.
    pub fn new(secret: &str) -> Self {
        // Not the key that encrypts Garmin keys, which is the plain hash of the secret.
        let key = Sha256::new()
            .chain_update(b"firn access tokens\0")
            .chain_update(secret.as_bytes())
            .finalize();
        let mut validation = Validation::new(Algorithm::HS256);
        // Firn checks its own tokens, so clocks cannot drift apart.
        validation.leeway = 0;
        validation.set_required_spec_claims(&["exp", "sub"]);
        Self {
            encoding: EncodingKey::from_secret(&key).expect("the key is not empty"),
            decoding: DecodingKey::from_secret(&key).expect("the key is not empty"),
            validation,
        }
    }

    pub fn issue(&self, user_id: Uuid, session_id: Uuid) -> anyhow::Result<String> {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: user_id.to_string(),
            sid: session_id,
            iat: now,
            exp: now + ACCESS_SECONDS,
        };
        Ok(jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &self.encoding,
        )?)
    }

    /// `None` if the token is malformed, signed with another key or expired.
    pub fn verify(&self, token: &str) -> Option<AccessClaims> {
        let claims = jsonwebtoken::decode::<Claims>(token, &self.decoding, &self.validation)
            .ok()?
            .claims;
        Some(AccessClaims {
            user_id: claims.sub.parse().ok()?,
            session_id: claims.sid,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "a secret that is long enough for tests";

    #[test]
    fn verifies_its_own_tokens() {
        let keys = AccessKeys::new(SECRET);
        let user_id = Uuid::new_v4();
        let session_id = Uuid::new_v4();
        let claims = keys
            .verify(&keys.issue(user_id, session_id).unwrap())
            .unwrap();
        assert_eq!(claims.user_id, user_id);
        assert_eq!(claims.session_id, session_id);
    }

    #[test]
    fn refuses_tokens_of_another_secret() {
        let token = AccessKeys::new(SECRET)
            .issue(Uuid::new_v4(), Uuid::new_v4())
            .unwrap();
        let other = AccessKeys::new("another secret that is long enough");
        assert!(other.verify(&token).is_none());
    }

    #[test]
    fn refuses_expired_and_malformed_tokens() {
        let keys = AccessKeys::new(SECRET);
        let expired = Claims {
            sub: "7".to_owned(),
            sid: Uuid::new_v4(),
            iat: 0,
            exp: Utc::now().timestamp() - 1,
        };
        let token =
            jsonwebtoken::encode(&Header::new(Algorithm::HS256), &expired, &keys.encoding).unwrap();
        assert!(keys.verify(&token).is_none());
        assert!(keys.verify("not.a.token").is_none());
    }
}
