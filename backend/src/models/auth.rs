use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    /// Set by the provider if the person did not sign in.
    pub error: Option<String>,
}

/// How people can sign in to this Firn.
#[derive(Serialize, ToSchema)]
pub struct AuthMethods {
    /// Through the OpenID Connect provider, at `/api/auth/login`.
    pub oidc: bool,
    /// With a username and a password.
    pub password: bool,
    /// Whether new accounts with a password can be created.
    pub signup: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct PasswordCredentials {
    /// Case does not matter.
    pub username: String,
    pub password: String,
}

/// A new access token, which is in a cookie.
#[derive(Serialize, ToSchema)]
pub struct AccessToken {
    /// Seconds until it expires.
    pub expires_in: i64,
}

/// The second step of signing in with a password, for accounts with
/// two-factor authentication.
#[derive(Deserialize, ToSchema)]
pub struct TotpCode {
    /// The code that the authenticator app shows now.
    pub code: String,
}
