mod common;

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, Response, StatusCode};
use firn::authentication::PasswordSettings;
use firn::database::{self, Pool};
use firn::endpoints::router;
use firn::state::AppState;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn send(state: &AppState, mut request: Request<Body>) -> Response<Body> {
    // The address of the connection, which the limit on sign-ins asks for.
    let address = SocketAddr::from(([127, 0, 0, 1], 0));
    request.extensions_mut().insert(ConnectInfo(address));
    router(state.clone()).oneshot(request).await.unwrap()
}

async fn json_body(response: Response<Body>) -> Value {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn app_with(pool: Pool, password: PasswordSettings) -> AppState {
    common::state_with_auth(pool, "http://unused", None, None, password).await
}

async fn app() -> AppState {
    app_with(common::test_pool().await, PasswordSettings::default()).await
}

fn post(uri: &str, body: Value) -> Request<Body> {
    Request::post(uri)
        .header("x-requested-with", "firn")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn signup(username: &str, password: &str) -> Request<Body> {
    post(
        "/api/auth/password/signup",
        json!({"username": username, "password": password}),
    )
}

fn login(username: &str, password: &str) -> Request<Body> {
    post(
        "/api/auth/password/login",
        json!({"username": username, "password": password}),
    )
}

/// The `Cookie` header with the access and refresh tokens that a response
/// sets, besides the end of a sign-in that waited for a code.
fn session_cookie(response: &Response<Body>) -> String {
    let cookies: Vec<&str> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|value| value.to_str().unwrap())
        .filter(|cookie| !cookie.starts_with("firn_totp="))
        .collect();
    assert_eq!(cookies.len(), 2);
    assert!(cookies[0].starts_with("firn_access=") && cookies[0].contains("Path=/;"));
    assert!(cookies[1].starts_with("firn_refresh=") && cookies[1].contains("Path=/api/auth;"));
    for cookie in &cookies {
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("Secure"));
    }
    cookies
        .iter()
        .map(|cookie| cookie.split(';').next().unwrap())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Asks for a new access token with the refresh token in `cookie`.
async fn refresh(state: &AppState, cookie: &str) -> StatusCode {
    let request = Request::post("/api/auth/refresh")
        .header("cookie", cookie)
        .header("x-requested-with", "firn")
        .body(Body::empty())
        .unwrap();
    send(state, request).await.status()
}

async fn me(state: &AppState, cookie: &str) -> Response<Body> {
    send(
        state,
        Request::get("/api/me")
            .header("cookie", cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

fn put_password(cookie: &str, body: Value) -> Request<Body> {
    put("/api/me/password", cookie, body)
}

fn put_username(cookie: &str, body: Value) -> Request<Body> {
    put("/api/me/username", cookie, body)
}

fn put(uri: &str, cookie: &str, body: Value) -> Request<Body> {
    Request::put(uri)
        .header("cookie", cookie)
        .header("x-requested-with", "firn")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn signs_up_and_in_with_a_password() {
    let state = app().await;
    let response = send(&state, signup("Alice", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let me_body = json_body(me(&state, &session_cookie(&response)).await).await;
    assert_eq!(me_body["username"], "alice");
    assert_eq!(me_body["has_password"], true);
    assert_eq!(me_body["has_oidc"], false);

    let response = send(&state, login("ALICE", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = session_cookie(&response);
    assert_eq!(me(&state, &cookie).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn stores_only_a_hash() {
    let state = app().await;
    send(&state, signup("alice", "a long password")).await;
    let user = database::user_by_username(state.pool(), "alice")
        .await
        .unwrap()
        .unwrap();
    let hash = user.password_hash.unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains("a long password"));
}

#[tokio::test]
async fn refuses_wrong_passwords_and_unknown_names_alike() {
    let state = app().await;
    send(&state, signup("alice", "a long password")).await;

    let wrong = send(&state, login("alice", "another password")).await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert!(!wrong.headers().contains_key("set-cookie"));
    let unknown = send(&state, login("bob", "a long password")).await;
    assert_eq!(unknown.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_body(wrong).await, json_body(unknown).await);
}

#[tokio::test]
async fn usernames_are_unique_regardless_of_case() {
    let state = app().await;
    send(&state, signup("alice", "a long password")).await;
    let response = send(&state, signup("Alice", "another password")).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn refuses_short_passwords_and_odd_usernames() {
    let state = app().await;
    let short = send(&state, signup("alice", "short")).await;
    assert_eq!(short.status(), StatusCode::BAD_REQUEST);
    let spaces = send(&state, signup("al ice", "a long password")).await;
    assert_eq!(spaces.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sign_ins_need_the_header_that_other_websites_cannot_send() {
    let state = app().await;
    for uri in ["/api/auth/password/login", "/api/auth/password/signup"] {
        let request = Request::post(uri)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"username": "alice", "password": "a long password"}).to_string(),
            ))
            .unwrap();
        assert_eq!(send(&state, request).await.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn tells_the_sign_in_screen_what_is_turned_on() {
    let pool = common::test_pool().await;
    let methods = async |password| {
        let state = app_with(pool.clone(), password).await;
        let request = Request::get("/api/auth/methods")
            .body(Body::empty())
            .unwrap();
        json_body(send(&state, request).await).await
    };
    assert_eq!(
        methods(PasswordSettings::default()).await,
        json!({"oidc": false, "password": true, "signup": true})
    );
    let no_signup = PasswordSettings {
        enabled: true,
        signup: false,
    };
    assert_eq!(
        methods(no_signup).await,
        json!({"oidc": false, "password": true, "signup": false})
    );
    let off = PasswordSettings {
        enabled: false,
        signup: true,
    };
    assert_eq!(
        methods(off).await,
        json!({"oidc": false, "password": false, "signup": false})
    );
}

#[tokio::test]
async fn closed_sign_up_still_lets_accounts_sign_in() {
    let pool = common::test_pool().await;
    let open = app_with(pool.clone(), PasswordSettings::default()).await;
    send(&open, signup("alice", "a long password")).await;

    let closed = app_with(
        pool,
        PasswordSettings {
            enabled: true,
            signup: false,
        },
    )
    .await;
    let response = send(&closed, signup("bob", "a long password")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(&closed, login("alice", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn turned_off_passwords_sign_nobody_in() {
    let pool = common::test_pool().await;
    let open = app_with(pool.clone(), PasswordSettings::default()).await;
    send(&open, signup("alice", "a long password")).await;

    let off = app_with(
        pool,
        PasswordSettings {
            enabled: false,
            signup: true,
        },
    )
    .await;
    let response = send(&off, login("alice", "a long password")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = send(&off, signup("bob", "a long password")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_oidc_account_can_add_a_password() {
    let state = app().await;
    let cookie = common::cookie(state.pool()).await;

    let without_name = put_password(&cookie, json!({"new_password": "a long password"}));
    assert_eq!(
        send(&state, without_name).await.status(),
        StatusCode::BAD_REQUEST
    );
    let request = put_username(&cookie, json!({"username": "Tester"}));
    assert_eq!(send(&state, request).await.status(), StatusCode::NO_CONTENT);
    let request = put_password(&cookie, json!({"new_password": "a long password"}));
    assert_eq!(send(&state, request).await.status(), StatusCode::NO_CONTENT);

    let me_body = json_body(me(&state, &cookie).await).await;
    assert_eq!(me_body["username"], "tester");
    assert_eq!(me_body["has_password"], true);
    assert_eq!(me_body["has_oidc"], true);
    let response = send(&state, login("tester", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let password_session = session_cookie(&response);
    let me_body = json_body(me(&state, &password_session).await).await;
    assert_eq!(me_body["id"], common::user(state.pool()).await.to_string());
}

#[tokio::test]
async fn changing_the_password_needs_the_current_one_and_ends_other_sessions() {
    let state = app().await;
    let response = send(&state, signup("alice", "a long password")).await;
    let cookie = session_cookie(&response);
    let other = session_cookie(&send(&state, login("alice", "a long password")).await);

    let wrong = put_password(
        &cookie,
        json!({"current_password": "a wrong password", "new_password": "a new password"}),
    );
    assert_eq!(send(&state, wrong).await.status(), StatusCode::FORBIDDEN);
    let missing = put_password(&cookie, json!({"new_password": "a new password"}));
    assert_eq!(send(&state, missing).await.status(), StatusCode::FORBIDDEN);

    let right = put_password(
        &cookie,
        json!({"current_password": "a long password", "new_password": "a new password"}),
    );
    assert_eq!(send(&state, right).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(refresh(&state, &cookie).await, StatusCode::OK);
    assert_eq!(refresh(&state, &other).await, StatusCode::UNAUTHORIZED);

    let old = send(&state, login("alice", "a long password")).await;
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    let new = send(&state, login("alice", "a new password")).await;
    assert_eq!(new.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn changing_the_username_needs_the_current_password() {
    let state = app().await;
    send(&state, signup("bob", "a long password")).await;
    let response = send(&state, signup("alice", "a long password")).await;
    let cookie = session_cookie(&response);

    let missing = put_username(&cookie, json!({"username": "alicia"}));
    assert_eq!(send(&state, missing).await.status(), StatusCode::FORBIDDEN);
    let wrong = put_username(
        &cookie,
        json!({"username": "alicia", "current_password": "a wrong password"}),
    );
    assert_eq!(send(&state, wrong).await.status(), StatusCode::FORBIDDEN);
    let taken = put_username(
        &cookie,
        json!({"username": "Bob", "current_password": "a long password"}),
    );
    assert_eq!(send(&state, taken).await.status(), StatusCode::CONFLICT);

    let right = put_username(
        &cookie,
        json!({"username": "Alicia", "current_password": "a long password"}),
    );
    assert_eq!(send(&state, right).await.status(), StatusCode::NO_CONTENT);
    let old = send(&state, login("alice", "a long password")).await;
    assert_eq!(old.status(), StatusCode::UNAUTHORIZED);
    let new = send(&state, login("alicia", "a long password")).await;
    assert_eq!(new.status(), StatusCode::NO_CONTENT);
    // The password and the sessions stay.
    assert_eq!(me(&state, &cookie).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn only_accounts_with_oidc_can_remove_their_password() {
    let state = app().await;
    let delete = |cookie: &str| {
        Request::delete("/api/me/password")
            .header("cookie", cookie)
            .header("x-requested-with", "firn")
            .body(Body::empty())
            .unwrap()
    };

    let response = send(&state, signup("alice", "a long password")).await;
    let password_only = session_cookie(&response);
    assert_eq!(
        send(&state, delete(&password_only)).await.status(),
        StatusCode::CONFLICT
    );

    let oidc = common::cookie(state.pool()).await;
    send(&state, put_username(&oidc, json!({"username": "tester"}))).await;
    let request = put_password(&oidc, json!({"new_password": "a long password"}));
    send(&state, request).await;
    assert_eq!(
        send(&state, delete(&oidc)).await.status(),
        StatusCode::NO_CONTENT
    );
    let me_body = json_body(me(&state, &oidc).await).await;
    assert_eq!(me_body["has_password"], false);
    assert_eq!(me_body["username"], "tester");
    let response = send(&state, login("tester", "a long password")).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_first_account_claims_activities_from_before_accounts() {
    let pool = common::test_pool().await;
    {
        use diesel_async::RunQueryDsl;
        diesel::sql_query(
            "INSERT INTO activities (garmin_id, name, activity_type, started_at, summary) \
             VALUES (7, 'Old run', 'running', now(), '{}')",
        )
        .execute(&mut pool.get().await.unwrap())
        .await
        .unwrap();
    }
    let create = async |username| {
        database::create_password_user(&pool, username, "$argon2id$made-up")
            .await
            .unwrap()
    };
    let first = create("first").await.unwrap();
    let second = create("second").await.unwrap();
    assert!(create("first").await.is_none());
    let owned = async |user_id| {
        let filter = firn::models::Filter {
            user_id,
            without_gps: true,
            ..Default::default()
        };
        database::activity_records(&pool, &filter)
            .await
            .unwrap()
            .len()
    };
    assert_eq!(owned(first.id).await, 1);
    assert_eq!(owned(second.id).await, 0);
}

/// Asks for a new TOTP secret for the signed-in account, and returns an app that has it.
async fn totp_setup(state: &AppState, cookie: &str) -> totp_rs::Totp {
    let request = Request::post("/api/me/totp/setup")
        .header("cookie", cookie)
        .header("x-requested-with", "firn")
        .body(Body::empty())
        .unwrap();
    let response = send(state, request).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(body["url"].as_str().unwrap().starts_with("otpauth://totp/"));
    assert!(!body["qr_png"].as_str().unwrap().is_empty());
    let secret = totp_rs::Secret::try_from_base32(body["secret"].as_str().unwrap()).unwrap();
    totp_rs::Builder::new().with_secret(secret).build().unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn code_at(app: &totp_rs::Totp, time: u64) -> String {
    app.generate(time).to_string()
}

/// A code that the app does not show around `time`.
fn wrong_code(app: &totp_rs::Totp, time: u64) -> String {
    let near = [time - 30, time, time + 30].map(|time| code_at(app, time));
    (0..)
        .map(|n| format!("{:06}", n * 7919 % 1_000_000))
        .find(|code| !near.contains(code))
        .unwrap()
}

fn put_totp(cookie: &str, code: &str, password: &str) -> Request<Body> {
    put(
        "/api/me/totp",
        cookie,
        json!({"code": code, "current_password": password}),
    )
}

fn delete_totp(cookie: &str, password: &str) -> Request<Body> {
    Request::delete("/api/me/totp")
        .header("cookie", cookie)
        .header("x-requested-with", "firn")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"current_password": password}).to_string(),
        ))
        .unwrap()
}

/// Turns on two-factor authentication with the code at `time`.
async fn enable_totp(state: &AppState, cookie: &str, time: u64) -> totp_rs::Totp {
    let app = totp_setup(state, cookie).await;
    let request = put_totp(cookie, &code_at(&app, time), "a long password");
    assert_eq!(send(state, request).await.status(), StatusCode::NO_CONTENT);
    app
}

/// The `Cookie` header for the sign-in that waits for a code.
fn code_cookie(response: &Response<Body>) -> String {
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let set_cookie = response.headers()["set-cookie"].to_str().unwrap();
    assert!(set_cookie.starts_with("firn_totp="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("Path=/api/auth"));
    set_cookie.split(';').next().unwrap().to_owned()
}

fn send_code(cookie: Option<&str>, code: &str) -> Request<Body> {
    let mut request = Request::post("/api/auth/password/code")
        .header("x-requested-with", "firn")
        .header("content-type", "application/json");
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    request
        .body(Body::from(json!({"code": code}).to_string()))
        .unwrap()
}

async fn signed_up_alice(state: &AppState) -> String {
    session_cookie(&send(state, signup("alice", "a long password")).await)
}

#[tokio::test]
async fn two_factor_sign_in_asks_for_the_code_in_a_second_step() {
    let state = app().await;
    let cookie = signed_up_alice(&state).await;
    let time = now();
    let app = enable_totp(&state, &cookie, time).await;
    assert_eq!(json_body(me(&state, &cookie).await).await["has_totp"], true);

    let response = send(&state, login("alice", "a long password")).await;
    let waiting = code_cookie(&response);
    // Waiting for the code is not a session.
    assert_eq!(
        me(&state, &waiting).await.status(),
        StatusCode::UNAUTHORIZED
    );
    // A wrong password still says nothing about the code.
    let wrong_password = send(&state, login("alice", "a wrong password")).await;
    assert_eq!(wrong_password.status(), StatusCode::UNAUTHORIZED);

    let wrong = send(&state, send_code(Some(&waiting), &wrong_code(&app, time))).await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json_body(wrong).await["error"], "the code is wrong");
    // The code that turned it on was used already.
    let used = send(&state, send_code(Some(&waiting), &code_at(&app, time))).await;
    assert_eq!(used.status(), StatusCode::UNAUTHORIZED);

    let next = code_at(&app, time + 30);
    let spaced = format!("{} {}", &next[..3], &next[3..]);
    let response = send(&state, send_code(Some(&waiting), &spaced)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cleared = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .any(|value| value.to_str().unwrap().starts_with("firn_totp=;"));
    assert!(cleared);
    assert_eq!(
        me(&state, &session_cookie(&response)).await.status(),
        StatusCode::OK
    );
    // The sign-in is finished, and the code is used.
    let again = send(&state, send_code(Some(&waiting), &next)).await;
    assert_eq!(
        json_body(again).await["error"],
        "the sign-in expired. Enter your password again"
    );
    let other = code_cookie(&send(&state, login("alice", "a long password")).await);
    let reused = send(&state, send_code(Some(&other), &next)).await;
    assert_eq!(json_body(reused).await["error"], "the code is wrong");
}

#[tokio::test]
async fn too_many_wrong_codes_need_the_password_again() {
    let state = app().await;
    let cookie = signed_up_alice(&state).await;
    let time = now();
    let app = enable_totp(&state, &cookie, time).await;
    let waiting = code_cookie(&send(&state, login("alice", "a long password")).await);
    for _ in 0..5 {
        let response = send(&state, send_code(Some(&waiting), &wrong_code(&app, time))).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let right = send(&state, send_code(Some(&waiting), &code_at(&app, time + 30))).await;
    assert_eq!(right.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        json_body(right).await["error"],
        "the sign-in expired. Enter your password again"
    );
    let without = send(&state, send_code(None, &code_at(&app, time + 30))).await;
    assert_eq!(without.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn keeps_the_secret_encrypted_and_needs_no_code_until_one_confirms_it() {
    let state = app().await;
    let cookie = signed_up_alice(&state).await;
    let alice = async || {
        database::user_by_username(state.pool(), "alice")
            .await
            .unwrap()
            .unwrap()
    };
    let without_setup = put_totp(&cookie, "123456", "a long password");
    assert_eq!(
        send(&state, without_setup).await.status(),
        StatusCode::CONFLICT
    );

    let first = totp_setup(&state, &cookie).await;
    let app = totp_setup(&state, &cookie).await;
    let user = alice().await;
    assert!(!user.totp);
    let pending = user.totp_secret_ciphertext.unwrap();
    let nonce = user.totp_secret_nonce.unwrap();
    // An unconfirmed secret does not need a code to sign in.
    let response = send(&state, login("alice", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(nonce.len(), 12);
    let plaintext = app.secret().as_bytes();
    assert!(
        !pending
            .windows(plaintext.len())
            .any(|window| window == plaintext)
    );
    let opened = common::secret_box().decrypt(&pending, &nonce).unwrap();
    assert_eq!(opened, plaintext);

    // The second setup replaced the first.
    let time = now();
    let stale = code_at(&first, time);
    if ![time - 30, time, time + 30]
        .map(|time| code_at(&app, time))
        .contains(&stale)
    {
        let request = put_totp(&cookie, &stale, "a long password");
        assert_eq!(
            send(&state, request).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let wrong_password = put_totp(&cookie, &code_at(&app, time), "a wrong password");
    assert_eq!(
        send(&state, wrong_password).await.status(),
        StatusCode::FORBIDDEN
    );
    let request = put_totp(&cookie, &code_at(&app, time), "a long password");
    assert_eq!(send(&state, request).await.status(), StatusCode::NO_CONTENT);
    let user = alice().await;
    assert!(user.totp);
    assert_eq!(user.totp_secret_ciphertext.unwrap(), pending);
    assert_eq!(user.totp_secret_nonce.unwrap(), nonce);

    // A confirmed secret stays until two-factor authentication is turned off.
    let request = Request::post("/api/me/totp/setup")
        .header("cookie", &cookie)
        .header("x-requested-with", "firn")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&state, request).await.status(), StatusCode::CONFLICT);
    assert_eq!(alice().await.totp_secret_ciphertext.unwrap(), pending);
}

#[tokio::test]
async fn turning_off_two_factor_authentication_needs_the_password() {
    let state = app().await;
    let cookie = signed_up_alice(&state).await;
    enable_totp(&state, &cookie, now()).await;

    let wrong = delete_totp(&cookie, "a wrong password");
    assert_eq!(send(&state, wrong).await.status(), StatusCode::FORBIDDEN);
    let right = delete_totp(&cookie, "a long password");
    assert_eq!(send(&state, right).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        json_body(me(&state, &cookie).await).await["has_totp"],
        false
    );
    let response = send(&state, login("alice", "a long password")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn two_factor_authentication_needs_and_goes_with_the_password() {
    let state = app().await;
    let oidc = common::cookie(state.pool()).await;
    let request = Request::post("/api/me/totp/setup")
        .header("cookie", &oidc)
        .header("x-requested-with", "firn")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&state, request).await.status(), StatusCode::CONFLICT);

    send(&state, put_username(&oidc, json!({"username": "tester"}))).await;
    let request = put_password(&oidc, json!({"new_password": "a long password"}));
    send(&state, request).await;
    enable_totp(&state, &oidc, now()).await;

    let remove = Request::delete("/api/me/password")
        .header("cookie", &oidc)
        .header("x-requested-with", "firn")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&state, remove).await.status(), StatusCode::NO_CONTENT);
    assert_eq!(json_body(me(&state, &oidc).await).await["has_totp"], false);
}
