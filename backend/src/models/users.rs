use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::database::schema::users;

#[derive(Debug, Clone, Queryable, Selectable)]
#[diesel(table_name = users)]
pub struct User {
    pub id: i64,
    pub email: Option<String>,
    pub name: Option<String>,
    pub garmin_api_key: Option<Vec<u8>>,
    /// Set if the account signs in through OpenID Connect.
    pub oidc_subject: Option<String>,
    pub username: Option<String>,
    /// An Argon2id hash. Set if the account signs in with a password.
    pub password_hash: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Me {
    pub id: i64,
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
