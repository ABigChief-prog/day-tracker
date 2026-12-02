//! Store Day Tracker region sync server.
//!
//! - Store phones push their whole (small) data snapshot after each change.
//! - The regional manager (RM) gets a computed comparison of every store in the region,
//!   using the exact same Rust analytics as the phone app (`day_tracker_core`).
//! - Access is by sync codes created on the server with the admin commands below;
//!   only SHA-256 hashes of codes are stored.
//!
//! Admin commands (run on the server):
//!   day_tracker_server add-store --region 147 --name "R-Store" [--number 4473]
//!   day_tracker_server add-rm    --region 147 --name "Jane Smith"
//!   day_tracker_server list
//!   day_tracker_server new-code <id>      (replace a lost/leaked code)
//!   day_tracker_server revoke <id>
//!   day_tracker_server serve              (normally run by systemd)
//!
//! Settings (environment variables):
//!   DAYTRACKER_DB       path to the SQLite file          (default ./daytracker.db)
//!   DAYTRACKER_ADDR     listen address                   (default 127.0.0.1:8787)
//!   DAYTRACKER_ORIGINS  allowed web origins, comma list  (default the GitHub Pages app + localhost)
//!   DAYTRACKER_APP_URL  app link used in enrolment links (default the GitHub Pages app)
//!   DAYTRACKER_PUBLIC_URL  this server's public https URL, used in enrolment links

use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use day_tracker_core::{
    analytics::{Tier, Trend},
    app::App,
    date::Date,
    model::Status,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tower_http::cors::{AllowOrigin, CorsLayer};

const DEFAULT_APP_URL: &str = "https://abigchief-prog.github.io/day-tracker/";
const MAX_BODY: usize = 4 * 1024 * 1024;
const HISTORY_DAYS: i32 = 90;
/// No 0/O or 1/I/L, so codes read cleanly over the phone.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

// ===================================================================== time & codes

fn unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn now_iso() -> String {
    let s = unix_secs();
    let d = Date::from_days_since_epoch((s / 86_400) as i32);
    let r = s % 86_400;
    format!("{}T{:02}:{:02}:{:02}Z", d, r / 3600, (r % 3600) / 60, r % 60)
}

fn today_utc() -> Date {
    Date::from_days_since_epoch((unix_secs() / 86_400) as i32)
}

fn new_code() -> String {
    let mut raw = [0u8; 12];
    getrandom::fill(&mut raw).expect("OS random number generator unavailable");
    let chars: String = raw.iter().map(|b| CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char).collect();
    format!("{}-{}-{}", &chars[0..4], &chars[4..8], &chars[8..12])
}

/// Codes are case/spacing-insensitive: "abcd efgh-jkmn" == "ABCDEFGHJKMN".
fn normalize_code(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

fn hash_code(code: &str) -> Vec<u8> {
    Sha256::digest(normalize_code(code).as_bytes()).to_vec()
}

// ===================================================================== database

fn open_db(path: &str) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS accounts (
             id           INTEGER PRIMARY KEY,
             role         TEXT NOT NULL CHECK (role IN ('store', 'rm')),
             region       TEXT NOT NULL,
             name         TEXT NOT NULL,
             store_number TEXT NOT NULL DEFAULT '',
             code_hash    BLOB NOT NULL UNIQUE,
             created_at   TEXT NOT NULL,
             revoked      INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS snapshots (
             account_id INTEGER PRIMARY KEY REFERENCES accounts(id),
             data       TEXT NOT NULL,
             synced_at  TEXT NOT NULL,
             device_id  TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS snapshot_history (
             account_id INTEGER NOT NULL REFERENCES accounts(id),
             day        TEXT NOT NULL,
             data       TEXT NOT NULL,
             PRIMARY KEY (account_id, day)
         );",
    )?;
    Ok(db)
}

struct Account {
    id: i64,
    role: String,
    region: String,
    name: String,
    store_number: String,
}

fn find_account(db: &Connection, code: &str) -> rusqlite::Result<Option<Account>> {
    db.query_row(
        "SELECT id, role, region, name, store_number FROM accounts WHERE code_hash = ?1 AND revoked = 0",
        params![hash_code(code)],
        |r| Ok(Account { id: r.get(0)?, role: r.get(1)?, region: r.get(2)?, name: r.get(3)?, store_number: r.get(4)? }),
    )
    .optional()
}

// ===================================================================== HTTP plumbing

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
}

struct ApiError(StatusCode, &'static str, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1, "message": self.2 }))).into_response()
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("database error: {e}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "Server database error.".into())
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim)
}

async fn authenticate(state: &AppState, headers: &HeaderMap, role: Option<&str>) -> ApiResult<Account> {
    let found = match bearer(headers) {
        Some(code) if !code.is_empty() => find_account(&state.db.lock().unwrap(), code)?,
        _ => None,
    };
    let Some(acct) = found else {
        // Slow down code guessing.
        tokio::time::sleep(Duration::from_millis(400)).await;
        return Err(ApiError(StatusCode::UNAUTHORIZED, "bad_code", "That sync code isn't valid (or was turned off).".into()));
    };
    if let Some(r) = role {
        if acct.role != r {
            let msg = if r == "rm" { "This is a store code, not a regional manager code." } else { "This is a regional manager code, not a store code." };
            return Err(ApiError(StatusCode::FORBIDDEN, "wrong_role", msg.into()));
        }
    }
    Ok(acct)
}

// ===================================================================== handlers

async fn health() -> &'static str {
    "ok"
}

