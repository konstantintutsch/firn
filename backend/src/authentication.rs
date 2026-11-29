//! Sign-in through OpenID Connect, with the authorization code flow and PKCE,
//! or with a username and a password, optionally with a code from an
//! authenticator app.
//!
//! The ID token comes straight from the provider's token endpoint over TLS, which
//! OpenID Connect Core 3.1.3.7 accepts in place of checking its signature.
mod limit;
mod login;
mod oidc;
mod password;
mod session;
mod token;
mod totp;

pub use limit::limited;
pub(crate) use login::{LOGIN_COOKIE, begin_login, finish_login};
pub use oidc::{Auth, OidcSettings};
pub use password::PasswordSettings;
pub(crate) use password::{
    PasswordLogin, change_password, change_username, password_login, password_signup,
    username_locked,
};
pub use session::{ACCESS_COOKIE, CurrentUser, REFRESH_COOKIE};
pub(crate) use session::{NewSession, cookie, redirect, refresh_session};
pub use token::{ACCESS_SECONDS, AccessKeys};
pub use totp::TOTP_COOKIE;
pub(crate) use totp::{CODE_TIMEOUT, code_login, disable_totp, enable_totp, totp_setup};
