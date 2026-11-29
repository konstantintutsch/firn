use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderValue;
use reqwest::Client;
use serde::Deserialize;
use tokio::sync::OnceCell;

use crate::secret::SecretBox;

use super::password::PasswordSettings;
use super::token::AccessKeys;
use super::totp::PendingCode;

/// How long a person has to sign in at the provider.
pub(super) const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);
/// Sign-ins that can be under way at once, so that repeated calls cannot fill the memory.
pub(super) const MAX_PENDING_LOGINS: usize = 1000;
pub(super) const TIMEOUT: Duration = Duration::from_secs(30);

pub struct OidcSettings {
    /// Like `https://auth.example.com/application/o/firn/`.
    pub issuer: String,
    pub client_id: String,
    /// `None` for a public client, which only proves itself with PKCE.
    pub client_secret: Option<String>,
    /// Certificates to trust besides the system's, for a provider with its own CA.
    pub extra_roots: Vec<reqwest::Certificate>,
}

#[derive(Deserialize)]
pub(super) struct Discovery {
    pub(super) issuer: String,
    pub(super) authorization_endpoint: String,
    pub(super) token_endpoint: String,
    pub(super) userinfo_endpoint: Option<String>,
}

pub(super) struct PendingLogin {
    pub(super) nonce: String,
    pub(super) verifier: String,
    pub(super) started: Instant,
}

pub struct Auth {
    /// The address of the app, like `https://firn.example.com`.
    pub(super) public_url: String,
    pub(super) oidc: Option<OidcSettings>,
    pub(crate) password: PasswordSettings,
    pub(super) http: Client,
    pub(super) discovery: OnceCell<Discovery>,
    pub(super) pending: Mutex<HashMap<String, PendingLogin>>,
    /// Sign-ins with a right password that wait for a code, by their token.
    pub(super) pending_codes: Mutex<HashMap<String, PendingCode>>,
    pub secret_box: SecretBox,
    pub(crate) access_keys: AccessKeys,
}

impl Auth {
    pub fn new(
        public_url: String,
        oidc: Option<OidcSettings>,
        password: PasswordSettings,
        secret_box: SecretBox,
        access_keys: AccessKeys,
    ) -> Self {
        let roots = oidc
            .as_ref()
            .map(|oidc| oidc.extra_roots.clone())
            .unwrap_or_default();
        let http = Client::builder()
            .user_agent(concat!("firn/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT)
            .tls_certs_merge(roots)
            .build()
            .expect("default TLS backend is available");
        Self {
            public_url,
            oidc,
            password,
            http,
            discovery: OnceCell::new(),
            pending: Mutex::default(),
            pending_codes: Mutex::default(),
            secret_box,
            access_keys,
        }
    }

    pub(crate) fn has_oidc(&self) -> bool {
        self.oidc.is_some()
    }

    pub(super) fn redirect_url(&self) -> String {
        format!(
            "{}/api/auth/callback",
            self.public_url.trim_end_matches('/')
        )
    }

    /// Browsers drop secure cookies on plain HTTP, which localhost may use.
    fn secure_cookies(&self) -> bool {
        self.public_url.starts_with("https://")
    }

    pub(super) async fn discovery(&self, oidc: &OidcSettings) -> anyhow::Result<&Discovery> {
        self.discovery
            .get_or_try_init(async || {
                let issuer = oidc.issuer.trim_end_matches('/');
                let discovery: Discovery = self
                    .http
                    .get(format!("{issuer}/.well-known/openid-configuration"))
                    .send()
                    .await?
                    .error_for_status()?
                    .json()
                    .await?;
                if discovery.issuer.trim_end_matches('/') != issuer {
                    anyhow::bail!("the provider names another issuer: {}", discovery.issuer);
                }
                Ok(discovery)
            })
            .await
    }

    pub(crate) fn cookie(&self, name: &str, value: &str, max_age: i64, path: &str) -> HeaderValue {
        let secure = if self.secure_cookies() {
            "; Secure"
        } else {
            ""
        };
        HeaderValue::from_str(&format!(
            "{name}={value}; Max-Age={max_age}; Path={path}; HttpOnly; SameSite=Lax{secure}"
        ))
        .expect("cookie values are URL-safe")
    }
}