/// Who does this code belong to?
async fn me(State(st): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let a = authenticate(&st, &headers, None).await?;
    let synced: Option<(String, String)> = st
        .db
        .lock()
        .unwrap()
        .query_row("SELECT synced_at, device_id FROM snapshots WHERE account_id = ?1", params![a.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(Json(json!({
        "role": a.role,
        "region": a.region,
        "name": a.name,
        "storeNumber": a.store_number,
        "lastSync": synced.as_ref().map(|s| &s.0),
        "linkedDevice": synced.as_ref().map(|s| &s.1).filter(|d| !d.is_empty()),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectBody {
    device_id: String,
    #[serde(default)]
    takeover: bool,
}

/// Link a phone to a store code. One phone per store, so two phones can't overwrite each other.
async fn connect(State(st): State<AppState>, headers: HeaderMap, Json(body): Json<ConnectBody>) -> ApiResult<Json<serde_json::Value>> {
    let a = authenticate(&st, &headers, Some("store")).await?;
    let device = body.device_id.trim().chars().take(80).collect::<String>();
    if device.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad_request", "Missing device id.".into()));
    }
    let db = st.db.lock().unwrap();
    let cur: Option<(String, String)> = db
        .query_row("SELECT device_id, synced_at FROM snapshots WHERE account_id = ?1", params![a.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    match &cur {
        Some((d, _)) if !d.is_empty() && *d != device && !body.takeover => {
            return Err(ApiError(StatusCode::CONFLICT, "linked_elsewhere", "This store code is already linked to another phone.".into()));
        }
        Some(_) => {
            db.execute("UPDATE snapshots SET device_id = ?1 WHERE account_id = ?2", params![device, a.id])?;
        }
        None => {}
    }
    // Remember the device even before the first sync.
    if cur.is_none() {
        db.execute(
            "INSERT INTO snapshots (account_id, data, synced_at, device_id) VALUES (?1, '', '', ?2)",
            params![a.id, device],
        )?;
    }
    let has_data = cur.as_ref().is_some_and(|(_, s)| !s.is_empty());
    Ok(Json(json!({
        "role": "store",
        "region": a.region,
        "name": a.name,
        "storeNumber": a.store_number,
        "hasServerData": has_data,
        "serverSyncedAt": cur.map(|c| c.1).filter(|s| !s.is_empty()),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncQuery {
    device_id: String,
}

/// Phone pushes its full data snapshot.
async fn push(State(st): State<AppState>, headers: HeaderMap, Query(q): Query<SyncQuery>, body: String) -> ApiResult<Json<serde_json::Value>> {
    let a = authenticate(&st, &headers, Some("store")).await?;
    // Validate with the same parser the app uses; never store junk.
    let mut app = App::default();
    let now = now_iso();
    app.set_clock(&today_utc().iso(), &now).ok();
    app.load(&body).map_err(|e| ApiError(StatusCode::BAD_REQUEST, "bad_data", e))?;
    if app.data.is_sample {
        return Err(ApiError(StatusCode::BAD_REQUEST, "sample_data", "Demo data isn't synced. Start your real log first.".into()));
    }
    let db = st.db.lock().unwrap();
    let linked: Option<String> =
        db.query_row("SELECT device_id FROM snapshots WHERE account_id = ?1", params![a.id], |r| r.get(0)).optional()?;
    if let Some(d) = linked.filter(|d| !d.is_empty()) {
        if d != q.device_id {
            return Err(ApiError(StatusCode::CONFLICT, "linked_elsewhere", "This store now syncs from another phone.".into()));
        }
    }
    db.execute(
        "INSERT INTO snapshots (account_id, data, synced_at, device_id) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_id) DO UPDATE SET data = excluded.data, synced_at = excluded.synced_at, device_id = excluded.device_id",
        params![a.id, body, now, q.device_id],
    )?;
    // One restorable copy per day, kept for HISTORY_DAYS.
    db.execute(
        "INSERT OR REPLACE INTO snapshot_history (account_id, day, data) VALUES (?1, ?2, ?3)",
        params![a.id, today_utc().iso(), body],
    )?;
    db.execute(
        "DELETE FROM snapshot_history WHERE account_id = ?1 AND day < ?2",
        params![a.id, today_utc().add_days(-HISTORY_DAYS).iso()],
    )?;
    Ok(Json(json!({ "syncedAt": now })))
}

/// Restore: phone downloads the server copy.
async fn pull(State(st): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let a = authenticate(&st, &headers, Some("store")).await?;
    let data: Option<String> = st
        .db
        .lock()
        .unwrap()
        .query_row("SELECT data FROM snapshots WHERE account_id = ?1 AND data <> ''", params![a.id], |r| r.get(0))
        .optional()?;
    match data {
        Some(d) => Ok(([(header::CONTENT_TYPE, "application/json")], d).into_response()),
        None => Err(ApiError(StatusCode::NOT_FOUND, "no_data", "Nothing saved on the server for this store yet.".into())),
    }
}

// ---------------------------------------------------------------- RM region view

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FlagNote {
    date: Date,
    status: Status,
    note: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DaySlot {
    short: &'static str,
    avg: Option<f64>,
    tier: Tier,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CigSummary {
    date: Date,
    total_packs: u64,
    delta: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StoreSummary {
    id: i64,
    name: String,
    store_number: String,
    manager_name: String,
    last_sync: Option<String>,
    has_data: bool,
    latest_clean: Option<serde_json::Value>,
    rolling7: Option<f64>,
    prior7: Option<f64>,
    wow_pct: Option<f64>,
    trend: Option<Trend>,
    clean_days: usize,
    missing_count: usize,
    missing_dates: Vec<Date>,
    flagged_recent: Vec<FlagNote>,
    outliers: Vec<serde_json::Value>,
    weekdays: Vec<DaySlot>,
    cig: Option<CigSummary>,
    count_in_progress: bool,
}

#[derive(Deserialize)]
struct RegionQuery {
    today: Option<String>,
}

fn summarize(id: i64, name: String, number: String, data: Option<(String, String)>, today: Date) -> StoreSummary {
    let mut s = StoreSummary {
        id,
        name,
        store_number: number,
        manager_name: String::new(),
        last_sync: None,
        has_data: false,
        latest_clean: None,
        rolling7: None,
        prior7: None,
        wow_pct: None,
        trend: None,
        clean_days: 0,
        missing_count: 0,
        missing_dates: vec![],
        flagged_recent: vec![],
        outliers: vec![],
        weekdays: vec![],
        cig: None,
        count_in_progress: false,
    };
    let Some((json_text, synced_at)) = data.filter(|(d, _)| !d.is_empty()) else { return s };
    let mut app = App::default();
    if app.set_clock(&today.iso(), &synced_at).is_err() || app.load(&json_text).is_err() {
        return s;
    }
    let a = app.analytics();
    s.has_data = true;
    s.last_sync = Some(synced_at);
    s.manager_name = app.data.profile.manager_name.clone();
    s.latest_clean = a.latest_clean.as_ref().and_then(|e| serde_json::to_value(e).ok());
    s.rolling7 = a.rolling7;
    s.prior7 = a.prior7;
    s.wow_pct = a.wow_pct;
    s.trend = Some(a.trend);
    s.clean_days = a.clean_days;
    s.missing_count = a.missing_dates.len();
    s.missing_dates = a.missing_dates.iter().take(14).copied().collect();
    let cutoff = today.add_days(-14);
    s.flagged_recent = app
        .data
        .entries
        .values()
        .rev()
        .filter(|e| e.date >= cutoff && e.status != Status::Normal)
        .map(|e| FlagNote { date: e.date, status: e.status, note: e.note.clone() })
        .collect();
    s.outliers = a.outliers.iter().filter_map(|o| serde_json::to_value(o).ok()).collect();
    s.weekdays = a.weekdays.iter().map(|w| DaySlot { short: w.short, avg: w.avg, tier: w.tier }).collect();
    let cv = app.count_view();
    s.count_in_progress = cv.active.is_some();
    s.cig = cv.history.first().map(|r| CigSummary { date: r.date, total_packs: r.total_packs, delta: r.delta });
    s
}

async fn region(State(st): State<AppState>, headers: HeaderMap, Query(q): Query<RegionQuery>) -> ApiResult<Json<serde_json::Value>> {
    let rm = authenticate(&st, &headers, Some("rm")).await?;
    // The RM's phone sends its local date so "missed days" match their calendar.
    let today = q.today.as_deref().and_then(Date::parse_iso).unwrap_or_else(today_utc);
    let rows: Vec<(i64, String, String, Option<(String, String)>)> = {
        let db = st.db.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT a.id, a.name, a.store_number, s.data, s.synced_at
             FROM accounts a LEFT JOIN snapshots s ON s.account_id = a.id
             WHERE a.role = 'store' AND a.region = ?1 AND a.revoked = 0
             ORDER BY a.name",
        )?;
        let it = stmt.query_map(params![rm.region], |r| {
            let data: Option<String> = r.get(3)?;
            let synced: Option<String> = r.get(4)?;
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, data.zip(synced)))
        })?;
        it.collect::<rusqlite::Result<_>>()?
    };
    // Analytics are pure CPU work; keep them off the async runtime threads.
    let stores = tokio::task::spawn_blocking(move || {
        rows.into_iter().map(|(id, name, num, data)| summarize(id, name, num, data, today)).collect::<Vec<_>>()
    })
    .await
    .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "Could not build the region view.".into()))?;
    Ok(Json(json!({
        "region": rm.region,
        "rmName": rm.name,
        "today": today,
        "generatedAt": now_iso(),
        "stores": stores,
    })))
}

// ---------------------------------------------------------------- RM store management
// An RM can add stores to HER OWN region and replace or turn off their codes.
// RM codes themselves can only be managed on the server (admin CLI).

const MAX_STORES_PER_REGION: i64 = 300;

fn create_account(db: &Connection, role: &str, region: &str, name: &str, number: &str) -> rusqlite::Result<(i64, String)> {
    let code = new_code();
    db.execute(
        "INSERT INTO accounts (role, region, name, store_number, code_hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![role, region, name, number, hash_code(&code), now_iso()],
    )?;
    Ok((db.last_insert_rowid(), code))
}

fn replace_code(db: &Connection, id: i64) -> rusqlite::Result<String> {
    let code = new_code();
    db.execute("UPDATE accounts SET code_hash = ?1, revoked = 0 WHERE id = ?2", params![hash_code(&code), id])?;
    // A new code is usually for a new phone: unlink the old one.
    db.execute("UPDATE snapshots SET device_id = '' WHERE account_id = ?1", params![id])?;
    Ok(code)
}

fn clean_text(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

/// The store must be a store account in the RM's own region.
fn owned_store(db: &Connection, rm: &Account, id: i64) -> ApiResult<String> {
    let name: Option<String> = db
        .query_row(
            "SELECT name FROM accounts WHERE id = ?1 AND role = 'store' AND region = ?2",
            params![id, rm.region],
            |r| r.get(0),
        )
        .optional()?;
    name.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "not_found", "That store isn't in your region.".into()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewStoreBody {
    name: String,
    #[serde(default)]
    store_number: String,
}

async fn add_store(State(st): State<AppState>, headers: HeaderMap, Json(b): Json<NewStoreBody>) -> ApiResult<Json<serde_json::Value>> {
    let rm = authenticate(&st, &headers, Some("rm")).await?;
    let name = clean_text(&b.name, 60);
    let number = clean_text(&b.store_number, 30);
    if name.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad_request", "Enter the store's name.".into()));
    }
    let db = st.db.lock().unwrap();
    let (count, dup): (i64, i64) = db.query_row(
        "SELECT COUNT(*), COALESCE(SUM(store_number <> '' AND store_number = ?2), 0)
         FROM accounts WHERE role = 'store' AND region = ?1 AND revoked = 0",
        params![rm.region, number],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if count >= MAX_STORES_PER_REGION {
        return Err(ApiError(StatusCode::BAD_REQUEST, "limit", format!("A region can have up to {MAX_STORES_PER_REGION} stores.")));
    }
    if dup > 0 {
        return Err(ApiError(StatusCode::CONFLICT, "duplicate", format!("Store #{number} is already in your region. Use New link on its card instead.")));
    }
    let (id, code) = create_account(&db, "store", &rm.region, &name, &number)?;
    println!("RM \"{}\" (region {}) added store {id} \"{name}\" #{number}", rm.name, rm.region);
    Ok(Json(json!({ "id": id, "name": name, "storeNumber": number, "code": code })))
}

async fn store_new_code(State(st): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<serde_json::Value>> {
    let rm = authenticate(&st, &headers, Some("rm")).await?;
    let db = st.db.lock().unwrap();
    let name = owned_store(&db, &rm, id)?;
    let code = replace_code(&db, id)?;
    println!("RM \"{}\" issued a new code for store {id}", rm.name);
    Ok(Json(json!({ "id": id, "name": name, "code": code })))
}

async fn store_remove(State(st): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<Json<serde_json::Value>> {
    let rm = authenticate(&st, &headers, Some("rm")).await?;
    let db = st.db.lock().unwrap();
    owned_store(&db, &rm, id)?;
    db.execute("UPDATE accounts SET revoked = 1 WHERE id = ?1", params![id])?;
    println!("RM \"{}\" removed store {id}", rm.name);
    Ok(Json(json!({ "id": id, "removed": true })))
}

// ===================================================================== serve

fn cors() -> CorsLayer {
    let origins = env::var("DAYTRACKER_ORIGINS")
        .unwrap_or_else(|_| "https://abigchief-prog.github.io,http://localhost:8080".into());
    let list: Vec<HeaderValue> = origins.split(',').map(str::trim).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(list))
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        .max_age(Duration::from_secs(3600))
}

fn router(db: Connection) -> Router {
    let state = AppState { db: Arc::new(Mutex::new(db)) };
    Router::new()
        .route("/health", get(health))
        .route("/api/me", get(me))
        .route("/api/connect", axum::routing::post(connect))
        .route("/api/sync", get(pull).post(push))
        .route("/api/region", get(region))
        .route("/api/region/stores", axum::routing::post(add_store))
        .route("/api/region/stores/{id}/new-code", axum::routing::post(store_new_code))
        .route("/api/region/stores/{id}/remove", axum::routing::post(store_remove))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(cors())
        .with_state(state)
}

async fn serve(db: Connection) {
    let addr = env::var("DAYTRACKER_ADDR").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap_or_else(|e| {
        eprintln!("Cannot listen on {addr}: {e}");
        std::process::exit(1);
    });
    println!("Day Tracker sync server listening on http://{addr}");
    axum::serve(listener, router(db))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server error");
}

// ===================================================================== admin CLI

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn enrol_link(code: &str) -> String {
    let app = env::var("DAYTRACKER_APP_URL").unwrap_or_else(|_| DEFAULT_APP_URL.into());
    match env::var("DAYTRACKER_PUBLIC_URL") {
        Ok(server) if !server.trim().is_empty() => format!("{app}#connect={code}&server={}", server.trim().trim_end_matches('/')),
        _ => format!("{app}#connect={code}   (set DAYTRACKER_PUBLIC_URL to include the server address)"),
    }
}

fn add_account(db: &Connection, role: &str, args: &[String]) -> Result<(), String> {
    let region = arg_value(args, "--region").ok_or("Missing --region")?;
    let name = arg_value(args, "--name").ok_or("Missing --name")?;
    let number = arg_value(args, "--number").unwrap_or_default();
    let (id, code) = create_account(db, role, region.trim(), name.trim(), number.trim()).map_err(|e| e.to_string())?;
    let who = if role == "rm" { "Regional manager" } else { "Store" };
    println!("{who} \"{}\" added (id {id}, region {}).", name.trim(), region.trim());
    println!("Sync code: {code}");
    println!("Link:      {}", enrol_link(&code));
    println!("The code is shown only once. Send the link to them; tapping it connects their phone.");
    Ok(())
}

fn list_accounts(db: &Connection) -> Result<(), String> {
    let mut stmt = db
        .prepare(
            "SELECT a.id, a.role, a.region, a.name, a.store_number, a.revoked, COALESCE(s.synced_at, '')
             FROM accounts a LEFT JOIN snapshots s ON s.account_id = a.id ORDER BY a.region, a.role DESC, a.name",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(format!(
                "{:>4}  {:<5}  region {:<8}  {:<28} {:<8} {}{}",
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                match r.get::<_, String>(6)?.as_str() {
                    "" => "never synced".to_string(),
                    s => format!("last sync {s}"),
                },
                if r.get::<_, i64>(5)? != 0 { "  [REVOKED]" } else { "" }
            ))
        })
        .map_err(|e| e.to_string())?;
    println!("  id  role   region          name                         store #");
    for r in rows {
        println!("{}", r.map_err(|e| e.to_string())?);
    }
    Ok(())
}

fn id_arg(args: &[String]) -> Result<i64, String> {
    args.get(2).and_then(|s| s.parse().ok()).ok_or_else(|| "Give the account id (see `list`).".to_string())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let db_path = env::var("DAYTRACKER_DB").unwrap_or_else(|_| "daytracker.db".into());
    let db = open_db(&db_path).unwrap_or_else(|e| {
        eprintln!("Cannot open database {db_path}: {e}");
        std::process::exit(1);
    });
    let result = match args.get(1).map(String::as_str) {
        Some("serve") | None => {
            tokio::runtime::Runtime::new().expect("tokio runtime").block_on(serve(db));
            Ok(())
        }
        Some("add-store") => add_account(&db, "store", &args),
        Some("add-rm") => add_account(&db, "rm", &args),
        Some("list") => list_accounts(&db),
        Some("new-code") => id_arg(&args).and_then(|id| {
            let exists: Option<i64> = db.query_row("SELECT id FROM accounts WHERE id = ?1", params![id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
            if exists.is_none() {
                return Err(format!("No account with id {id}."));
            }
            let code = replace_code(&db, id).map_err(|e| e.to_string())?;
            println!("New sync code for account {id}: {code}\nLink: {}\nThe old code no longer works.", enrol_link(&code));
            Ok(())
        }),
        Some("revoke") => id_arg(&args).and_then(|id| {
            let n = db.execute("UPDATE accounts SET revoked = 1 WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("No account with id {id}."));
            }
            println!("Account {id} turned off. Its data is kept; use new-code to turn it back on.");
            Ok(())
        }),
        Some(other) => Err(format!("Unknown command \"{other}\". Commands: serve, add-store, add-rm, list, new-code <id>, revoke <id>")),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_normalised_and_hashed() {
        let c = new_code();
        assert_eq!(c.len(), 14);
        assert_eq!(hash_code(&c), hash_code(&c.to_lowercase().replace('-', " ")));
        assert_ne!(hash_code(&c), hash_code(&new_code()));
    }

    #[test]
    fn rm_can_only_manage_own_region() {
        let db = open_db(":memory:").unwrap();
        let (rm_id, _) = create_account(&db, "rm", "147", "RM", "").unwrap();
        let (mine, old) = create_account(&db, "store", "147", "Mine", "1").unwrap();
        let (theirs, _) = create_account(&db, "store", "999", "Theirs", "2").unwrap();
        let rm = Account { id: rm_id, role: "rm".into(), region: "147".into(), name: "RM".into(), store_number: String::new() };
        assert!(owned_store(&db, &rm, mine).is_ok());
        assert!(owned_store(&db, &rm, theirs).is_err());
        assert!(owned_store(&db, &rm, rm_id).is_err()); // can't touch RM accounts
        let new = replace_code(&db, mine).unwrap();
        assert!(find_account(&db, &old).unwrap().is_none());
        assert_eq!(find_account(&db, &new).unwrap().unwrap().id, mine);
    }

    #[test]
    fn summary_from_snapshot() {
        let mut app = App::default();
        app.set_clock("2026-12-01", "2026-12-01T12:00:00Z").unwrap();
        app.load_sample();
        app.upsert_entry("2026-11-30", "250", "Normal", "").unwrap(); // goes live: 1 real day
        app.count_start();
        app.count_enter(40).unwrap();
        let s = summarize(1, "R-Store".into(), "4473".into(), Some((app.save(), "t".into())), Date::parse_iso("2026-12-01").unwrap());
        assert!(s.has_data);
        assert_eq!(s.latest_clean.unwrap()["count"], 250);
        assert!(s.count_in_progress);
        assert_eq!(s.weekdays.len(), 7);
    }
}
