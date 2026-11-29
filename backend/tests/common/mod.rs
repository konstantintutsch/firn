#![allow(dead_code)]

use chrono::{Duration as Days, Utc};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use firn::authentication::{
    ACCESS_COOKIE, AccessKeys, Auth, OidcSettings, PasswordSettings, REFRESH_COOKIE,
};
use firn::database::{self, Pool};
use firn::files::FileStore;
use firn::garmin::GarminClient;
use firn::secret::{self, SecretBox};
use firn::state::{AppState, GarminSettings};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use wiremock::MockServer;
use zip::write::SimpleFileOptions;

/// The ID that tests give the activity with the Garmin ID `garmin_id`, so that
/// they can name it without looking it up.
pub fn uuid(garmin_id: i64) -> uuid::Uuid {
    uuid::Uuid::from_u128(garmin_id.unsigned_abs() as u128 | ((garmin_id < 0) as u128) << 100)
}

/// Saves an activity under `uuid(activity.id)`, for the test account.
pub async fn add_activity(pool: &Pool, activity: firn::garmin::Activity) -> uuid::Uuid {
    let id = uuid(activity.id);
    database::upsert_activities_with_ids(pool, user(pool).await, &[(&activity, Some(id))])
        .await
        .unwrap();
    id
}

/// The ID of the test account's activity with this Garmin ID, which a sync or an import chose.
pub async fn activity_id(pool: &Pool, garmin_id: i64) -> uuid::Uuid {
    let user_id = user(pool).await;
    database::ids_by_garmin_id(pool, user_id, &[garmin_id])
        .await
        .unwrap()[&garmin_id]
}

static NEXT_DATABASE: AtomicU32 = AtomicU32::new(0);

/// Creates a fresh, migrated database so that tests stay independent.
pub async fn test_pool() -> Pool {
    let admin_url = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL is required");
    // Not the process ID, which can repeat between containers: a failed `just test`
    // leaves its databases behind in a running test-db.
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let name = format!(
        "test_{started}_{}",
        NEXT_DATABASE.fetch_add(1, Ordering::Relaxed)
    );
    let mut admin = AsyncPgConnection::establish(&admin_url).await.unwrap();
    diesel::sql_query(format!("CREATE DATABASE {name}"))
        .execute(&mut admin)
        .await
        .unwrap();
    let (base, _) = admin_url.rsplit_once('/').unwrap();
    let pool = database::connect(&format!("{base}/{name}")).unwrap();
    database::migrate(&pool).await.unwrap();
    pool
}

/// A file store of its own for each test database, named after it.
pub async fn files(pool: &Pool) -> FileStore {
    #[derive(diesel::QueryableByName)]
    struct Name {
        #[diesel(sql_type = diesel::sql_types::Text)]
        name: String,
    }
    let Name { name } = diesel::sql_query("SELECT current_database() AS name")
        .get_result(&mut pool.get().await.unwrap())
        .await
        .unwrap();
    FileStore::new(std::env::temp_dir().join("firn-tests").join(name))
}

pub const API_KEY: &str = "test-key";
pub const SECRET: &str = "a secret that is long enough for tests";
pub const ISSUER: &str = "https://issuer.example";

pub fn secret_box() -> SecretBox {
    SecretBox::new(SECRET).unwrap()
}

pub fn access_keys() -> AccessKeys {
    AccessKeys::new(SECRET)
}

/// The account that tests act as, created on first use.
pub async fn user(pool: &Pool) -> Uuid {
    user_named(pool, "tester").await
}

pub async fn user_named(pool: &Pool, subject: &str) -> Uuid {
    let (user, _) = database::sign_in_user(pool, ISSUER, subject, None, Some(subject), None)
        .await
        .unwrap();
    user.id
}

/// A `Cookie` header with the access and refresh tokens of a new session of the account.
pub async fn cookie_for(pool: &Pool, user_id: Uuid) -> String {
    let refresh = secret::random_token();
    let session_id = database::create_session(
        pool,
        user_id,
        &secret::sha256(&refresh),
        Utc::now() + Days::days(1),
    )
    .await
    .unwrap();
    let access = access_keys().issue(user_id, session_id).unwrap();
    format!("{ACCESS_COOKIE}={access}; {REFRESH_COOKIE}={refresh}")
}

pub async fn cookie(pool: &Pool) -> String {
    cookie_for(pool, user(pool).await).await
}

/// Saves `api_key` as the Garmin key of the test account.
pub async fn state(pool: Pool, base_url: &str, api_key: Option<&str>) -> AppState {
    state_with_oidc(pool, base_url, api_key, None).await
}

pub async fn state_with_oidc(
    pool: Pool,
    base_url: &str,
    api_key: Option<&str>,
    oidc: Option<OidcSettings>,
) -> AppState {
    state_with_auth(pool, base_url, api_key, oidc, PasswordSettings::default()).await
}

pub const PUBLIC_URL: &str = "https://firn.example";

pub async fn state_with_auth(
    pool: Pool,
    base_url: &str,
    api_key: Option<&str>,
    oidc: Option<OidcSettings>,
    password: PasswordSettings,
) -> AppState {
    let user_id = user(&pool).await;
    let sealed = api_key.map(|key| secret_box().seal(key).unwrap());
    database::set_garmin_key(&pool, user_id, sealed.as_deref())
        .await
        .unwrap();
    let files = files(&pool).await;
    AppState::new(
        pool,
        files,
        GarminSettings {
            base_url: base_url.to_owned(),
            download_pause: Duration::ZERO,
            retry_delay: Duration::ZERO,
            health_history_days: 2,
        },
        Auth::new(
            PUBLIC_URL.to_owned(),
            oidc,
            password,
            secret_box(),
            access_keys(),
        ),
    )
}

