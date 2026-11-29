use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use uuid::Uuid;

use crate::database::schema::users;

#[derive(Debug, Clone, Queryable, Selectable)]
#[diesel(table_name = users)]
pub struct User {
    pub id: Uuid,
    pub email: Option<String>,
    pub name: Option<String>,
    pub garmin_api_key: Option<Vec<u8>>,
    /// Set if the account signs in through OpenID Connect.
    pub oidc_subject: Option<String>,
    pub username: Option<String>,
    /// An Argon2id hash. Set if the account signs in with a password.
    pub password_hash: Option<String>,
    /// The TOTP secret, encrypted.
    pub totp_secret_ciphertext: Option<Vec<u8>>,
    pub totp_secret_nonce: Option<Vec<u8>>,
    /// Whether signing in with the password also needs a code. False while the
    /// secret is only being added to an app.
    pub totp: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Me {
    pub id: Uuid,
    pub name: Option<String>,
    pub email: Option<String>,
    /// The name to sign in with a password.
    pub username: Option<String>,
    /// False if the username comes from the OpenID Connect provider.
    pub can_change_username: bool,
    /// Whether a Garmin Personal API key is saved. The key itself is never returned.
    pub has_garmin_key: bool,
    /// Whether the account can sign in with a password.
    pub has_password: bool,
    /// Whether the account can sign in through OpenID Connect.
    pub has_oidc: bool,
    /// Whether signing in with the password also needs a code from an authenticator app.
    pub has_totp: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct GarminKey {
    /// Created at https://connect.garmin.com/app/settings/personalApiToken
    pub api_key: String,
}

#[derive(Deserialize, ToSchema)]
pub struct SetUsername {
    /// Case does not matter.
    pub username: String,
    /// Required if the account already has a password.
    pub current_password: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct SetPassword {
    /// Required if the account already has a password.
    pub current_password: Option<String>,
    pub new_password: String,
}

/// A new TOTP secret, to add to an authenticator app. Signing in only needs
/// codes from it once a code is confirmed.
#[derive(Serialize, ToSchema)]
pub struct TotpSetup {
    /// The secret in Base32, to type into the app.
    pub secret: String,
    /// The `otpauth://` URL with the secret, which the QR code holds.
    pub url: String,
    /// A PNG of the QR code, in Base64.
    pub qr_png: String,
}

#[derive(Deserialize, ToSchema)]
pub struct EnableTotp {
    /// The code that the app shows now for the secret from
    /// `POST /api/me/totp/setup`, which proves that it has the secret.
    pub code: String,
    pub current_password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct DisableTotp {
    pub current_password: String,
}