pub fn client(server: &MockServer) -> GarminClient {
    GarminClient::new(&server.uri(), API_KEY)
        .unwrap()
        .with_retry_delay(Duration::ZERO)
}

pub fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in files {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(content).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// Encodes a minimal FIT file with one record message per position, in semicircles.
pub fn fit_of(positions: &[(i32, i32)]) -> Vec<u8> {
    const SINT32: u8 = 0x85;
    const RECORD_MESSAGE: u16 = 20;

    let mut data = vec![0x40, 0, 0];
    data.extend(RECORD_MESSAGE.to_le_bytes());
    data.extend([2, 0, 4, SINT32, 1, 4, SINT32]);
    for (lat, lon) in positions {
        data.push(0);
        data.extend(lat.to_le_bytes());
        data.extend(lon.to_le_bytes());
    }
    fit_file(data)
}

/// A FIT record with the metrics a watch records along an activity, in FIT's units.
pub struct FitRecord {
    pub lat: i32,
    pub lon: i32,
    /// Seconds since 1989-12-31.
    pub timestamp: u32,
    /// Meters times 5, plus 500.
    pub altitude: u16,
    pub heart_rate: u8,
    /// Centimeters.
    pub distance: u32,
    /// Millimeters per second.
    pub speed: u16,
}

/// Encodes a minimal FIT file with one record message per record.
pub fn fit_of_records(records: &[FitRecord]) -> Vec<u8> {
    const UINT8: u8 = 0x02;
    const UINT16: u8 = 0x84;
    const UINT32: u8 = 0x86;
    const SINT32: u8 = 0x85;
    const RECORD_MESSAGE: u16 = 20;

    let mut data = vec![0x40, 0, 0];
    data.extend(RECORD_MESSAGE.to_le_bytes());
    data.extend([7, 253, 4, UINT32, 0, 4, SINT32, 1, 4, SINT32, 2, 2, UINT16]);
    data.extend([3, 1, UINT8, 5, 4, UINT32, 6, 2, UINT16]);
    for record in records {
        data.push(0);
        data.extend(record.timestamp.to_le_bytes());
        data.extend(record.lat.to_le_bytes());
        data.extend(record.lon.to_le_bytes());
        data.extend(record.altitude.to_le_bytes());
        data.push(record.heart_rate);
        data.extend(record.distance.to_le_bytes());
        data.extend(record.speed.to_le_bytes());
    }
    fit_file(data)
}

/// Encodes a FIT file with Garmin's activity metrics message (140) per raw VO2 max,
/// which is in 1/65536 of a MET.
pub fn fit_of_vo2_max(raw: &[u32]) -> Vec<u8> {
    const UINT32: u8 = 0x86;
    const ACTIVITY_METRICS_MESSAGE: u16 = 140;

    let mut data = vec![0x40, 0, 0];
    data.extend(ACTIVITY_METRICS_MESSAGE.to_le_bytes());
    data.extend([1, 7, 4, UINT32]);
    for raw in raw {
        data.push(0);
        data.extend(raw.to_le_bytes());
    }
    fit_file(data)
}

/// Encodes a FIT file with a device info message (23) per `(device index, device type,
/// source type, manufacturer, product)`. The source type, like 1 for ANT+ and 3 for
/// Bluetooth, decides which kind of device type the type is.
pub fn fit_of_devices(devices: &[(u8, u8, u8, u16, u16)]) -> Vec<u8> {
    const ENUM: u8 = 0x00;
    const UINT8: u8 = 0x02;
    const UINT16: u8 = 0x84;
    const DEVICE_INFO_MESSAGE: u16 = 23;

    let mut data = vec![0x40, 0, 0];
    data.extend(DEVICE_INFO_MESSAGE.to_le_bytes());
    data.extend([
        5, 0, 1, UINT8, 1, 1, UINT8, 2, 2, UINT16, 4, 2, UINT16, 25, 1, ENUM,
    ]);
    for (index, kind, source, manufacturer, product) in devices {
        data.push(0);
        data.push(*index);
        data.push(*kind);
        data.extend(manufacturer.to_le_bytes());
        data.extend(product.to_le_bytes());
        data.push(*source);
    }
    fit_file(data)
}

fn fit_file(data: Vec<u8>) -> Vec<u8> {
    let mut file = vec![14, 0x20];
    file.extend(2132u16.to_le_bytes());
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(b".FIT");
    file.extend(fit_crc(&file).to_le_bytes());
    file.extend(data);
    file.extend(fit_crc(&file).to_le_bytes());
    file
}

fn fit_crc(bytes: &[u8]) -> u16 {
    const TABLE: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800,
        0xB401, 0x5000, 0x9C01, 0x8801, 0x4400,
    ];
    bytes.iter().fold(0, |crc, byte| {
        let crc = (crc >> 4) ^ TABLE[usize::from(crc & 0xF)] ^ TABLE[usize::from(byte & 0xF)];
        (crc >> 4) ^ TABLE[usize::from(crc & 0xF)] ^ TABLE[usize::from((byte >> 4) & 0xF)]
    })
}

/// Semicircles for a coordinate in degrees.
pub fn semicircles(degrees: f64) -> i32 {
    (degrees * 2_147_483_648.0 / 180.0).round() as i32
}
