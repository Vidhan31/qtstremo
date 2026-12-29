//! Desktop `stremio-core` environment implementation (`Env`), storage, and HTTP cache.

use chrono::{DateTime, Utc};
use http::Request;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::sync::{
    Arc, LazyLock, OnceLock, RwLock,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, SyncSender, TrySendError},
};
use tokio::runtime::Handle;
use tokio::sync::Mutex as AsyncMutex;

use stremio_core::{
    constants::{PROFILE_PIN_STORAGE_KEY, PROFILE_STORAGE_KEY},
    models::{ctx::Ctx, streaming_server::StreamingServer},
    runtime::{Env, EnvError, EnvFuture, TryEnvFuture},
    types::remote_config::ClientInfo,
};

mod http_cache;

static HTTP_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
/// Hard cap on any HTTP response body read through this environment. The
/// cache-eligibility cap is far smaller; this bound only stops a hostile or
/// broken server from exhausting memory with an unbounded body.
pub(crate) const MAX_HTTP_BODY_BYTES: usize = 64 * 1024 * 1024;
static TOKIO_HANDLE: RwLock<Option<Handle>> = RwLock::new(None);
#[cfg(feature = "in-process")]
static IN_PROCESS_ROUTER: std::sync::RwLock<Option<(u64, axum::Router)>> =
    std::sync::RwLock::new(None);
static EMBEDDED_IPC_KEY: RwLock<Option<String>> = RwLock::new(None);

/// Registers the active embedded downloader IPC key so [`DesktopEnv::fetch`]
/// refuses to ever forward it to a non-embedded (remote) server endpoint.
pub fn install_embedded_ipc_key(key: Option<String>) {
    let mut slot = EMBEDDED_IPC_KEY
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = key.filter(|k| !k.trim().is_empty());
}

/// Returns the currently registered embedded downloader IPC key, if any.
#[must_use]
pub fn embedded_ipc_key() -> Option<String> {
    EMBEDDED_IPC_KEY
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn uri_carries_ipc_key(uri: &http::Uri, key: &str) -> bool {
    let path = uri.path();
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    rest.split('/').next() == Some(key)
        || path.contains(&format!("/{key}/"))
        || uri.query().is_some_and(|q| q.contains(key))
}
type SequentialFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;
const SEQUENTIAL_QUEUE_CAPACITY: usize = 64;
const SEQUENTIAL_WORKER_STACK_BYTES: usize = 512 * 1024;
static SEQUENTIAL_EXECUTOR: RwLock<Option<SequentialExecutor>> = RwLock::new(None);
static SEQUENTIAL_SATURATED: AtomicBool = AtomicBool::new(false);

struct SequentialExecutor {
    sender: SyncSender<SequentialFuture>,
    cancel_tx: tokio::sync::watch::Sender<bool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl SequentialExecutor {
    fn stop_and_join(mut self) {
        let _ = self.cancel_tx.send(true);
        let _ = self.sender.try_send(Box::pin(async {}));
        drop(self.sender);
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != std::thread::current().id()
            && let Err(panic_payload) = worker.join()
        {
            tracing::error!(?panic_payload, "sequential core executor worker panicked");
        }
    }
}

fn take_sequential_executor() -> Option<SequentialExecutor> {
    SEQUENTIAL_EXECUTOR
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

/// Registers the application runtime so core work can be scheduled safely from
/// native callback threads such as the libmpv actor.
///
/// Replaces any previously installed runtime handle and sequential executor so
/// restarting a session on a new Tokio runtime never schedules work on a
/// stopped runtime or leaks queued effects into a later session.
pub fn install_runtime_handle(handle: Handle) {
    if let Some(previous) = take_sequential_executor() {
        previous.stop_and_join();
    }
    let next_executor = start_sequential_executor(&handle);
    {
        let mut slot = TOKIO_HANDLE
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = Some(handle);
    }
    let previous = {
        let mut executor_slot = SEQUENTIAL_EXECUTOR
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        executor_slot.replace(next_executor)
    };
    if let Some(previous) = previous {
        previous.stop_and_join();
    }
}

/// Clears the registered runtime handle and cancels and joins the sequential
/// executor worker thread during session shutdown.
pub fn clear_runtime_handle() {
    {
        let mut slot = TOKIO_HANDLE
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = None;
    }
    if let Some(previous) = take_sequential_executor() {
        previous.stop_and_join();
    }
}

/// Waits until every sequential effect queued so far has run, by queueing a
/// barrier behind them. Shutdown uses this to land the final queued storage
/// writes before the database connection is taken for checkpointing.
/// Must not be called from a sequential effect itself: the barrier queues
/// behind the calling effect, which cannot finish while it waits.
pub async fn flush_sequential_executor() {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let Some(sender) = sequential_executor() else {
        return;
    };
    let barrier: SequentialFuture = Box::pin(async move {
        let _ = done_tx.send(());
    });
    if submit_sequential(&sender, barrier).is_err() {
        return;
    }
    let _ = done_rx.await;
}

/// Spawns a future onto the registered Tokio runtime, or the current runtime if available.
pub fn spawn_on_runtime(future: impl Future<Output = ()> + Send + 'static) {
    let installed = TOKIO_HANDLE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(handle) = installed {
        drop(handle.spawn(future));
    } else if let Ok(handle) = Handle::try_current() {
        drop(handle.spawn(future));
    } else {
        tracing::error!("cannot schedule core future because no Tokio runtime is registered");
    }
}

fn start_sequential_executor(handle: &Handle) -> SequentialExecutor {
    let (sender, receiver) = std::sync::mpsc::sync_channel(SEQUENTIAL_QUEUE_CAPACITY);
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let handle = handle.clone();
    let worker = match std::thread::Builder::new()
        .name("stremio-core-sequential".to_owned())
        .stack_size(SEQUENTIAL_WORKER_STACK_BYTES)
        .spawn(move || run_sequential_until_cancelled(&handle, &receiver, cancel_rx))
    {
        Ok(worker) => Some(worker),
        Err(error) => {
            tracing::error!(%error, "could not start sequential core executor");
            None
        }
    };
    SequentialExecutor {
        sender,
        cancel_tx,
        worker,
    }
}

fn sequential_executor() -> Option<SyncSender<SequentialFuture>> {
    if let Some(sender) = SEQUENTIAL_EXECUTOR
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|executor| executor.sender.clone())
    {
        return Some(sender);
    }

    let handle = TOKIO_HANDLE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .or_else(|| Handle::try_current().ok())?;

    let mut slot = SEQUENTIAL_EXECUTOR
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(executor) = slot.as_ref() {
        return Some(executor.sender.clone());
    }
    let executor = start_sequential_executor(&handle);
    let sender = executor.sender.clone();
    *slot = Some(executor);
    Some(sender)
}

#[cfg(test)]
fn run_sequential(handle: &Handle, receiver: &Receiver<SequentialFuture>) {
    let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    run_sequential_until_cancelled(handle, receiver, cancel_rx);
}

fn run_sequential_until_cancelled(
    handle: &Handle,
    receiver: &Receiver<SequentialFuture>,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
) {
    while !*cancel_rx.borrow_and_update() {
        let Ok(future) = receiver.recv() else {
            break;
        };
        if *cancel_rx.borrow_and_update() {
            break;
        }
        handle.block_on(async {
            tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    let _ = changed;
                }
                () = future => {}
            }
        });
    }
}

fn submit_sequential(
    sender: &SyncSender<SequentialFuture>,
    future: SequentialFuture,
) -> Result<(), SequentialFuture> {
    match sender.try_send(future) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(future)) => {
            if SEQUENTIAL_SATURATED
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                tracing::warn!(
                    capacity = SEQUENTIAL_QUEUE_CAPACITY,
                    "sequential core executor saturated; applying producer backpressure"
                );
            }
            let result = sender.send(future).map_err(|error| error.0);
            SEQUENTIAL_SATURATED.store(false, Ordering::Release);
            result
        }
        Err(TrySendError::Disconnected(future)) => Err(future),
    }
}

fn get_http_client() -> &'static Result<reqwest::Client, String> {
    HTTP_CLIENT.get_or_init(|| {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "Origin",
            reqwest::header::HeaderValue::from_static("https://app.strem.io"),
        );
        headers.insert(
            "Referer",
            reqwest::header::HeaderValue::from_static("https://app.strem.io/"),
        );

        // A client build failure (e.g. a broken TLS backend) must surface
        // as a fetch error, not panic the first caller that touches it.
        reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Stremio/4.4.168 Chrome/110.0.0.0 Safari/537.36")
            .default_headers(headers)
            .timeout(std::time::Duration::from_secs(15))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|error| error.to_string())
    })
}

/// Reads a response body chunk by chunk, failing once `max_bytes` is
/// exceeded instead of loading an unbounded body into memory first.
pub(crate) async fn read_response_body_capped(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, EnvError> {
    if let Some(content_length) = response.content_length()
        && u64::try_from(max_bytes).is_ok_and(|max| content_length > max)
    {
        return Err(EnvError::Fetch(format!(
            "response body exceeds {max_bytes} bytes"
        )));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| EnvError::Fetch(error.without_url().to_string()))?
    {
        if body.len() + chunk.len() > max_bytes {
            return Err(EnvError::Fetch(format!(
                "response body exceeds {max_bytes} bytes"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Deserializes a response body. Empty success bodies (204 replies and
/// unit responses) deserialize as `null` rather than failing on EOF:
/// `()` accepts `null`, `Value` yields `Null`, and structured payloads
/// still fail with a normal missing-field/type error.
pub(crate) fn deserialize_response_body<OUT>(body: &[u8]) -> Result<OUT, serde_json::Error>
where
    for<'de> OUT: Deserialize<'de>,
{
    if body.is_empty() {
        serde_json::from_slice(b"null")
    } else {
        serde_json::from_slice(body)
    }
}

/// Origin-only form of a URL for log lines: scheme, host and port survive,
/// but userinfo, path (addon keys live there), query and fragment are dropped.
pub fn sanitized_url_for_log(raw: &str) -> String {
    let Ok(parsed) = url::Url::parse(raw) else {
        return "<invalid-url>".to_owned();
    };
    let origin = parsed.origin().ascii_serialization();
    if parsed.path() == "/" {
        format!("{origin}/")
    } else {
        format!("{origin}/<redacted>")
    }
}

/// File name only, for log lines. Full paths reveal the OS username and the
/// user's library layout, and logs are meant to be shared in bug reports.
pub fn path_for_log(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Domain part of an email address (`@example.com`), or `<invalid-email>`.
/// The local part identifies the user and must not reach a shareable log.
pub fn email_domain_for_log(email: &str) -> String {
    match email.rsplit_once('@') {
        Some((_, domain)) if !domain.is_empty() => format!("@{domain}"),
        _ => "<invalid-email>".to_owned(),
    }
}

/// Short opaque tag for correlation without disclosure: FNV-1a hash + length.
/// Stable within a build (not cryptographic — the point is that the raw
/// identifier never appears in the log, while lines can still be joined).
pub fn opaque_id_tag(value: &str) -> String {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("id:{hash:012x}:len={}", value.len())
}

/// Error text for a non-success HTTP status. The body is deliberately not
/// included: error bodies may echo request URLs/tokens back into logs.
pub(crate) fn http_error_message(status: u16, body_len: usize) -> String {
    format!("HTTP {status} (error body {body_len} bytes, content redacted)")
}

/// Like [`http_error_message`], but for when the capped error-body read
/// itself failed: the length is unknown, not zero.
pub(crate) fn http_error_message_unknown_body_len(status: u16) -> String {
    format!("HTTP {status} (error body length unknown, content redacted)")
}

#[cfg(any(debug_assertions, test))]
const SENSITIVE_LOG_MARKERS: &[&str] = &[
    "auth_key", "authkey", "api_key", "apikey", "password", "secret", "bearer",
];

/// Upstream `Env::log` forwards arbitrary strings; some embed whole payload
/// structs (including the auth key). Redact any message that looks sensitive.
#[cfg(any(debug_assertions, test))]
fn redact_upstream_log_message(message: &str) -> String {
    let lowered = message.to_ascii_lowercase();
    if SENSITIVE_LOG_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
    {
        format!("upstream event redacted ({} chars)", message.len())
    } else {
        message.to_owned()
    }
}

/// Desktop implementation of [`stremio_core::runtime::Env`].
#[derive(Debug)]
pub struct DesktopEnv;

impl DesktopEnv {
    #[cfg(feature = "in-process")]
    async fn fetch_in_process<IN, OUT>(request: Request<IN>) -> Result<OUT, EnvError>
    where
        IN: Serialize + Send + 'static,
        for<'de> OUT: Deserialize<'de> + Send + 'static,
    {
        use tower::ServiceExt;

        let router = in_process_router()?;

        let (parts, body) = request.into_parts();
        let body_bytes = if matches!(parts.method, http::Method::GET | http::Method::HEAD) {
            Vec::new()
        } else {
            serde_json::to_vec(&body).map_err(|e| EnvError::Serde(e.to_string()))?
        };
        let mut axum_req = Request::from_parts(parts, axum::body::Body::from(body_bytes));
        axum_req
            .extensions_mut()
            .insert(stream_server::TrustedInProcess);

        let Ok(response) = router.oneshot(axum_req).await;

        let status = response.status();
        let body_data = axum::body::to_bytes(response.into_body(), MAX_HTTP_BODY_BYTES)
            .await
            .map_err(|e| EnvError::Fetch(e.to_string()))?;

        if !status.is_success() {
            return Err(EnvError::Fetch(http_error_message(
                status.as_u16(),
                body_data.len(),
            )));
        }

        let result: OUT =
            serde_json::from_slice(&body_data).map_err(|e| EnvError::Serde(e.to_string()))?;

        Ok(result)
    }

    async fn fetch_http<IN, OUT>(request: Request<IN>) -> Result<OUT, EnvError>
    where
        IN: Serialize + Send + 'static,
        for<'de> OUT: Deserialize<'de> + Send + 'static,
    {
        let (parts, body) = request.into_parts();
        let client = get_http_client()
            .as_ref()
            .map_err(|error| EnvError::Fetch(error.clone()))?;
        if let Some(cache_request) = http_cache::CacheRequest::classify(&parts) {
            return http_cache::fetch(cache_request, client.clone()).await;
        }
        let (method, has_body) = match parts.method {
            http::Method::POST => (reqwest::Method::POST, true),
            http::Method::PUT => (reqwest::Method::PUT, true),
            http::Method::PATCH => (reqwest::Method::PATCH, true),
            http::Method::DELETE => (reqwest::Method::DELETE, true),
            http::Method::HEAD => (reqwest::Method::HEAD, false),
            http::Method::GET => (reqwest::Method::GET, false),
            other => {
                return Err(EnvError::Fetch(format!("unsupported HTTP method: {other}")));
            }
        };

        let url_str = parts.uri.to_string();
        let log_url = sanitized_url_for_log(&url_str);
        tracing::debug!(method = ?parts.method, url = %log_url, "Sending Core API request");

        let mut req_builder = client.request(method, &url_str);

        for (key, val) in &parts.headers {
            req_builder = req_builder.header(key.as_str(), val.as_bytes());
        }

        if has_body {
            req_builder = req_builder.json(&body);
        }

        let start = std::time::Instant::now();
        let resp = req_builder.send().await.map_err(|error| {
            let error = error.without_url();
            tracing::error!(url = %log_url, error = %error, "Core API request failed");
            EnvError::Fetch(error.to_string())
        })?;

        let elapsed = start.elapsed().as_millis();
        if elapsed > 2_000 {
            tracing::warn!(
                url = %log_url,
                status = %resp.status(),
                elapsed_ms = elapsed,
                "Core API request took longer than threshold"
            );
        } else {
            tracing::debug!(
                url = %log_url,
                status = %resp.status(),
                elapsed_ms = elapsed,
                "Core API request completed"
            );
        }

        // Error statuses must not deserialize as successful payloads (for
        // OUT = Value/serde_json::Value callers a 503 error body parses
        // "successfully" today without this check).
        if !resp.status().is_success() {
            let status = resp.status();
            // Only the byte count is used, so cap the read: an oversized
            // error body must not be loaded whole just for an error message.
            let message = match read_response_body_capped(resp, 8192).await {
                Ok(body) => http_error_message(status.as_u16(), body.len()),
                Err(_) => http_error_message_unknown_body_len(status.as_u16()),
            };
            tracing::error!(url = %log_url, %status, "Core API request failed with error status");
            return Err(EnvError::Fetch(message));
        }

        let body = read_response_body_capped(resp, MAX_HTTP_BODY_BYTES).await?;
        let val: OUT =
            deserialize_response_body(&body).map_err(|error| EnvError::Fetch(error.to_string()))?;

        Ok(val)
    }
}

static DB: LazyLock<RwLock<Option<turso::Database>>> = LazyLock::new(|| RwLock::new(None));
static DB_CONNECTION: RwLock<Option<turso::Connection>> = RwLock::new(None);
static DB_CONNECTION_OP: AsyncMutex<()> = AsyncMutex::const_new(());
static CREDENTIAL_STORE: OnceLock<Arc<dyn credential_store::CredentialStore>> = OnceLock::new();
const PROFILE_VAULT_GENERATION_KEY: &str = "profile_vault_generation";
/// Placeholder stored in the `profile` row instead of the auth key,
/// which lives in the OS vault. Readers treat rows carrying it as
/// vault-backed rather than as a literal key.
pub const AUTH_VAULT_SENTINEL: &str = "__STREMIO_NATIVE_OS_VAULT__";
/// Placeholder stored in the `profile` row instead of the master
/// key; see [`AUTH_VAULT_SENTINEL`].
pub const MASTER_KEY_VAULT_SENTINEL: &str = "__STREMIO_NATIVE_OS_VAULT_MASTER__";
/// Replacement for the profile-PIN hash (`SHA-256("{uid}:{pin}")`,
/// core 0.71 offline unlock) in quarantined backup rows: the hash is
/// a credential-equivalent verifier, so backups never keep it.
pub const PROFILE_PIN_HASH_SENTINEL: &str = "__STREMIO_NATIVE_PROFILE_PIN_HASH_REDACTED__";

/// Installs the OS credential store implementation used for profile auth secrets.
pub fn install_credential_store(store: Arc<dyn credential_store::CredentialStore>) {
    let _ = CREDENTIAL_STORE.set(store);
}

/// Loads and rehydrates the single stored upstream profile.
///
/// Upstream `stremio-core` keeps one `Profile` per device: the master
/// account, any active cloud sub-profile, `master_key`, and every
/// other profile's archived settings (`inactive_settings`) all live
/// inside that single value, so storage is not partitioned by profile.
///
/// # Errors
///
/// Returns an error if the database query, vault rehydration (locked
/// or unavailable vault), or JSON deserialization fails. A specifically
/// *missing* auth credential (keyring reset) instead reads as
/// signed-out (`Ok(None)`) with the stored row preserved, so startup
/// degrades to the guest session rather than failing permanently.
pub async fn load_profile() -> Result<Option<stremio_core::types::profile::Profile>, EnvError> {
    let raw = read_profile_storage_json(PROFILE_STORAGE_KEY).await?;
    match raw {
        Some(value) => deserialize_stored_value(PROFILE_STORAGE_KEY, value)
            .await
            .map(Some),
        None => Ok(None),
    }
}

/// Prefix for the single-slot backup row that preserves a corrupt stored
/// value before any caller can overwrite it with a default.
///
/// Startup reads treat a failed bucket read as "empty" and the next write
/// of that bucket persists the default over the original row. Without a
/// preserved copy, a recoverable corruption (e.g. one field written by a
/// newer core build) becomes silent, permanent data loss. The backup is
/// one slot per key — the most recent corrupt raw value — under a key the
/// upstream storage layer never enumerates.
const CORRUPT_BACKUP_KEY_PREFIX: &str = "corrupt-backup:";

fn corrupt_backup_key(key: &str) -> String {
    format!("{CORRUPT_BACKUP_KEY_PREFIX}{key}")
}

/// Preserves `raw` under the backup key for `key`, best effort: a failed
/// quarantine never masks the read error that triggered it.
async fn quarantine_corrupt_value(key: &str, raw: &str) {
    if key.starts_with(CORRUPT_BACKUP_KEY_PREFIX) {
        return;
    }
    let conn = match get_db_conn().await {
        Ok(conn) => conn,
        Err(error) => {
            tracing::warn!(key, %error, "could not quarantine corrupt storage value");
            return;
        }
    };
    if let Err(error) = conn
        .execute(
            "INSERT INTO core_storage (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (corrupt_backup_key(key), raw.to_owned()),
        )
        .await
    {
        tracing::warn!(key, %error, "failed to quarantine corrupt storage value");
    }
}

/// Serializes a parsed value for quarantine. Profile secrets are replaced
/// with their vault sentinels first: a shape-corrupt profile value here is
/// the *hydrated* form (plaintext auth/master keys), and the backup copy
/// must never write those secrets back to disk in plaintext.
fn value_for_quarantine(key: &str, value: &serde_json::Value) -> String {
    if key == PROFILE_PIN_STORAGE_KEY {
        let mut redacted = value.clone();
        if let Some(slot) = redacted.get_mut("hash") {
            *slot = serde_json::Value::String(PROFILE_PIN_HASH_SENTINEL.to_owned());
        }
        serde_json::to_string(&redacted).unwrap_or_default()
    } else if key == PROFILE_STORAGE_KEY {
        let mut redacted = value.clone();
        if let Some(slot) = profile_auth_key(&mut redacted) {
            *slot = serde_json::Value::String(AUTH_VAULT_SENTINEL.to_owned());
        }
        if let Some(slot) = profile_master_key(&mut redacted) {
            *slot = serde_json::Value::String(MASTER_KEY_VAULT_SENTINEL.to_owned());
        }
        serde_json::to_string(&redacted).unwrap_or_default()
    } else {
        serde_json::to_string(value).unwrap_or_default()
    }
}

async fn quarantine_corrupt_json_value(key: &str, value: &serde_json::Value) {
    quarantine_corrupt_value(key, &value_for_quarantine(key, value)).await;
}

/// Quarantines an unparsable raw row. The profile-PIN row is never
/// copied verbatim (its hash is a PIN verifier); a fixed redacted
/// placeholder stands in for it.
async fn quarantine_corrupt_raw_value(key: &str, raw: &str) {
    if key == PROFILE_PIN_STORAGE_KEY {
        let placeholder = format!("{{\"hash\":\"{PROFILE_PIN_HASH_SENTINEL}\"}}");
        quarantine_corrupt_value(key, &placeholder).await;
    } else {
        quarantine_corrupt_value(key, raw).await;
    }
}

/// Deserializes a stored JSON value as `T`. On failure the raw value is
/// quarantined first (see [`quarantine_corrupt_value`]) so the corrupt row
/// survives the default-value overwrite a failed startup read leads to.
async fn deserialize_stored_value<T>(key: &str, json: serde_json::Value) -> Result<T, EnvError>
where
    T: for<'de> Deserialize<'de>,
{
    // Borrowed deserialize: cloning the whole `Value` tree just to hand
    // it to `from_value` cost milliseconds on MB-scale buckets, and the
    // owned tree is only needed again on the quarantine error path.
    match T::deserialize(&json) {
        Ok(value) => Ok(value),
        Err(error) => {
            quarantine_corrupt_json_value(key, &json).await;
            Err(EnvError::Serde(error.to_string()))
        }
    }
}

async fn query_storage_value(key: &str) -> Result<Option<String>, EnvError> {
    let conn = get_db_conn().await?;
    let mut rows = conn
        .query("SELECT value FROM core_storage WHERE key = ?", [key])
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?;
    let value = rows
        .next()
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?
        .map(|row| row.get::<String>(0))
        .transpose()
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?;
    drop(rows);
    Ok(value)
}

async fn read_profile_storage_json(key: &str) -> Result<Option<serde_json::Value>, EnvError> {
    read_profile_storage_json_with(key, credential_store().as_ref()).await
}

async fn read_profile_storage_json_with(
    key: &str,
    store: &dyn credential_store::CredentialStore,
) -> Result<Option<serde_json::Value>, EnvError> {
    if key != PROFILE_STORAGE_KEY {
        let Some(value) = query_storage_value(key).await? else {
            return Ok(None);
        };
        return match serde_json::from_str(&value) {
            Ok(parsed) => Ok(Some(parsed)),
            Err(error) => {
                quarantine_corrupt_raw_value(key, &value).await;
                Err(EnvError::Serde(error.to_string()))
            }
        };
    }

    // Serialize against profile writes and plaintext migrations (both take
    // this lock), but release the database operation guard before awaiting
    // the credential store so unrelated work (e.g. HTTP cache reads) is not
    // blocked behind a vault prompt.
    let _credential_guard = profile_credential_lock().lock().await;
    let Some(value) = query_storage_value(key).await? else {
        return Ok(None);
    };
    let mut raw: serde_json::Value = match serde_json::from_str(&value) {
        Ok(parsed) => parsed,
        Err(error) => {
            // A profile value that fails to parse cannot be securely
            // redacted (its
            // auth/master secrets may be present in plaintext), so it
            // is not copied verbatim into the backup row. Shape-corrupt
            // values that do parse are quarantined with their secret
            // slots replaced by vault sentinels instead.
            return Err(EnvError::Serde(error.to_string()));
        }
    };
    // A missing auth credential (vault reset) reads as signed-out:
    // the stored row is preserved for recovery, but startup must not
    // brick on a session that can never be used again. Locked or
    // unavailable vaults still error above.
    if !verify_vault_generation(store, &raw).await? {
        return Ok(None);
    }
    if !rehydrate_profile_from_vault_with(store, &mut raw).await? {
        return Ok(None);
    }
    Ok(Some(raw))
}

/// Ensures upstream storage schema migrations have run (or are safely
/// stamped) before profile storage is read at startup.
///
/// Serializes concurrent `ensure_storage_schema_current` callers: the
/// upstream migration chain is a get/mutate/set sequence per step, and two
/// interleaved chains could stamp and mutate over each other.
static SCHEMA_ENSURE_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

async fn storage_has_any_row() -> Result<bool, EnvError> {
    let conn = get_db_conn().await?;
    let mut rows = conn
        .query("SELECT 1 FROM core_storage LIMIT 1", ())
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?;
    let exists = rows
        .next()
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?
        .is_some();
    drop(rows);
    Ok(exists)
}

/// Desktop builds historically never recorded `schema_version`, even
/// though stored buckets were written by current `stremio-core`.
/// Running the full upstream chain against such data would be wrong:
/// the v1 step deletes the profile and library buckets. So a missing
/// or zero version with *any* stored bucket is stamped at the current
/// version (checking only the profile would wipe a library whose
/// profile row is absent — e.g. after a partial restore), while a
/// genuinely older stamped version runs the upstream migration chain
/// and a fresh install (no rows at all) runs it too.
///
/// # Errors
///
/// Returns an error if storage cannot be read or migrated.
pub async fn ensure_storage_schema_current() -> Result<(), EnvError> {
    let _guard = SCHEMA_ENSURE_LOCK.lock().await;
    ensure_storage_schema_current_inner().await
}

async fn ensure_storage_schema_current_inner() -> Result<(), EnvError> {
    use stremio_core::constants::{SCHEMA_VERSION, SCHEMA_VERSION_STORAGE_KEY};

    let version = DesktopEnv::get_storage::<u32>(SCHEMA_VERSION_STORAGE_KEY).await?;
    match version {
        Some(version) if version > SCHEMA_VERSION => Err(EnvError::StorageSchemaVersionDowngrade(
            version,
            SCHEMA_VERSION,
        )),
        Some(version) if version >= SCHEMA_VERSION => Ok(()),
        Some(version) if version > 0 => DesktopEnv::migrate_storage_schema().await,
        _ => {
            // Raw existence only: deserializing buckets here would
            // hydrate the profile from the credential vault (and could
            // fail on a locked vault) just to decide the stamp.
            if storage_has_any_row().await? {
                DesktopEnv::set_storage(SCHEMA_VERSION_STORAGE_KEY, Some(&SCHEMA_VERSION)).await
            } else {
                DesktopEnv::migrate_storage_schema().await
            }
        }
    }
}

/// Reads and deserializes a key from the single account storage scope.
///
/// # Errors
///
/// Returns an error if the database query, vault rehydration, or JSON deserialization fails.
pub async fn get_profile_storage<T: for<'de> Deserialize<'de> + Send + 'static>(
    key: &str,
) -> Result<Option<T>, EnvError> {
    if key == PROFILE_STORAGE_KEY {
        // The profile value must round-trip through a `Value` tree: vault
        // rehydration mutates auth/master slots in place before the typed
        // read, and shape-corrupt profiles are quarantined sentinel-redacted.
        let Some(json) = read_profile_storage_json(key).await? else {
            return Ok(None);
        };
        return deserialize_stored_value(key, json).await.map(Some);
    }
    // Every other bucket (library, streams, ctx, ...) skips the generic
    // `Value` tree entirely: parsing to `Value`, cloning it, and converting
    // again measured several times slower than a direct typed read on
    // MB-scale buckets. Corruption quarantine preserves the raw row
    // verbatim, exactly as the syntax-error path always did.
    let Some(raw) = query_storage_value(key).await? else {
        return Ok(None);
    };
    match serde_json::from_str(&raw) {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            quarantine_corrupt_raw_value(key, &raw).await;
            Err(EnvError::Serde(error.to_string()))
        }
    }
}

/// Serializes and writes (or deletes when `value` is `None`) a key in
/// the single account storage scope.
///
/// # Errors
///
/// Returns an error if JSON serialization, vault storage, or database persistence fails.
pub async fn set_profile_storage<T: Serialize>(
    key: &str,
    value: Option<&T>,
) -> Result<(), EnvError> {
    if key == PROFILE_STORAGE_KEY {
        // The profile write needs the `Value` tree for vault sentinel
        // surgery (see `set_profile_storage_json_with`).
        let value_json = match value {
            Some(v) => Some(serde_json::to_value(v).map_err(|e| EnvError::Serde(e.to_string()))?),
            None => None,
        };
        return set_profile_storage_json(key, value_json).await;
    }
    // Non-profile buckets serialize straight to the stored string: the
    // `to_value` + `to_string` double pass measured several times slower
    // than direct serialization on MB-scale buckets.
    let raw = match value {
        Some(v) => Some(serde_json::to_string(v).map_err(|e| EnvError::Serde(e.to_string()))?),
        None => None,
    };
    set_storage_string(key, raw).await
}

/// Writes (or deletes) a non-profile storage row from an already
/// serialized JSON string, skipping the `Value` tree.
async fn set_storage_string(key: &str, value: Option<String>) -> Result<(), EnvError> {
    let conn = get_db_conn().await?;
    execute_storage_write(&conn, key, value).await
}

async fn execute_storage_write(
    conn: &turso::Connection,
    key: &str,
    value: Option<String>,
) -> Result<(), EnvError> {
    match value {
        Some(val) => {
            conn.execute(
                "INSERT INTO core_storage (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                (key, val),
            )
            .await
            .map_err(|e| EnvError::StorageWriteError(e.to_string()))?;
        }
        None => {
            conn.execute("DELETE FROM core_storage WHERE key = ?", [key])
                .await
                .map_err(|e| EnvError::StorageWriteError(e.to_string()))?;
        }
    }
    Ok(())
}

async fn set_profile_storage_json(
    key: &str,
    value_json: Option<serde_json::Value>,
) -> Result<(), EnvError> {
    set_profile_storage_json_with(credential_store().as_ref(), key, value_json).await
}

async fn set_profile_storage_json_with(
    store: &dyn credential_store::CredentialStore,
    key: &str,
    value_json: Option<serde_json::Value>,
) -> Result<(), EnvError> {
    if key == PROFILE_STORAGE_KEY {
        // Serialize vault and database work for the profile credentials without holding the
        // database operation lock while the credential store is awaited.
        let _credential_guard = profile_credential_lock().lock().await;
        drop(get_db_conn().await?);
        if let Some(mut value) = value_json {
            // SQLite and the OS keyring cannot commit atomically. Snapshot
            // both slots before writing and restore them on failure so auth
            // and master key stay on one generation. A hard crash can still
            // split them; the credential lock serializes writers, and no DB
            // lock is held across vault awaits.
            let previous_auth = snapshot_secret_slot(store, auth_vault_reference()).await?;
            let previous_master = snapshot_secret_slot(store, master_key_vault_reference()).await?;
            let previous_generation =
                snapshot_secret_slot(store, generation_vault_reference()).await?;
            if try_write_profile_without_vault_mutation(
                &mut value,
                key,
                previous_auth.as_ref(),
                previous_master.as_ref(),
                previous_generation.as_ref(),
            )
            .await?
            {
                return Ok(());
            }
            if let Err(error) = write_profile_secrets(store, &mut value).await {
                restore_secret_slots(store, previous_auth, previous_master, previous_generation)
                    .await;
                return Err(error);
            }
            let generation = next_vault_generation();
            if let Err(error) = store
                .put(
                    &generation_vault_reference(),
                    credential_store::SecretKind::StremioAuth,
                    credential_store::SecretValue::new(generation.as_bytes().to_vec()),
                )
                .await
                .map_err(|error| credential_error("store profile credential generation", &error))
            {
                restore_secret_slots(store, previous_auth, previous_master, previous_generation)
                    .await;
                return Err(error);
            }
            let conn = match get_db_conn().await {
                Ok(conn) => conn,
                Err(error) => {
                    restore_secret_slots(
                        store,
                        previous_auth,
                        previous_master,
                        previous_generation,
                    )
                    .await;
                    return Err(error);
                }
            };
            if let Err(error) =
                write_profile_storage_row_with_generation(&conn, key, value, &generation).await
            {
                // Release the DB connection guard before awaiting the
                // vault rollback, so unrelated DB reads are not blocked
                // behind the credential store (same rule as the deletion
                // branch below).
                drop(conn);
                restore_secret_slots(store, previous_auth, previous_master, previous_generation)
                    .await;
                return Err(error);
            }
            return Ok(());
        }
        // Deletion commits the row removal first: a vault failure
        // afterwards only orphans secrets (retriable by deleting
        // again), never a row pointing at missing credentials.
        let conn = get_db_conn().await?;
        write_profile_storage_row(&conn, key, None).await?;
        let _ = execute_storage_write(&conn, PROFILE_VAULT_GENERATION_KEY, None).await;
        drop(conn);
        delete_profile_secrets(store).await?;
        if let Some(legacy_id) = legacy_active_profile_id().await
            && let Ok(legacy_reference) = legacy_vault_reference(&legacy_id)
        {
            let _ = store.delete(&legacy_reference).await;
        }
        return Ok(());
    }

    let conn = get_db_conn().await?;
    write_profile_storage_row(&conn, key, value_json).await
}

async fn write_profile_storage_row(
    conn: &turso::Connection,
    key: &str,
    value_json: Option<serde_json::Value>,
) -> Result<(), EnvError> {
    let val = match value_json {
        Some(value) => Some(
            serde_json::to_string(&value).map_err(|error| EnvError::Serde(error.to_string()))?,
        ),
        None => None,
    };
    execute_storage_write(conn, key, val).await
}

async fn write_profile_storage_row_with_generation(
    conn: &turso::Connection,
    key: &str,
    value_json: serde_json::Value,
    generation: &str,
) -> Result<(), EnvError> {
    let val =
        serde_json::to_string(&value_json).map_err(|error| EnvError::Serde(error.to_string()))?;
    conn.execute(
        "INSERT INTO core_storage (key, value) VALUES (?, ?), (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        (key, val, PROFILE_VAULT_GENERATION_KEY, generation),
    )
    .await
    .map_err(|error| EnvError::StorageWriteError(error.to_string()))?;
    Ok(())
}

async fn try_write_profile_without_vault_mutation(
    value: &mut serde_json::Value,
    key: &str,
    previous_auth: Option<&credential_store::SecretValue>,
    previous_master: Option<&credential_store::SecretValue>,
    previous_generation: Option<&credential_store::SecretValue>,
) -> Result<bool, EnvError> {
    let Some(prev_gen) = previous_generation else {
        return Ok(false);
    };
    let auth_matches = secret_slot_matches(
        value.get("auth").and_then(|auth| auth.get("key")),
        AUTH_VAULT_SENTINEL,
        previous_auth,
    )?;
    let master_matches = secret_slot_matches(
        value.get("masterKey").filter(|v| !v.is_null()),
        MASTER_KEY_VAULT_SENTINEL,
        previous_master,
    )?;
    if !auth_matches || !master_matches {
        return Ok(false);
    }
    let conn = get_db_conn().await?;
    let mut rows = conn
        .query(
            "SELECT value FROM core_storage WHERE key = ?",
            [PROFILE_VAULT_GENERATION_KEY],
        )
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?;
    let db_gen = rows
        .next()
        .await
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?
        .map(|row| row.get::<String>(0))
        .transpose()
        .map_err(|error| EnvError::StorageReadError(error.to_string()))?;
    drop(rows);
    if db_gen.as_deref().map(str::as_bytes) != Some(prev_gen.expose()) {
        return Ok(false);
    }
    if let Some(auth_key) = profile_auth_key(value) {
        *auth_key = serde_json::Value::String(AUTH_VAULT_SENTINEL.to_owned());
    }
    if let Some(master_key) = profile_master_key(value) {
        *master_key = serde_json::Value::String(MASTER_KEY_VAULT_SENTINEL.to_owned());
    }
    let val = serde_json::to_string(value).map_err(|error| EnvError::Serde(error.to_string()))?;
    execute_storage_write(&conn, key, Some(val)).await?;
    Ok(true)
}

fn secret_slot_matches(
    slot: Option<&serde_json::Value>,
    sentinel: &str,
    previous: Option<&credential_store::SecretValue>,
) -> Result<bool, EnvError> {
    match (slot, previous) {
        (Some(value), Some(_)) if value.as_str() == Some(sentinel) => Ok(true),
        (Some(value), Some(prev)) => {
            let encoded =
                serde_json::to_vec(value).map_err(|error| EnvError::Serde(error.to_string()))?;
            Ok(encoded.as_slice() == prev.expose())
        }
        (None, None) => Ok(true),
        _ => Ok(false),
    }
}

fn credential_store() -> &'static Arc<dyn credential_store::CredentialStore> {
    CREDENTIAL_STORE.get_or_init(credential_store::selected_store)
}

fn profile_auth_key(value: &mut serde_json::Value) -> Option<&mut serde_json::Value> {
    value
        .as_object_mut()?
        .get_mut("auth")?
        .as_object_mut()?
        .get_mut("key")
}

fn credential_error(operation: &str, error: &credential_store::CredentialError) -> EnvError {
    let message = match error {
        credential_store::CredentialError::Missing => "profile credential is missing",
        credential_store::CredentialError::Locked => "operating-system credential vault is locked",
        credential_store::CredentialError::Unavailable => {
            "operating-system credential vault is unavailable"
        }
        _ => "operating-system credential vault operation failed",
    };
    EnvError::Other(format!("{operation}: {message}"))
}

fn auth_vault_reference() -> credential_store::CredentialRef {
    credential_store::CredentialRef::stremio_auth_account()
}

fn master_key_vault_reference() -> credential_store::CredentialRef {
    credential_store::CredentialRef::stremio_master_key()
}

fn generation_vault_reference() -> credential_store::CredentialRef {
    credential_store::CredentialRef::stremio_auth_generation()
}

fn next_vault_generation() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{nanos}-{}-{seq}", std::process::id())
}

/// Legacy per-local-profile vault reference, used only to migrate
/// credentials written before the single-account storage scope.
fn legacy_vault_reference(profile_id: &str) -> Result<credential_store::CredentialRef, EnvError> {
    credential_store::CredentialRef::stremio_auth(profile_id)
        .map_err(|error| credential_error("credential reference", &error))
}

fn profile_master_key(value: &mut serde_json::Value) -> Option<&mut serde_json::Value> {
    let master_key = value.as_object_mut()?.get_mut("masterKey")?;
    if master_key.is_null() {
        None
    } else {
        Some(master_key)
    }
}

static PROFILE_CREDENTIAL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn profile_credential_lock() -> &'static tokio::sync::Mutex<()> {
    &PROFILE_CREDENTIAL_LOCK
}

async fn delete_profile_secrets(
    store: &dyn credential_store::CredentialStore,
) -> Result<(), EnvError> {
    // Master key first, then auth, attempting every slot: callers
    // delete the profile row before this runs, so a failure here only
    // orphans entries instead of leaving a row bound to missing
    // credentials.
    let mut first_error: Option<EnvError> = None;
    for reference in [
        master_key_vault_reference(),
        auth_vault_reference(),
        generation_vault_reference(),
    ] {
        match store.delete(&reference).await {
            Ok(()) | Err(credential_store::CredentialError::Missing) => {}
            Err(error) => {
                first_error
                    .get_or_insert_with(|| credential_error("delete profile credential", &error));
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Writes both profile secret slots directly to their live vault
/// entries and rewrites the slots in `value` to their sentinels.
async fn write_profile_secrets(
    store: &dyn credential_store::CredentialStore,
    value: &mut serde_json::Value,
) -> Result<(), EnvError> {
    write_secret_slot(
        store,
        auth_vault_reference(),
        profile_auth_key(value),
        AUTH_VAULT_SENTINEL,
        "store profile credential",
    )
    .await?;
    write_secret_slot(
        store,
        master_key_vault_reference(),
        profile_master_key(value),
        MASTER_KEY_VAULT_SENTINEL,
        "store profile master key",
    )
    .await
}

/// Writes one secret slot to its live vault entry (or deletes the
/// entry for an absent slot) and replaces the slot with `sentinel`.
/// A slot already holding the sentinel keeps its live entry.
async fn write_secret_slot(
    store: &dyn credential_store::CredentialStore,
    reference: credential_store::CredentialRef,
    slot: Option<&mut serde_json::Value>,
    sentinel: &str,
    operation: &str,
) -> Result<(), EnvError> {
    match slot {
        Some(slot_value) if slot_value.as_str() == Some(sentinel) => Ok(()),
        Some(slot_value) => {
            let secret = serde_json::to_vec(slot_value)
                .map_err(|error| EnvError::Serde(error.to_string()))?;
            store
                .put(
                    &reference,
                    credential_store::SecretKind::StremioAuth,
                    credential_store::SecretValue::new(secret),
                )
                .await
                .map_err(|error| credential_error(operation, &error))?;
            *slot_value = serde_json::Value::String(sentinel.to_owned());
            Ok(())
        }
        None => match store.delete(&reference).await {
            Ok(()) | Err(credential_store::CredentialError::Missing) => Ok(()),
            Err(error) => Err(credential_error("delete profile credential", &error)),
        },
    }
}

/// Reads one vault slot for rollback purposes: `Ok(None)` means the slot
/// was absent, other errors abort the write before anything is mutated.
async fn snapshot_secret_slot(
    store: &dyn credential_store::CredentialStore,
    reference: credential_store::CredentialRef,
) -> Result<Option<credential_store::SecretValue>, EnvError> {
    match store.get(&reference).await {
        Ok(secret) => Ok(Some(secret)),
        Err(credential_store::CredentialError::Missing) => Ok(None),
        Err(error) => Err(credential_error("read profile credential", &error)),
    }
}

/// Best-effort restoration of both vault slots after a failed profile
/// write. Runs under the profile credential lock, so readers never observe
/// the intermediate state.
async fn restore_secret_slots(
    store: &dyn credential_store::CredentialStore,
    previous_auth: Option<credential_store::SecretValue>,
    previous_master: Option<credential_store::SecretValue>,
    previous_generation: Option<credential_store::SecretValue>,
) {
    for (reference, previous) in [
        (auth_vault_reference(), previous_auth),
        (master_key_vault_reference(), previous_master),
        (generation_vault_reference(), previous_generation),
    ] {
        let result = match previous {
            Some(secret) => {
                store
                    .put(
                        &reference,
                        credential_store::SecretKind::StremioAuth,
                        secret,
                    )
                    .await
            }
            None => store.delete(&reference).await,
        };
        if let Err(error) = result {
            // A failed rollback can leave the vault holding a split
            // credential pair, so this is an error, not routine noise.
            tracing::error!(
                "Failed to restore profile credential slot after failed write: {:?}",
                error
            );
        }
    }
}

#[cfg(test)]
async fn prepare_profile_for_storage(
    store: &dyn credential_store::CredentialStore,
    value: &mut serde_json::Value,
) -> Result<(), EnvError> {
    write_profile_secrets(store, value).await
}

/// Reads the active local profile id recorded by pre-migration builds,
/// if the legacy `app_state` table is present.
async fn legacy_active_profile_id() -> Option<String> {
    let conn = get_db_conn().await.ok()?;
    let mut rows = conn
        .query(
            "SELECT value FROM app_state WHERE key = 'active_profile_id'",
            (),
        )
        .await
        .ok()?;
    let value = rows
        .next()
        .await
        .ok()
        .flatten()
        .and_then(|row| row.get::<String>(0).ok());
    drop(rows);
    value
}

/// Gets the account auth secret, falling back to the active legacy
/// per-local-profile vault entry (and copying it forward) when the
/// single-account entry has not been written yet. `Missing` is
/// propagated distinctly so the caller can degrade a lost vault entry
/// (keyring reset) to signed-out instead of failing startup; other
/// errors (locked vault, unavailable service) stay errors.
async fn get_auth_secret(
    store: &dyn credential_store::CredentialStore,
) -> Result<credential_store::SecretValue, credential_store::CredentialError> {
    let reference = auth_vault_reference();
    match store.get(&reference).await {
        Ok(secret) => Ok(secret),
        Err(credential_store::CredentialError::Missing) => {
            let Some(legacy_id) = legacy_active_profile_id().await else {
                return Err(credential_store::CredentialError::Missing);
            };
            // A malformed legacy id (injection characters) can never
            // name a readable entry; treat it as missing.
            let Ok(legacy_reference) = legacy_vault_reference(&legacy_id) else {
                return Err(credential_store::CredentialError::Missing);
            };
            let secret = store.get(&legacy_reference).await?;
            store
                .put(
                    &reference,
                    credential_store::SecretKind::StremioAuth,
                    credential_store::SecretValue::new(secret.expose().to_vec()),
                )
                .await?;
            Ok(secret)
        }
        Err(error) => Err(error),
    }
}

/// Rehydrates a profile value from `store`. Callers must hold
/// `profile_credential_lock()` so the vault wait and any migration write stay
/// ordered against profile writes; no database guard is held across the wait.
///
/// Returns `false` when the auth credential is specifically missing
/// from the vault (keyring reset): the caller then treats the stored
/// profile as absent (signed-out) while preserving the row untouched,
/// so restoring the vault entry recovers the session. A missing
/// *master* credential only degrades that slot to absent — the active
/// session stays usable. Locked/unavailable vaults remain errors.
async fn verify_vault_generation(
    store: &dyn credential_store::CredentialStore,
    raw: &serde_json::Value,
) -> Result<bool, EnvError> {
    let uses_auth_sentinel = raw
        .get("auth")
        .and_then(|auth| auth.get("key"))
        .and_then(serde_json::Value::as_str)
        == Some(AUTH_VAULT_SENTINEL);
    let uses_master_sentinel =
        raw.get("masterKey").and_then(serde_json::Value::as_str) == Some(MASTER_KEY_VAULT_SENTINEL);
    if !uses_auth_sentinel && !uses_master_sentinel {
        return Ok(true);
    }
    let Some(expected_generation) = query_storage_value(PROFILE_VAULT_GENERATION_KEY).await? else {
        return Ok(true);
    };
    match store.get(&generation_vault_reference()).await {
        Ok(actual) if actual.expose() == expected_generation.as_bytes() => Ok(true),
        Ok(_) | Err(credential_store::CredentialError::Missing) => {
            tracing::warn!(
                "profile credential generation does not match stored profile; treating profile as signed out"
            );
            Ok(false)
        }
        Err(error) => Err(credential_error(
            "read profile credential generation",
            &error,
        )),
    }
}

async fn rehydrate_profile_from_vault_with(
    store: &dyn credential_store::CredentialStore,
    raw: &mut serde_json::Value,
) -> Result<bool, EnvError> {
    // Capture plaintext slots before sentinel hydration: secrets just
    // restored from the vault look plaintext too, but only slots that
    // were plaintext in storage need the one-time migration below.
    let auth_plaintext = profile_auth_key(raw)
        .filter(|key| key.as_str() != Some(AUTH_VAULT_SENTINEL))
        .map(|key| key.clone());
    let master_plaintext = profile_master_key(raw)
        .filter(|key| key.as_str() != Some(MASTER_KEY_VAULT_SENTINEL))
        .map(|key| key.clone());

    if let Some(key) = profile_auth_key(raw)
        && key.as_str() == Some(AUTH_VAULT_SENTINEL)
    {
        match get_auth_secret(store).await {
            Ok(secret) => {
                *key = serde_json::from_slice(secret.expose())
                    .map_err(|error| EnvError::Serde(error.to_string()))?;
            }
            Err(credential_store::CredentialError::Missing) => {
                tracing::warn!(
                    "profile auth credential missing from the OS vault; treating the profile as signed out"
                );
                return Ok(false);
            }
            Err(error) => return Err(credential_error("read profile credential", &error)),
        }
    }
    if let Some(key) = profile_master_key(raw)
        && key.as_str() == Some(MASTER_KEY_VAULT_SENTINEL)
    {
        let reference = master_key_vault_reference();
        match store.get(&reference).await {
            Ok(secret) => {
                *key = serde_json::from_slice(secret.expose())
                    .map_err(|error| EnvError::Serde(error.to_string()))?;
            }
            Err(credential_store::CredentialError::Missing) => {
                tracing::warn!(
                    "profile master credential missing from the OS vault; clearing the master-key slot"
                );
                *key = serde_json::Value::Null;
            }
            Err(error) => {
                return Err(credential_error("read profile master key", &error));
            }
        }
    }

    if auth_plaintext.is_some() || master_plaintext.is_some() {
        migrate_plaintext_profile_slots(
            store,
            raw,
            auth_plaintext.as_ref(),
            master_plaintext.as_ref(),
        )
        .await?;
    }
    Ok(true)
}

async fn migrate_plaintext_profile_slots(
    store: &dyn credential_store::CredentialStore,
    raw: &serde_json::Value,
    auth_plaintext: Option<&serde_json::Value>,
    master_plaintext: Option<&serde_json::Value>,
) -> Result<(), EnvError> {
    if let Some(plaintext) = auth_plaintext {
        let secret =
            serde_json::to_vec(plaintext).map_err(|error| EnvError::Serde(error.to_string()))?;
        store
            .put(
                &auth_vault_reference(),
                credential_store::SecretKind::StremioAuth,
                credential_store::SecretValue::new(secret),
            )
            .await
            .map_err(|error| credential_error("migrate profile credential", &error))?;
    }
    if let Some(plaintext) = master_plaintext {
        let secret =
            serde_json::to_vec(plaintext).map_err(|error| EnvError::Serde(error.to_string()))?;
        store
            .put(
                &master_key_vault_reference(),
                credential_store::SecretKind::StremioAuth,
                credential_store::SecretValue::new(secret),
            )
            .await
            .map_err(|error| credential_error("migrate profile master key", &error))?;
    }
    let generation = next_vault_generation();
    store
        .put(
            &generation_vault_reference(),
            credential_store::SecretKind::StremioAuth,
            credential_store::SecretValue::new(generation.as_bytes().to_vec()),
        )
        .await
        .map_err(|error| credential_error("migrate profile credential generation", &error))?;
    // Redact a copy for the stored row; `raw` keeps the original
    // hydrated plaintext values for the caller. Mutating `raw` here
    // would also clobber a slot that was only hydrated from the vault
    // (its plaintext was never captured above) with its sentinel.
    let mut redacted_value = raw.clone();
    if let Some(key) = profile_auth_key(&mut redacted_value) {
        *key = serde_json::Value::String(AUTH_VAULT_SENTINEL.to_owned());
    }
    if let Some(key) = profile_master_key(&mut redacted_value) {
        *key = serde_json::Value::String(MASTER_KEY_VAULT_SENTINEL.to_owned());
    }
    let redacted = serde_json::to_string(&redacted_value)
        .map_err(|error| EnvError::Serde(error.to_string()))?;
    let mut conn = get_db_conn().await?;
    let transaction = conn
        .transaction()
        .await
        .map_err(|error| EnvError::StorageWriteError(error.to_string()))?;
    transaction
        .execute(
            "UPDATE core_storage SET value = ? WHERE key = ?",
            (redacted, PROFILE_STORAGE_KEY),
        )
        .await
        .map_err(|error| EnvError::StorageWriteError(error.to_string()))?;
    transaction
        .execute(
            "INSERT INTO core_storage (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (PROFILE_VAULT_GENERATION_KEY, generation),
        )
        .await
        .map_err(|error| EnvError::StorageWriteError(error.to_string()))?;
    transaction
        .commit()
        .await
        .map_err(|error| EnvError::StorageWriteError(error.to_string()))?;
    Ok(())
}

/// Whether `uri` names the embedded streaming server itself: plain
/// HTTP on a loopback host at the embedded server's bound port (the
/// default port before the server has bound). Every other loopback
/// authority (e.g. a locally served addon at `127.0.0.1:8080`) is a
/// different server and must be reached over HTTP.
#[cfg(feature = "in-process")]
fn is_embedded_server_uri(uri: &http::Uri) -> bool {
    let embedded_port = stream_server::GLOBAL_STATE
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.http_addr.port()))
        .unwrap_or(stream_server::DEFAULT_HTTP_PORT);
    uri.scheme_str() == Some("http")
        && matches!(
            uri.host(),
            Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
        )
        && uri.port_u16() == Some(embedded_port)
}

#[cfg(feature = "in-process")]
fn in_process_router() -> Result<axum::Router, EnvError> {
    let generation = stream_server::global_state_generation();
    if let Ok(guard) = IN_PROCESS_ROUTER.read()
        && let Some((cached_gen, router)) = guard.as_ref()
        && *cached_gen == generation
    {
        return Ok(router.clone());
    }

    let (generation, app_state) = {
        let guard = stream_server::GLOBAL_STATE
            .read()
            .map_err(|e| EnvError::Other(format!("Failed to read GLOBAL_STATE lock: {e}")))?;
        let generation = stream_server::global_state_generation();
        let Some(app_state) = guard.clone() else {
            drop(guard);
            if let Ok(mut cache) = IN_PROCESS_ROUTER.write() {
                *cache = None;
            }
            return Err(EnvError::Other(
                "stream-server AppState is not initialized".to_owned(),
            ));
        };
        (generation, app_state)
    };
    let router = stream_server::build_router(app_state);
    if let Ok(mut cache) = IN_PROCESS_ROUTER.write() {
        *cache = Some((generation, router.clone()));
    }
    Ok(router)
}

/// Returned when a database is installed after core storage has already
/// initialized its database handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DatabaseAlreadyInstalled;

impl std::fmt::Display for DatabaseAlreadyInstalled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("core database is already installed")
    }
}

impl std::error::Error for DatabaseAlreadyInstalled {}

/// Shares the application's Turso database and its internal connection pool
/// with the Stremio core storage environment.
///
/// # Errors
///
/// Returns [`DatabaseAlreadyInstalled`] if a database was already installed.
pub fn install_database(database: turso::Database) -> Result<(), DatabaseAlreadyInstalled> {
    let mut slot = DB
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.is_some() {
        return Err(DatabaseAlreadyInstalled);
    }
    *slot = Some(database);
    Ok(())
}

pub(crate) struct DbConnectionGuard {
    // Serialize operations on the shared Turso connection; cloned Connection handles fail
    // concurrently with "concurrent use forbidden".
    _op_guard: tokio::sync::MutexGuard<'static, ()>,
    conn: turso::Connection,
}

impl Deref for DbConnectionGuard {
    type Target = turso::Connection;

    fn deref(&self) -> &Self::Target {
        &self.conn
    }
}

impl DerefMut for DbConnectionGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.conn
    }
}

pub(crate) async fn get_db_conn() -> Result<DbConnectionGuard, EnvError> {
    let op_guard = DB_CONNECTION_OP.lock().await;
    if let Some(conn) = read_database_slot(&DB_CONNECTION) {
        return Ok(DbConnectionGuard {
            _op_guard: op_guard,
            conn,
        });
    }

    let db = read_database_slot(&DB).ok_or_else(|| {
        EnvError::Other(
            "application database must be installed before core storage is used".to_owned(),
        )
    })?;
    let conn = db.connect().map_err(|e| EnvError::Other(e.to_string()))?;
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -10000;
         PRAGMA busy_timeout = 1000;",
    )
    .await
    .map_err(|e| EnvError::Other(e.to_string()))?;
    *DB_CONNECTION
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(conn.clone());

    Ok(DbConnectionGuard {
        _op_guard: op_guard,
        conn,
    })
}

fn read_database_slot<T: Clone>(slot: &RwLock<Option<T>>) -> Option<T> {
    slot.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Prevents new core-storage database work and releases its retained handles.
pub async fn shutdown_database() {
    let _credential_guard = profile_credential_lock().lock().await;
    let _op_guard = DB_CONNECTION_OP.lock().await;
    DB_CONNECTION
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    DB.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
}

/// Runs bounded age/LRU maintenance for the shared HTTP response cache.
///
/// # Errors
///
/// Returns an error if cache maintenance fails.
pub async fn maintain_http_cache() -> Result<(), EnvError> {
    http_cache::maintain().await.map_err(EnvError::Other)
}

impl Env for DesktopEnv {
    fn fetch<IN, OUT>(request: Request<IN>) -> TryEnvFuture<OUT>
    where
        IN: Serialize + Send + 'static,
        for<'de> OUT: Deserialize<'de> + Send + 'static,
    {
        #[cfg(feature = "in-process")]
        {
            let uri = request.uri().clone();
            let embedded = is_embedded_server_uri(&uri);
            if let Some(key) = embedded_ipc_key()
                && uri_carries_ipc_key(&uri, &key)
                && !embedded
            {
                return Box::pin(std::future::ready(Err(EnvError::Fetch(
                    "refused to send local downloader IPC key to a non-embedded server".to_owned(),
                ))));
            }
            if embedded {
                return Box::pin(Self::fetch_in_process(request));
            }
        }
        #[cfg(not(feature = "in-process"))]
        {
            if let Some(key) = embedded_ipc_key()
                && uri_carries_ipc_key(request.uri(), &key)
            {
                return Box::pin(std::future::ready(Err(EnvError::Fetch(
                    "refused to send local downloader IPC key over external HTTP".to_owned(),
                ))));
            }
        }

        Box::pin(Self::fetch_http(request))
    }

    fn get_storage<T: for<'de> Deserialize<'de> + Send + 'static>(
        key: &str,
    ) -> TryEnvFuture<Option<T>> {
        let key = key.to_owned();
        Box::pin(async move { get_profile_storage(&key).await })
    }

    fn set_storage<T: Serialize>(key: &str, value: Option<&T>) -> TryEnvFuture<()> {
        let key = key.to_owned();
        if key == PROFILE_STORAGE_KEY {
            // Profile writes need the `Value` tree for vault surgery.
            let value_json = match value {
                Some(v) => match serde_json::to_value(v) {
                    Ok(value) => Some(value),
                    Err(e) => {
                        return Box::pin(std::future::ready(Err(EnvError::Serde(e.to_string()))));
                    }
                },
                None => None,
            };
            return Box::pin(async move { set_profile_storage_json(&key, value_json).await });
        }
        // All other buckets serialize directly to the stored string,
        // skipping the `Value` tree (see `set_profile_storage`).
        let raw = match value {
            Some(v) => match serde_json::to_string(v) {
                Ok(raw) => Some(raw),
                Err(e) => return Box::pin(std::future::ready(Err(EnvError::Serde(e.to_string())))),
            },
            None => None,
        };
        Box::pin(async move { set_storage_string(&key, raw).await })
    }

    fn exec_concurrent<F: Future<Output = ()> + Send + 'static>(future: F) {
        spawn_on_runtime(future);
    }

    fn exec_sequential<F: Future<Output = ()> + Send + 'static>(future: F) {
        let future: SequentialFuture = Box::pin(future);
        match sequential_executor() {
            Some(sender) => {
                if let Err(future) = submit_sequential(&sender, future) {
                    tracing::error!(
                        "sequential core executor stopped; scheduling the pending effect directly"
                    );
                    spawn_on_runtime(future);
                }
            }
            None => {
                tracing::error!(
                    "cannot schedule sequential core future because no Tokio runtime is registered"
                );
            }
        }
    }

    fn now() -> DateTime<Utc> {
        Utc::now()
    }

    fn flush_analytics() -> EnvFuture<'static, ()> {
        Box::pin(std::future::ready(()))
    }

    fn client_info() -> ClientInfo {
        ClientInfo {
            platform: "desktop".to_owned(),
            os: Some(std::env::consts::OS.to_owned()),
            ..ClientInfo::default()
        }
    }

    fn analytics_context(
        _ctx: &Ctx,
        _streaming_server: &StreamingServer,
        _path: &str,
    ) -> serde_json::Value {
        serde_json::Value::Null
    }

    #[cfg(debug_assertions)]
    fn log(message: String) {
        tracing::info!("{}", redact_upstream_log_message(&message));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SequentialFuture, email_domain_for_log, http_error_message, opaque_id_tag, path_for_log,
        redact_upstream_log_message, run_sequential, sanitized_url_for_log, submit_sequential,
    };
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };

    static DATABASE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn sanitized_url_drops_userinfo_path_and_query() {
        assert_eq!(
            sanitized_url_for_log(
                "https://user:hunter2@addons.example:8443/KEY/manifest.json?token=x"
            ),
            "https://addons.example:8443/<redacted>"
        );
        assert_eq!(sanitized_url_for_log("not a url"), "<invalid-url>");
    }

    #[test]
    fn log_helpers_never_echo_raw_identifiers() {
        assert_eq!(
            path_for_log(std::path::Path::new("/home/alice/Movies/Film.mkv")),
            "Film.mkv"
        );
        assert_eq!(email_domain_for_log("alice@example.com"), "@example.com");
        assert_eq!(email_domain_for_log("alice"), "<invalid-email>");
        let tag = opaque_id_tag("user-12345");
        assert!(!tag.contains("user-12345"), "tag leaked the id: {tag}");
        assert_eq!(tag, opaque_id_tag("user-12345"));
        assert_ne!(tag, opaque_id_tag("user-99999"));
    }

    #[test]
    fn http_error_message_omits_body_content() {
        assert_eq!(
            http_error_message(503, 42),
            "HTTP 503 (error body 42 bytes, content redacted)"
        );
        assert_eq!(
            super::http_error_message_unknown_body_len(503),
            "HTTP 503 (error body length unknown, content redacted)"
        );
    }

    #[test]
    fn upstream_log_redaction_hides_sensitive_payloads() {
        let redacted = redact_upstream_log_message(
            "send_events_batch_to_api: EventsBatch { auth_key: \"sekrit\" }",
        );
        assert!(
            redacted.contains("redacted"),
            "expected redaction: {redacted}"
        );
        assert!(!redacted.contains("sekrit"), "secret leaked: {redacted}");
        assert_eq!(
            redact_upstream_log_message("plain upstream notice"),
            "plain upstream notice"
        );
    }

    #[tokio::test]
    async fn sequential_executor_awaits_each_effect_in_submission_order() {
        let (sender, receiver) = mpsc::sync_channel::<SequentialFuture>(2);
        let order = Arc::new(Mutex::new(Vec::new()));
        let handle = tokio::runtime::Handle::current();
        let worker = std::thread::spawn(move || run_sequential(&handle, &receiver));

        let first_order = Arc::clone(&order);
        assert!(
            sender
                .send(Box::pin(async move {
                    tokio::task::yield_now().await;
                    first_order.lock().unwrap().push(1);
                }))
                .is_ok()
        );
        let second_order = Arc::clone(&order);
        assert!(
            sender
                .send(Box::pin(async move {
                    second_order.lock().unwrap().push(2);
                }))
                .is_ok()
        );
        drop(sender);

        worker.join().unwrap();
        assert_eq!(*order.lock().unwrap(), vec![1, 2]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bounded_executor_blocks_the_third_producer_without_dropping_work() {
        let (sender, receiver) = mpsc::sync_channel::<SequentialFuture>(1);
        let handle = tokio::runtime::Handle::current();
        let worker = std::thread::spawn(move || run_sequential(&handle, &receiver));
        let (started_sender, started_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = tokio::sync::oneshot::channel();
        assert!(
            sender
                .send(Box::pin(async move {
                    started_sender.send(()).expect("started receiver");
                    release_receiver.await.expect("release");
                }))
                .is_ok()
        );
        started_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("first effect started");
        assert!(sender.send(Box::pin(async {})).is_ok());

        let third_sender = sender.clone();
        let (submitted_sender, submitted_receiver) = mpsc::sync_channel(0);
        let producer = std::thread::spawn(move || {
            assert!(submit_sequential(&third_sender, Box::pin(async {})).is_ok());
            submitted_sender.send(()).expect("submission receiver");
        });

        assert!(
            submitted_receiver
                .recv_timeout(Duration::from_millis(50))
                .is_err()
        );
        release_sender.send(()).expect("release worker");
        submitted_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("producer unblocked");
        producer.join().expect("producer");
        drop(sender);
        worker.join().expect("worker");
    }

    #[tokio::test]
    async fn stopped_worker_returns_the_effect_for_direct_runtime_fallback() {
        let (sender, receiver) = mpsc::sync_channel::<SequentialFuture>(1);
        drop(receiver);
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran_in_future = Arc::clone(&ran);
        let future = submit_sequential(
            &sender,
            Box::pin(async move {
                ran_in_future.store(true, std::sync::atomic::Ordering::SeqCst);
            }),
        )
        .expect_err("disconnected worker");

        future.await;
        assert!(ran.load(std::sync::atomic::Ordering::SeqCst));
    }

    // Runtime-lifecycle tests share DATABASE_TEST_LOCK with the async
    // database/cache tests: both groups install and replace the global
    // runtime/database, so running them concurrently can cancel work
    // another test still requires. These tests are synchronous, hence
    // blocking_lock on the same tokio mutex the async tests .await.
    #[test]
    fn clear_runtime_handle_cancels_in_flight_and_queued_effects_and_joins_worker() {
        let _guard = DATABASE_TEST_LOCK.blocking_lock();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");

        super::install_runtime_handle(runtime.handle().clone());
        let sender = super::sequential_executor().expect("installed sequential executor");

        let (started_tx, started_rx) = mpsc::sync_channel(0);
        let queued_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let queued_ran_flag = Arc::clone(&queued_ran);

        assert!(
            submit_sequential(
                &sender,
                Box::pin(async move {
                    let _ = started_tx.send(());
                    std::future::pending::<()>().await;
                }),
            )
            .is_ok(),
            "in-flight effect submitted"
        );

        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("in-flight effect started");

        assert!(
            submit_sequential(
                &sender,
                Box::pin(async move {
                    queued_ran_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }),
            )
            .is_ok(),
            "queued effect submitted"
        );

        super::clear_runtime_handle();

        assert!(
            !queued_ran.load(std::sync::atomic::Ordering::SeqCst),
            "queued effect from cleared session must not run"
        );
        assert!(
            submit_sequential(&sender, Box::pin(async {})).is_err(),
            "old sender must be disconnected after clear_runtime_handle"
        );
    }

    #[test]
    fn flush_sequential_executor_runs_after_queued_effects() {
        let _guard = DATABASE_TEST_LOCK.blocking_lock();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");

        super::install_runtime_handle(runtime.handle().clone());
        let sender = super::sequential_executor().expect("installed sequential executor");

        let effect_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let effect_flag = Arc::clone(&effect_ran);
        assert!(
            submit_sequential(
                &sender,
                Box::pin(async move {
                    effect_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }),
            )
            .is_ok(),
            "effect submitted"
        );

        runtime.block_on(super::flush_sequential_executor());

        assert!(
            effect_ran.load(std::sync::atomic::Ordering::SeqCst),
            "queued effect must have run before the flush barrier completed"
        );
        super::clear_runtime_handle();
    }

    #[test]
    fn install_runtime_handle_stops_previous_worker_before_starting_next() {
        let _guard = DATABASE_TEST_LOCK.blocking_lock();
        let first_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("first runtime");
        let second_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("second runtime");

        super::install_runtime_handle(first_runtime.handle().clone());
        let first_sender = super::sequential_executor().expect("first sequential executor");

        let (started_tx, started_rx) = mpsc::sync_channel(0);
        let stale_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stale_ran_flag = Arc::clone(&stale_ran);

        assert!(
            submit_sequential(
                &first_sender,
                Box::pin(async move {
                    let _ = started_tx.send(());
                    std::future::pending::<()>().await;
                }),
            )
            .is_ok(),
            "first session in-flight effect"
        );
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("first session effect started");
        assert!(
            submit_sequential(
                &first_sender,
                Box::pin(async move {
                    stale_ran_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }),
            )
            .is_ok(),
            "first session queued effect"
        );

        super::install_runtime_handle(second_runtime.handle().clone());

        assert!(
            !stale_ran.load(std::sync::atomic::Ordering::SeqCst),
            "stale effect from replaced session must not run"
        );
        assert!(
            submit_sequential(&first_sender, Box::pin(async {})).is_err(),
            "replaced session sender must be disconnected"
        );

        let second_sender = super::sequential_executor().expect("second sequential executor");
        let (done_tx, done_rx) = mpsc::sync_channel(0);
        assert!(
            submit_sequential(
                &second_sender,
                Box::pin(async move {
                    let _ = done_tx.send(());
                }),
            )
            .is_ok(),
            "second session effect submitted"
        );
        done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("second session effect completed");

        super::clear_runtime_handle();
    }

    #[test]
    fn logged_urls_hide_credentials_paths_and_queries() {
        let logged = sanitized_url_for_log(
            "https://user:secret@example.com/addon/token/manifest.json?auth=private",
        );

        assert_eq!(logged, "https://example.com/<redacted>");
        assert!(!logged.contains("secret") && !logged.contains("private"));
    }

    #[test]
    fn invalid_logged_urls_do_not_echo_input() {
        assert_eq!(
            sanitized_url_for_log("definitely not a URL"),
            "<invalid-url>"
        );
    }

    struct BlockingCredentialStore {
        inner: credential_store::MemoryCredentialStore,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    impl credential_store::CredentialStore for BlockingCredentialStore {
        fn put<'life0, 'life1, 'async_trait>(
            &'life0 self,
            reference: &'life1 credential_store::CredentialRef,
            kind: credential_store::SecretKind,
            value: credential_store::SecretValue,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), credential_store::CredentialError>>
                    + Send
                    + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(self.inner.put(reference, kind, value))
        }

        fn get<'life0, 'life1, 'async_trait>(
            &'life0 self,
            reference: &'life1 credential_store::CredentialRef,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<
                            credential_store::SecretValue,
                            credential_store::CredentialError,
                        >,
                    > + Send
                    + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(async move {
                self.entered.notify_one();
                self.release.notified().await;
                self.inner.get(reference).await
            })
        }

        fn delete<'life0, 'life1, 'async_trait>(
            &'life0 self,
            reference: &'life1 credential_store::CredentialRef,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), credential_store::CredentialError>>
                    + Send
                    + 'async_trait,
            >,
        >
        where
            'life0: 'async_trait,
            'life1: 'async_trait,
            Self: 'async_trait,
        {
            Box::pin(self.inner.delete(reference))
        }
    }

    #[tokio::test]
    async fn concurrent_db_connection_guards_serialize_cleanly() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        {
            let conn = super::get_db_conn().await.expect("initial db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);",
            )
            .await
            .expect("create table");
        }

        let mut tasks = Vec::new();
        for idx in 0..8 {
            tasks.push(tokio::spawn(async move {
                let conn = super::get_db_conn().await.expect("db guard");
                conn.execute(
                    "INSERT OR REPLACE INTO kv (k, v) VALUES (?, ?)",
                    (format!("k{idx}"), format!("v{idx}")),
                )
                .await
                .expect("concurrent write should serialize instead of failing");
            }));
        }
        for task in tasks {
            task.await.expect("task joined");
        }

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn profile_storage_does_not_change_vault_after_database_shutdown() {
        use credential_store::{CredentialError, CredentialStore, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let store: Arc<dyn CredentialStore> = Arc::new(MemoryCredentialStore::default());
        super::shutdown_database().await;

        let result = super::set_profile_storage_json_with(
            store.as_ref(),
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(serde_json::json!({"auth": {"key": "profile-auth-secret"}})),
        )
        .await;

        assert!(
            matches!(
                result,
                Err(super::EnvError::Other(message))
                    if message.contains("application database must be installed")
            ),
            "storage writes must fail because the database is unavailable"
        );
        let reference = super::auth_vault_reference();
        assert_eq!(
            store.get(&reference).await,
            Err(CredentialError::Missing),
            "database failure must not leave a changed vault credential"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn profile_read_releases_db_guard_during_blocked_vault_read() {
        use credential_store::{CredentialStore as _, SecretKind, SecretValue};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS core_storage (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS http_cache (
                     cache_key TEXT PRIMARY KEY,
                     resource_kind TEXT NOT NULL,
                     status INTEGER NOT NULL,
                     body BLOB NOT NULL,
                     etag TEXT,
                     last_modified TEXT,
                     stored_at INTEGER NOT NULL,
                     validated_at INTEGER NOT NULL,
                     accessed_at INTEGER NOT NULL
                 );",
            )
            .await
            .expect("create tables");
        }

        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute(
                "INSERT OR REPLACE INTO core_storage (key, value) VALUES (?, ?)",
                (
                    stremio_core::constants::PROFILE_STORAGE_KEY,
                    serde_json::json!({"auth": {"key": super::AUTH_VAULT_SENTINEL}}).to_string(),
                ),
            )
            .await
            .expect("insert sentinel profile");
        }

        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let store = Arc::new(BlockingCredentialStore {
            inner: credential_store::MemoryCredentialStore::default(),
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        });
        let reference = super::auth_vault_reference();
        store
            .inner
            .put(
                &reference,
                SecretKind::StremioAuth,
                SecretValue::new(
                    serde_json::to_vec(&serde_json::json!("secret-token"))
                        .expect("serialize secret"),
                ),
            )
            .await
            .expect("seed secret");

        let read_store = Arc::clone(&store);
        let mut read_task = tokio::spawn(async move {
            super::read_profile_storage_json_with(
                stremio_core::constants::PROFILE_STORAGE_KEY,
                read_store.as_ref(),
            )
            .await
        });

        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .expect("vault read should be entered");

        // The HTTP cache path acquires the same database guard; it must not
        // wait behind the blocked credential-store read.
        let cache_entry = tokio::time::timeout(
            Duration::from_secs(1),
            super::http_cache::read_entry("missing-cache-key"),
        )
        .await
        .expect("cache read must not block behind the vault read")
        .expect("cache read succeeds");
        assert!(cache_entry.is_none());

        release.notify_one();
        let raw = tokio::time::timeout(Duration::from_secs(1), &mut read_task)
            .await
            .expect("profile read should finish after vault release")
            .expect("profile read task")
            .expect("profile read");
        let raw = raw.expect("profile value");
        assert_eq!(raw["auth"]["key"], serde_json::json!("secret-token"));

        super::shutdown_database().await;
    }

    async fn install_http_cache_test_db() {
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        let conn = super::get_db_conn().await.expect("db guard");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS http_cache (
                 cache_key TEXT PRIMARY KEY,
                 resource_kind TEXT NOT NULL,
                 status INTEGER NOT NULL,
                 body BLOB NOT NULL,
                 etag TEXT,
                 last_modified TEXT,
                 stored_at INTEGER NOT NULL,
                 validated_at INTEGER NOT NULL,
                 accessed_at INTEGER NOT NULL,
                 size_bytes INTEGER NOT NULL
             );",
        )
        .await
        .expect("create http_cache");
    }

    fn http_response(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// Scripted HTTP server: serves each queued response to one request, in
    /// order, and counts hits. Running out of scripted responses closes the
    /// listener, so an unexpected extra request fails fast instead of hanging.
    /// One-shot server that captures the raw request it receives, for
    /// assertions about method/body as observed on the wire.
    async fn serve_once_capture(
        response: String,
    ) -> (String, Arc<Mutex<String>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind capture server");
        let address = listener.local_addr().expect("capture server addr");
        let captured = Arc::new(Mutex::new(String::new()));
        let captured_writer = Arc::clone(&captured);
        let handle = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                // TCP may split headers/body across reads, so a single
                // read can truncate the body (the PATCH assertion then
                // flakes). Read until the header terminator arrives,
                // parse Content-Length, then read exactly that many
                // body bytes, counting anything already buffered.
                let mut captured_bytes: Vec<u8> = Vec::new();
                let mut chunk = [0_u8; 4096];
                loop {
                    let complete = captured_bytes
                        .windows(4)
                        .position(|window| window == b"\r\n\r\n")
                        .is_some_and(|header_end| {
                            let headers = String::from_utf8_lossy(&captured_bytes[..header_end]);
                            let content_length = headers
                                .lines()
                                .find_map(|line| {
                                    line.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|value| value.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            captured_bytes.len() >= header_end + 4 + content_length
                        });
                    if complete {
                        break;
                    }
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => captured_bytes.extend_from_slice(&chunk[..read]),
                    }
                }
                *captured_writer.lock().expect("captured lock") =
                    String::from_utf8_lossy(&captured_bytes).into_owned();
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        (format!("http://{address}"), captured, handle)
    }

    async fn serve_scripted(
        responses: Vec<String>,
    ) -> (
        String,
        Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind scripted server");
        let address = listener.local_addr().expect("scripted server addr");
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server_hits = Arc::clone(&hits);
        let handle = tokio::spawn(async move {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                server_hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        (
            format!("http://{address}/catalog/movie/top.json"),
            hits,
            handle,
        )
    }

    async fn seed_http_cache_entry(
        cache_key: &str,
        body: &[u8],
        stored_at: i64,
        validated_at: i64,
    ) {
        let conn = super::get_db_conn().await.expect("db guard");
        conn.execute(
            "INSERT OR REPLACE INTO http_cache (
                 cache_key, resource_kind, status, body, etag, last_modified,
                 stored_at, validated_at, accessed_at, size_bytes
             ) VALUES (?, 'catalog', 200, ?, NULL, NULL, ?, ?, ?, ?)",
            (
                cache_key.to_owned(),
                body.to_vec(),
                stored_at,
                validated_at,
                validated_at,
                i64::try_from(body.len()).expect("body len"),
            ),
        )
        .await
        .expect("seed cache entry");
    }

    async fn wait_for_cache_entry(cache_key: &str) -> Option<super::http_cache::HttpCacheEntry> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(entry) = super::http_cache::read_entry(cache_key).await
                && entry.is_some()
            {
                return entry;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for cache entry {cache_key}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn cache_request(cache_key: &str, url: String) -> super::http_cache::CacheRequest {
        super::http_cache::CacheRequest::for_test(
            cache_key,
            super::http_cache::ResourceKind::Catalog,
            url,
        )
    }

    #[cfg(feature = "in-process")]
    #[test]
    fn embedded_server_uri_matches_only_the_embedded_authority() {
        let uri = |raw: &str| raw.parse::<http::Uri>().expect("valid uri");
        assert!(super::is_embedded_server_uri(&uri(
            "http://127.0.0.1:11470/manifest.json"
        )));
        assert!(super::is_embedded_server_uri(&uri(
            "http://localhost:11470/manifest.json"
        )));
        assert!(!super::is_embedded_server_uri(&uri(
            "http://127.0.0.1:8080/manifest.json"
        )));
        assert!(!super::is_embedded_server_uri(&uri(
            "https://127.0.0.1:11470/manifest.json"
        )));
        assert!(!super::is_embedded_server_uri(&uri(
            "http://server.example:11470/manifest.json"
        )));
    }

    #[tokio::test]
    async fn fetch_miss_stores_response_then_serves_it_from_cache() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let (url, hits, server) = serve_scripted(vec![http_response(
            "200 OK",
            "ETag: \"abc\"\r\n",
            "{\"v\":1}",
        )])
        .await;
        let request = cache_request("fetch-miss", url);

        let first: serde_json::Value =
            super::http_cache::fetch(request.clone(), reqwest::Client::new())
                .await
                .expect("first fetch from network");
        assert_eq!(first["v"], 1);
        let entry = wait_for_cache_entry("fetch-miss")
            .await
            .expect("entry stored");
        assert_eq!(entry.body, b"{\"v\":1}");

        let second: serde_json::Value = super::http_cache::fetch(request, reqwest::Client::new())
            .await
            .expect("second fetch from cache");
        assert_eq!(second["v"], 1);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "second fetch must be served from cache, not network"
        );

        server.await.expect("scripted server");
        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn fetch_corrupt_cached_body_is_discarded_and_refetched() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let now = chrono::Utc::now().timestamp();
        seed_http_cache_entry("fetch-corrupt", b"not json", now, now).await;

        let (url, hits, server) =
            serve_scripted(vec![http_response("200 OK", "", "{\"v\":2}")]).await;
        let value: serde_json::Value =
            super::http_cache::fetch(cache_request("fetch-corrupt", url), reqwest::Client::new())
                .await
                .expect("corrupt entry falls through to network");
        assert_eq!(value["v"], 2);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        let entry = wait_for_cache_entry("fetch-corrupt")
            .await
            .expect("entry rewritten");
        assert_eq!(
            entry.body, b"{\"v\":2}",
            "corrupt body replaced by fresh response"
        );

        server.await.expect("scripted server");
        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn fetch_expired_cached_entry_is_refetched() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let now = chrono::Utc::now().timestamp();
        let expired_at = now - 31 * 24 * 60 * 60;
        seed_http_cache_entry("fetch-expired", b"{\"v\":1}", expired_at, expired_at).await;

        let (url, hits, server) =
            serve_scripted(vec![http_response("200 OK", "", "{\"v\":3}")]).await;
        let value: serde_json::Value =
            super::http_cache::fetch(cache_request("fetch-expired", url), reqwest::Client::new())
                .await
                .expect("expired entry falls through to network");
        assert_eq!(value["v"], 3, "expired cached body must not be served");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        server.await.expect("scripted server");
        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn swr_revalidation_304_updates_validated_at_without_touching_stored_at() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let now = chrono::Utc::now().timestamp();
        let seed_stored = now - 100;
        let seed_validated = now - 100;
        seed_http_cache_entry("swr-304", b"{\"v\":1}", seed_stored, seed_validated).await;

        let (url, hits, server) = serve_scripted(vec![http_response(
            "304 Not Modified",
            "ETag: \"abc\"\r\n",
            "",
        )])
        .await;
        let value: serde_json::Value =
            super::http_cache::fetch(cache_request("swr-304", url), reqwest::Client::new())
                .await
                .expect("stale entry served while revalidating");
        assert_eq!(value["v"], 1);

        // Background revalidation must land: validated_at advances, but
        // stored_at does NOT (otherwise every 304 would resurrect the
        // entry toward a fresh 30-day expiry).
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let entry = super::http_cache::read_entry("swr-304")
                .await
                .expect("read entry")
                .expect("entry survives 304");
            if entry.validated_at > seed_validated {
                assert_eq!(entry.stored_at, seed_stored, "304 must not reset stored_at");
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "revalidation never updated validated_at"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        server.await.expect("scripted server");
        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn swr_revalidation_no_store_evicts_the_entry() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let now = chrono::Utc::now().timestamp();
        seed_http_cache_entry("swr-no-store", b"{\"v\":1}", now - 100, now - 100).await;

        let (url, _hits, server) = serve_scripted(vec![http_response(
            "200 OK",
            "Cache-Control: no-store\r\n",
            "{\"v\":9}",
        )])
        .await;
        let value: serde_json::Value =
            super::http_cache::fetch(cache_request("swr-no-store", url), reqwest::Client::new())
                .await
                .expect("stale entry served while revalidating");
        assert_eq!(
            value["v"], 1,
            "stale value served before revalidation lands"
        );

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let entry = super::http_cache::read_entry("swr-no-store")
                .await
                .expect("read entry");
            if entry.is_none() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no-store revalidation must evict the entry"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        server.await.expect("scripted server");
        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn cached_fetch_rejects_error_status_bodies_and_never_caches_them() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;

        // A JSON body shaped like a successful OUT payload must not turn
        // a 404 into Ok on the cache-eligible network path.
        let (url, hits, server) =
            serve_scripted(vec![http_response("404 Not Found", "", "{\"v\":1}")]).await;
        let error = super::http_cache::fetch::<serde_json::Value>(
            cache_request("fetch-404", url),
            reqwest::Client::new(),
        )
        .await
        .expect_err("404 must not deserialize as a successful cached-fetch payload");
        let message = format!("{error:?}");
        assert!(message.contains("404"), "status in error: {message}");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            super::http_cache::read_entry("fetch-404")
                .await
                .expect("cache read")
                .is_none(),
            "error status must not be cached as a successful entry"
        );
        server.await.expect("scripted server");

        // 500s on non-catalog resources are not retried, so one hit.
        let (url, hits, server) = serve_scripted(vec![http_response(
            "500 Internal Server Error",
            "",
            "{\"v\":2}",
        )])
        .await;
        let request = super::http_cache::CacheRequest::for_test(
            "fetch-500",
            super::http_cache::ResourceKind::Meta,
            url,
        );
        let error = super::http_cache::fetch::<serde_json::Value>(request, reqwest::Client::new())
            .await
            .expect_err("500 must not deserialize as a successful cached-fetch payload");
        let message = format!("{error:?}");
        assert!(message.contains("500"), "status in error: {message}");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            super::http_cache::read_entry("fetch-500")
                .await
                .expect("cache read")
                .is_none(),
            "error status must not be cached as a successful entry"
        );
        server.await.expect("scripted server");

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn fetch_http_rejects_error_status_with_json_error_body() {
        let (base, _captured, server) = serve_once_capture(http_response(
            "503 Service Unavailable",
            "",
            "{\"error\":\"boom\"}",
        ))
        .await;
        let request = http::Request::builder()
            .method("POST")
            .uri(format!("{base}/api"))
            .body(serde_json::json!({"x": 1}))
            .expect("request");
        let error = super::DesktopEnv::fetch_http::<serde_json::Value, serde_json::Value>(request)
            .await
            .expect_err("503 must not deserialize as a successful Value payload");
        let message = format!("{error:?}");
        assert!(message.contains("503"), "status in error: {message}");
        server.await.expect("capture server");
    }

    #[tokio::test]
    async fn fetch_http_sends_patch_as_patch_with_its_body() {
        let (base, captured, server) = serve_once_capture(http_response("200 OK", "", "{}")).await;
        let request = http::Request::builder()
            .method("PATCH")
            .uri(format!("{base}/api"))
            .body(serde_json::json!({"x": 1}))
            .expect("request");
        let _: serde_json::Value =
            super::DesktopEnv::fetch_http::<serde_json::Value, serde_json::Value>(request)
                .await
                .expect("200 returns payload");
        server.await.expect("capture server");

        let sent = captured.lock().expect("captured lock").clone();
        assert!(
            sent.starts_with("PATCH /api"),
            "PATCH must reach the wire as PATCH, got: {sent}"
        );
        assert!(sent.contains("\"x\":1"), "PATCH body on the wire: {sent}");
    }

    #[tokio::test]
    async fn maintain_evicts_expired_entries_and_oldest_over_cap() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_http_cache_test_db().await;
        let now = chrono::Utc::now().timestamp();
        let conn = super::get_db_conn().await.expect("db guard");
        // (key, stored_at, validated_at, accessed_at, size_bytes column).
        // Bodies stay tiny on purpose: maintain() trusts the size_bytes
        // column, and this pins that contract (a lying column defeats the
        // cap — recorded, not endorsed).
        let hundred_mib: i64 = 100 * 1024 * 1024;
        for (key, stored_at, validated_at, accessed_at, size_bytes) in [
            (
                "expired",
                now - 31 * 24 * 60 * 60,
                now - 31 * 24 * 60 * 60,
                now,
                10_i64,
            ),
            ("oldest", now, now, now - 300, hundred_mib),
            ("middle", now, now, now - 200, hundred_mib),
            ("newest", now, now, now - 100, hundred_mib),
        ] {
            conn.execute(
                "INSERT OR REPLACE INTO http_cache (
                     cache_key, resource_kind, status, body, etag, last_modified,
                     stored_at, validated_at, accessed_at, size_bytes
                 ) VALUES (?, 'catalog', 200, ?, NULL, NULL, ?, ?, ?, ?)",
                (
                    key.to_owned(),
                    vec![0_u8; 16],
                    stored_at,
                    validated_at,
                    accessed_at,
                    size_bytes,
                ),
            )
            .await
            .expect("seed entry");
        }
        drop(conn);

        super::http_cache::maintain().await.expect("maintain");

        assert!(
            super::http_cache::read_entry("expired")
                .await
                .expect("read expired")
                .is_none(),
            "age sweep deletes entries past MAX_AGE regardless of size"
        );
        assert!(
            super::http_cache::read_entry("oldest")
                .await
                .expect("read oldest")
                .is_none(),
            "LRU eviction removes the least recently accessed until under the cap"
        );
        for survivor in ["middle", "newest"] {
            assert!(
                super::http_cache::read_entry(survivor)
                    .await
                    .expect("read survivor")
                    .is_some(),
                "{survivor} must survive (200 MiB remaining is under the 256 MiB cap)"
            );
        }

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn master_key_and_auth_key_round_trip_through_vault() {
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let store = MemoryCredentialStore::default();
        let mut value = serde_json::json!({
            "auth": {"key": "auth-secret"},
            "masterKey": "master-secret",
            "inactiveSettings": {"u1": {"shareCode": "kept"}},
        });

        super::prepare_profile_for_storage(&store, &mut value)
            .await
            .expect("prepare profile for storage");
        assert_eq!(value["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(value["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);
        let stored = serde_json::to_string(&value).expect("serialize redacted profile");
        assert!(
            !stored.contains("auth-secret"),
            "auth key leaked into storage"
        );
        assert!(
            !stored.contains("master-secret"),
            "master key leaked into storage"
        );
        assert!(
            store.get(&super::auth_vault_reference()).await.is_ok(),
            "auth secret should be in the vault"
        );
        assert!(
            store
                .get(&super::master_key_vault_reference())
                .await
                .is_ok(),
            "master secret should be in the vault"
        );

        assert!(
            super::rehydrate_profile_from_vault_with(&store, &mut value)
                .await
                .expect("rehydrate profile")
        );
        assert_eq!(value["auth"]["key"], serde_json::json!("auth-secret"));
        assert_eq!(value["masterKey"], serde_json::json!("master-secret"));
        assert_eq!(
            value["inactiveSettings"]["u1"]["shareCode"],
            serde_json::json!("kept"),
            "inactive settings must survive the vault round trip"
        );
    }

    #[tokio::test]
    async fn profile_write_stores_secrets_in_live_vault_slots() {
        use credential_store::{
            CredentialStore as _, MemoryCredentialStore, SecretKind, SecretValue,
        };

        let store = MemoryCredentialStore::default();
        store
            .put(
                &super::auth_vault_reference(),
                SecretKind::StremioAuth,
                SecretValue::new(
                    serde_json::to_vec(&serde_json::json!("old-auth")).expect("serialize old auth"),
                ),
            )
            .await
            .expect("seed live auth entry");

        let mut value = serde_json::json!({
            "auth": {"key": "new-auth"},
            "masterKey": "new-master",
        });
        super::write_profile_secrets(&store, &mut value)
            .await
            .expect("write secrets");
        assert_eq!(value["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(value["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);

        let live_auth = store
            .get(&super::auth_vault_reference())
            .await
            .expect("read live auth");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(live_auth.expose())
                .expect("parse live auth"),
            serde_json::json!("new-auth"),
            "the live entry holds the replacement after the direct write"
        );
        assert!(
            store
                .get(&super::master_key_vault_reference())
                .await
                .is_ok(),
            "the master key is stored"
        );
    }

    #[tokio::test]
    async fn deleting_profile_secrets_clears_live_slots() {
        use credential_store::{
            CredentialError, CredentialStore as _, MemoryCredentialStore, SecretKind, SecretValue,
        };

        let store = MemoryCredentialStore::default();
        let references = [
            super::auth_vault_reference(),
            super::master_key_vault_reference(),
        ];
        for reference in &references {
            store
                .put(
                    reference,
                    SecretKind::StremioAuth,
                    SecretValue::new(b"secret".to_vec()),
                )
                .await
                .expect("seed credential slot");
        }

        super::delete_profile_secrets(&store)
            .await
            .expect("delete profile secrets");
        for reference in &references {
            assert_eq!(
                store.get(reference).await,
                Err(CredentialError::Missing),
                "{} must be cleared on sign-out",
                reference.expose_id()
            );
        }
        super::delete_profile_secrets(&store)
            .await
            .expect("missing live and staged entries are success");
    }

    #[tokio::test]
    async fn legacy_sentinel_auth_with_plaintext_master_key_redacts_only_the_stored_copy() {
        use credential_store::{
            CredentialStore as _, MemoryCredentialStore, SecretKind, SecretValue,
        };

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        let store = MemoryCredentialStore::default();
        store
            .put(
                &super::auth_vault_reference(),
                SecretKind::StremioAuth,
                SecretValue::new(
                    serde_json::to_vec(&serde_json::json!("auth-secret-token"))
                        .expect("serialize auth secret"),
                ),
            )
            .await
            .expect("seed auth vault entry");

        let legacy_row = serde_json::json!({
            "auth": {"key": super::AUTH_VAULT_SENTINEL},
            "masterKey": "master-plaintext",
        });
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS core_storage (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )
            .await
            .expect("create core_storage");
            conn.execute(
                "INSERT OR REPLACE INTO core_storage (key, value) VALUES (?, ?)",
                (
                    stremio_core::constants::PROFILE_STORAGE_KEY,
                    legacy_row.to_string(),
                ),
            )
            .await
            .expect("seed legacy profile row");
        }

        let returned = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("read legacy profile")
        .expect("profile value");
        assert_eq!(
            returned["auth"]["key"],
            serde_json::json!("auth-secret-token"),
            "the hydrated auth key must survive in the returned value"
        );
        assert_eq!(
            returned["masterKey"],
            serde_json::json!("master-plaintext"),
            "the plaintext master key must survive in the returned value"
        );

        let stored_raw = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read stored row")
            .expect("stored profile row");
        let stored: serde_json::Value =
            serde_json::from_str(&stored_raw).expect("parse stored row");
        assert_eq!(stored["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(stored["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);
        assert!(
            store
                .get(&super::master_key_vault_reference())
                .await
                .is_ok(),
            "the plaintext master key is migrated into the vault"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn two_sentinel_profile_round_trips_through_storage() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS core_storage (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )
            .await
            .expect("create core_storage");
        }

        let store = MemoryCredentialStore::default();
        let mut value = serde_json::json!({
            "auth": {"key": "round-trip-auth"},
            "masterKey": "round-trip-master",
        });
        super::prepare_profile_for_storage(&store, &mut value)
            .await
            .expect("prepare profile for storage");
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute(
                "INSERT OR REPLACE INTO core_storage (key, value) VALUES (?, ?)",
                (
                    stremio_core::constants::PROFILE_STORAGE_KEY,
                    value.to_string(),
                ),
            )
            .await
            .expect("store redacted profile row");
        }

        let returned = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("read redacted profile")
        .expect("profile value");
        assert_eq!(
            returned["auth"]["key"],
            serde_json::json!("round-trip-auth")
        );
        assert_eq!(
            returned["masterKey"],
            serde_json::json!("round-trip-master")
        );

        let stored_raw = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read stored row")
            .expect("stored profile row");
        let stored: serde_json::Value =
            serde_json::from_str(&stored_raw).expect("parse stored row");
        assert_eq!(stored["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(stored["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn ensure_storage_schema_current_stamps_existing_profile_without_wiping_it() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS core_storage (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )
            .await
            .expect("create core_storage");
            conn.execute(
                "INSERT INTO core_storage (key, value) VALUES (?, ?)",
                (
                    stremio_core::constants::PROFILE_STORAGE_KEY,
                    serde_json::json!({"auth": null}).to_string(),
                ),
            )
            .await
            .expect("seed existing profile");
        }

        super::ensure_storage_schema_current()
            .await
            .expect("schema stamp");

        let version =
            super::get_profile_storage::<u32>(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                .await
                .expect("read schema version");
        assert_eq!(
            version,
            Some(stremio_core::constants::SCHEMA_VERSION),
            "existing profile data is current-format and must be stamped, not wiped"
        );
        let profile = super::get_profile_storage::<serde_json::Value>(
            stremio_core::constants::PROFILE_STORAGE_KEY,
        )
        .await
        .expect("read profile");
        assert!(profile.is_some(), "profile must survive the schema stamp");

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn ensure_storage_schema_current_runs_full_chain_on_fresh_storage() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        {
            let conn = super::get_db_conn().await.expect("db guard");
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS core_storage (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )
            .await
            .expect("create core_storage");
        }

        super::ensure_storage_schema_current()
            .await
            .expect("fresh storage migrates to current schema");

        let version =
            super::get_profile_storage::<u32>(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                .await
                .expect("read schema version");
        assert_eq!(
            version,
            Some(stremio_core::constants::SCHEMA_VERSION),
            "fresh storage must reach SCHEMA_VERSION (v31)"
        );

        super::shutdown_database().await;
    }

    async fn seed_storage_rows(rows: &[(&str, String)]) {
        let conn = super::get_db_conn().await.expect("db guard");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS core_storage (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );",
        )
        .await
        .expect("create core_storage");
        for (key, value) in rows {
            conn.execute(
                "INSERT OR REPLACE INTO core_storage (key, value) VALUES (?, ?)",
                (key.to_string(), value.clone()),
            )
            .await
            .expect("seed row");
        }
    }

    #[tokio::test]
    async fn ensure_storage_schema_current_refuses_newer_schema_version() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);

        let newer = stremio_core::constants::SCHEMA_VERSION + 1;
        seed_storage_rows(&[(
            stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY,
            newer.to_string(),
        )])
        .await;

        let error = super::ensure_storage_schema_current()
            .await
            .expect_err("newer schema version must be refused, not migrated or stamped over");
        match error {
            stremio_core::runtime::EnvError::StorageSchemaVersionDowngrade(found, current) => {
                assert_eq!(found, newer);
                assert_eq!(current, stremio_core::constants::SCHEMA_VERSION);
            }
            other => panic!("expected StorageSchemaVersionDowngrade, got {other:?}"),
        }

        let stored =
            super::query_storage_value(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                .await
                .expect("read stored version")
                .expect("version row still present");
        assert_eq!(
            stored,
            newer.to_string(),
            "refusal must leave the newer stored version untouched"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn ensure_storage_schema_current_is_noop_at_current_version() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);

        seed_storage_rows(&[
            (
                stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY,
                stremio_core::constants::SCHEMA_VERSION.to_string(),
            ),
            (
                stremio_core::constants::PROFILE_STORAGE_KEY,
                serde_json::json!({"sentinel": "keep-me"}).to_string(),
            ),
        ])
        .await;

        super::ensure_storage_schema_current()
            .await
            .expect("current version is a no-op");

        let profile = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read profile row");
        assert_eq!(
            profile.as_deref(),
            Some(r#"{"sentinel":"keep-me"}"#),
            "current-version profile row must be untouched"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn ensure_storage_schema_current_runs_upstream_chain_for_old_stamp() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);

        // A genuinely old stamped version (not the historical unstamped
        // case) runs the upstream chain. Its v1 step deletes the profile
        // and library buckets; pin that destructive first step explicitly
        // so it can never broaden unnoticed.
        seed_storage_rows(&[
            (
                stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY,
                "1".to_owned(),
            ),
            (
                stremio_core::constants::PROFILE_STORAGE_KEY,
                serde_json::json!({"auth": null}).to_string(),
            ),
            (
                stremio_core::constants::LIBRARY_STORAGE_KEY,
                serde_json::json!({"items": {}}).to_string(),
            ),
        ])
        .await;

        super::ensure_storage_schema_current()
            .await
            .expect("old stamped version migrates through the upstream chain");

        let version =
            super::get_profile_storage::<u32>(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                .await
                .expect("read schema version");
        assert_eq!(
            version,
            Some(stremio_core::constants::SCHEMA_VERSION),
            "chain must land exactly on SCHEMA_VERSION"
        );
        let profile = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read profile row after chain");
        assert!(
            profile.is_none(),
            "upstream v1 step deletes the profile bucket (pinned destructive behavior)"
        );

        super::shutdown_database().await;
    }

    /// Credential store that delegates to a memory store but can be told to
    /// fail writes to one chosen slot — the fault the rollback exists for.
    struct FaultyStore {
        inner: credential_store::MemoryCredentialStore,
        fail_master_puts: bool,
    }

    #[async_trait::async_trait]
    impl credential_store::CredentialStore for FaultyStore {
        async fn put(
            &self,
            reference: &credential_store::CredentialRef,
            kind: credential_store::SecretKind,
            value: credential_store::SecretValue,
        ) -> Result<(), credential_store::CredentialError> {
            if self.fail_master_puts
                && reference.expose_id() == super::master_key_vault_reference().expose_id()
            {
                return Err(credential_store::CredentialError::OperationFailed);
            }
            self.inner.put(reference, kind, value).await
        }

        async fn get(
            &self,
            reference: &credential_store::CredentialRef,
        ) -> Result<credential_store::SecretValue, credential_store::CredentialError> {
            self.inner.get(reference).await
        }

        async fn delete(
            &self,
            reference: &credential_store::CredentialRef,
        ) -> Result<(), credential_store::CredentialError> {
            self.inner.delete(reference).await
        }
    }

    /// Credential store that blocks inside one chosen `put` (1-based), so
    /// a test can observe the world while that vault write is in flight.
    struct BlockingPutStore {
        inner: credential_store::MemoryCredentialStore,
        puts_seen: std::sync::atomic::AtomicUsize,
        block_on_put: usize,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    #[async_trait::async_trait]
    impl credential_store::CredentialStore for BlockingPutStore {
        async fn put(
            &self,
            reference: &credential_store::CredentialRef,
            kind: credential_store::SecretKind,
            value: credential_store::SecretValue,
        ) -> Result<(), credential_store::CredentialError> {
            let seen = self
                .puts_seen
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if seen + 1 == self.block_on_put {
                self.entered.notify_one();
                self.release.notified().await;
            }
            self.inner.put(reference, kind, value).await
        }

        async fn get(
            &self,
            reference: &credential_store::CredentialRef,
        ) -> Result<credential_store::SecretValue, credential_store::CredentialError> {
            self.inner.get(reference).await
        }

        async fn delete(
            &self,
            reference: &credential_store::CredentialRef,
        ) -> Result<(), credential_store::CredentialError> {
            self.inner.delete(reference).await
        }
    }

    async fn seed_vault_pair(store: &FaultyStore) {
        use credential_store::CredentialStore as _;
        // Seed through the inner store so fault injection cannot block setup.
        store
            .inner
            .put(
                &super::auth_vault_reference(),
                credential_store::SecretKind::StremioAuth,
                credential_store::SecretValue::new(serde_json::to_vec("OLD_AUTH").unwrap()),
            )
            .await
            .expect("seed auth");
        store
            .inner
            .put(
                &super::master_key_vault_reference(),
                credential_store::SecretKind::StremioAuth,
                credential_store::SecretValue::new(serde_json::to_vec("OLD_MASTER").unwrap()),
            )
            .await
            .expect("seed master");
    }

    async fn vault_pair(store: &FaultyStore) -> (Option<String>, Option<String>) {
        use credential_store::CredentialStore as _;
        let decode = |secret: credential_store::SecretValue| {
            serde_json::from_slice::<String>(secret.expose()).ok()
        };
        (
            store
                .get(&super::auth_vault_reference())
                .await
                .ok()
                .and_then(decode),
            store
                .get(&super::master_key_vault_reference())
                .await
                .ok()
                .and_then(decode),
        )
    }

    const NEW_PROFILE: &str = r#"{"auth":{"key":"NEW_AUTH"},"masterKey":"NEW_MASTER","name":"x"}"#;

    #[tokio::test]
    async fn failed_master_put_rolls_back_auth_slot_to_previous_generation() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        seed_storage_rows(&[]).await;

        let store = FaultyStore {
            inner: credential_store::MemoryCredentialStore::default(),
            fail_master_puts: true,
        };
        seed_vault_pair(&store).await;

        let value: serde_json::Value = serde_json::from_str(NEW_PROFILE).expect("profile json");
        let result = super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(value),
        )
        .await;
        assert!(result.is_err(), "master put failure must fail the write");

        assert_eq!(
            vault_pair(&store).await,
            (Some("OLD_AUTH".to_owned()), Some("OLD_MASTER".to_owned())),
            "vault must still hold the previous credential generation as a pair"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn failed_profile_row_write_rolls_back_both_vault_slots() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        // Deliberately no core_storage table: the row write after both
        // vault puts must fail and trigger rollback.

        let store = FaultyStore {
            inner: credential_store::MemoryCredentialStore::default(),
            fail_master_puts: false,
        };
        seed_vault_pair(&store).await;

        let value: serde_json::Value = serde_json::from_str(NEW_PROFILE).expect("profile json");
        let result = super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(value),
        )
        .await;
        assert!(result.is_err(), "row write failure must fail the write");

        assert_eq!(
            vault_pair(&store).await,
            (Some("OLD_AUTH".to_owned()), Some("OLD_MASTER".to_owned())),
            "vault must roll back when the profile row write fails"
        );

        super::shutdown_database().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn profile_row_write_rollback_releases_db_guard_before_vault_restore() {
        use credential_store::CredentialStore as _;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        // Deliberately no core_storage table: the row write after both
        // vault puts must fail and trigger rollback. Put sequence seen by
        // the store: 1-2 write the new pair, 3 is the first rollback put.
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let store = Arc::new(BlockingPutStore {
            inner: credential_store::MemoryCredentialStore::default(),
            puts_seen: std::sync::atomic::AtomicUsize::new(0),
            block_on_put: 3,
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        });
        for (reference, secret) in [
            (super::auth_vault_reference(), "OLD_AUTH"),
            (super::master_key_vault_reference(), "OLD_MASTER"),
        ] {
            store
                .inner
                .put(
                    &reference,
                    credential_store::SecretKind::StremioAuth,
                    credential_store::SecretValue::new(
                        serde_json::to_vec(secret).expect("serialize secret"),
                    ),
                )
                .await
                .expect("seed secret");
        }

        let write_store = Arc::clone(&store);
        let mut write_task = tokio::spawn(async move {
            super::set_profile_storage_json_with(
                write_store.as_ref(),
                stremio_core::constants::PROFILE_STORAGE_KEY,
                Some(serde_json::from_str(NEW_PROFILE).expect("profile json")),
            )
            .await
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .expect("rollback vault put should be entered");

        // The rollback is blocked inside the vault; unrelated DB work
        // must still be able to take the connection guard.
        let conn = tokio::time::timeout(Duration::from_secs(5), super::get_db_conn())
            .await
            .expect("DB guard must not block behind the vault rollback")
            .expect("db guard");
        drop(conn);

        release.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(5), &mut write_task)
            .await
            .expect("profile write should finish after vault release")
            .expect("profile write task");
        assert!(result.is_err(), "row write failure must fail the write");

        let decode = |secret: credential_store::SecretValue| {
            serde_json::from_slice::<String>(secret.expose()).ok()
        };
        assert_eq!(
            store
                .inner
                .get(&super::auth_vault_reference())
                .await
                .ok()
                .and_then(decode),
            Some("OLD_AUTH".to_owned()),
            "vault must roll back when the profile row write fails"
        );
        assert_eq!(
            store
                .inner
                .get(&super::master_key_vault_reference())
                .await
                .ok()
                .and_then(decode),
            Some("OLD_MASTER".to_owned()),
            "vault must roll back when the profile row write fails"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn successful_profile_write_stores_new_pair_and_sentinel_row() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        seed_storage_rows(&[]).await;

        let store = FaultyStore {
            inner: credential_store::MemoryCredentialStore::default(),
            fail_master_puts: false,
        };
        seed_vault_pair(&store).await;

        let value: serde_json::Value = serde_json::from_str(NEW_PROFILE).expect("profile json");
        super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(value),
        )
        .await
        .expect("write succeeds");

        assert_eq!(
            vault_pair(&store).await,
            (Some("NEW_AUTH".to_owned()), Some("NEW_MASTER".to_owned()))
        );
        let row = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read row")
            .expect("row present");
        let row_json: serde_json::Value = serde_json::from_str(&row).expect("row json");
        assert_eq!(row_json["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(row_json["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);
        assert_eq!(row_json["name"], "x", "non-secret fields persist");

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn absent_secret_slots_delete_live_vault_entries_characterization() {
        // Characterization pin: a profile value whose secret slots are
        // absent (no `auth.key`, no `masterKey`, or explicit null) deletes
        // the live vault entries on prepare. If a future upstream profile
        // serialization renames or omits a field during a partial write,
        // the credentials are lost — recorded here so that behavior is a
        // visible decision, not an accident.
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let store = MemoryCredentialStore::default();
        let mut seeded =
            serde_json::json!({"auth": {"key": "auth-secret"}, "masterKey": "master-secret"});
        super::prepare_profile_for_storage(&store, &mut seeded)
            .await
            .expect("seed vault pair");
        assert!(store.get(&super::auth_vault_reference()).await.is_ok());
        assert!(
            store
                .get(&super::master_key_vault_reference())
                .await
                .is_ok()
        );

        let mut without_slots = serde_json::json!({"auth": {"user": {"id": "u1"}}});
        super::prepare_profile_for_storage(&store, &mut without_slots)
            .await
            .expect("prepare slotless profile");
        assert_eq!(
            store.get(&super::auth_vault_reference()).await,
            Err(credential_store::CredentialError::Missing),
            "absent auth.key deletes the live auth entry"
        );
        assert_eq!(
            store.get(&super::master_key_vault_reference()).await,
            Err(credential_store::CredentialError::Missing),
            "absent masterKey deletes the live master entry"
        );

        let mut with_null_master =
            serde_json::json!({"auth": {"key": "auth-second"}, "masterKey": null});
        super::prepare_profile_for_storage(&store, &mut with_null_master)
            .await
            .expect("prepare null-master profile");
        assert_eq!(
            store.get(&super::master_key_vault_reference()).await,
            Err(credential_store::CredentialError::Missing),
            "explicit null masterKey also deletes the master entry"
        );
        let auth = store
            .get(&super::auth_vault_reference())
            .await
            .expect("auth stored");
        assert_eq!(
            serde_json::from_slice::<String>(auth.expose()).expect("decode auth"),
            "auth-second"
        );
    }

    async fn install_empty_core_storage() {
        let db = turso::Builder::new_local(":memory:")
            .build()
            .await
            .expect("build db");
        let _ = super::install_database(db);
        seed_storage_rows(&[]).await;
    }

    #[tokio::test]
    async fn corrupt_syntax_bucket_is_quarantined_and_original_row_preserved() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let raw = "{\"items\":{";
        seed_storage_rows(&[(stremio_core::constants::LIBRARY_STORAGE_KEY, raw.to_owned())]).await;

        let store = MemoryCredentialStore::default();
        let error = super::read_profile_storage_json_with(
            stremio_core::constants::LIBRARY_STORAGE_KEY,
            &store,
        )
        .await
        .expect_err("invalid JSON syntax must error, not read as an empty bucket");
        assert!(
            matches!(error, super::EnvError::Serde(_)),
            "expected Serde error, got {error:?}"
        );

        assert_eq!(
            super::query_storage_value(stremio_core::constants::LIBRARY_STORAGE_KEY)
                .await
                .expect("read library row")
                .as_deref(),
            Some(raw),
            "a failed read must not modify the corrupt row"
        );
        assert_eq!(
            super::query_storage_value(&super::corrupt_backup_key(
                stremio_core::constants::LIBRARY_STORAGE_KEY
            ))
            .await
            .expect("read backup row")
            .as_deref(),
            Some(raw),
            "the corrupt value must be preserved verbatim before any default overwrite"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn corrupt_profile_pin_is_quarantined_without_its_hash() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        // Truncated JSON carrying the offline-unlock PIN hash: the
        // backup row must carry the redaction sentinel, never the hash.
        let raw = "{\"uid\":\"u1\",\"hash\":\"deadbeefcafe\"";
        seed_storage_rows(&[(
            stremio_core::constants::PROFILE_PIN_STORAGE_KEY,
            raw.to_owned(),
        )])
        .await;

        let store = MemoryCredentialStore::default();
        let error = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_PIN_STORAGE_KEY,
            &store,
        )
        .await
        .expect_err("invalid JSON syntax must error");
        assert!(matches!(error, super::EnvError::Serde(_)));

        let backup = super::query_storage_value(&super::corrupt_backup_key(
            stremio_core::constants::PROFILE_PIN_STORAGE_KEY,
        ))
        .await
        .expect("read backup row")
        .expect("corrupt pin row must be quarantined");
        assert!(
            backup.contains(super::PROFILE_PIN_HASH_SENTINEL),
            "backup must carry the redaction sentinel: {backup}"
        );
        assert!(
            !backup.contains("deadbeefcafe"),
            "backup must never contain the PIN hash: {backup}"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn corrupt_syntax_profile_is_not_copied_verbatim_into_the_backup_row() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        // Truncated JSON carrying plaintext secrets: it cannot be
        // parsed, so it cannot be securely redacted for quarantine.
        let raw = "{\"auth\":{\"key\":\"PLAINTEXT_AUTH\"},\"masterKey\":\"PLAINTEXT_MASTER\"";
        seed_storage_rows(&[(stremio_core::constants::PROFILE_STORAGE_KEY, raw.to_owned())]).await;

        let store = MemoryCredentialStore::default();
        let error = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect_err("invalid JSON syntax must error");
        assert!(matches!(error, super::EnvError::Serde(_)));

        assert_eq!(
            super::query_storage_value(&super::corrupt_backup_key(
                stremio_core::constants::PROFILE_STORAGE_KEY
            ))
            .await
            .expect("read backup row"),
            None,
            "a profile value that fails to parse must not be quarantined verbatim"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn shape_corrupt_bucket_is_quarantined_and_original_row_preserved() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let raw = "{\"items\":42}";
        seed_storage_rows(&[(stremio_core::constants::LIBRARY_STORAGE_KEY, raw.to_owned())]).await;

        let store = MemoryCredentialStore::default();
        let value = super::read_profile_storage_json_with(
            stremio_core::constants::LIBRARY_STORAGE_KEY,
            &store,
        )
        .await
        .expect("syntactically valid JSON reads as a Value")
        .expect("bucket present");

        let error = super::deserialize_stored_value::<Vec<u32>>(
            stremio_core::constants::LIBRARY_STORAGE_KEY,
            value,
        )
        .await
        .expect_err("valid JSON of the wrong shape must error for a typed read");
        assert!(matches!(error, super::EnvError::Serde(_)));

        assert_eq!(
            super::query_storage_value(stremio_core::constants::LIBRARY_STORAGE_KEY)
                .await
                .expect("read library row")
                .as_deref(),
            Some(raw),
            "typed-read failure must not modify the stored row"
        );
        let backup = super::query_storage_value(&super::corrupt_backup_key(
            stremio_core::constants::LIBRARY_STORAGE_KEY,
        ))
        .await
        .expect("read backup row")
        .expect("backup row present");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&backup).expect("backup parses"),
            serde_json::json!({"items": 42}),
            "backup preserves the shape-corrupt value for recovery"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn shape_corrupt_profile_backup_never_contains_plaintext_secrets() {
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        // Plaintext secrets (pre-vault era shape) plus a field of the wrong
        // type, so the typed Profile read fails *after* rehydration.
        seed_storage_rows(&[(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            "{\"auth\":{\"key\":\"PLAINTEXT_AUTH\"},\"masterKey\":\"PLAINTEXT_MASTER\",\"addons\":42}"
                .to_owned(),
        )])
        .await;

        let store = MemoryCredentialStore::default();
        let value = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("plaintext profile rehydrates")
        .expect("profile present");

        let error = super::deserialize_stored_value::<stremio_core::types::profile::Profile>(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            value,
        )
        .await
        .expect_err("wrong-typed addons field must fail the typed Profile read");
        assert!(matches!(error, super::EnvError::Serde(_)));

        let backup = super::query_storage_value(&super::corrupt_backup_key(
            stremio_core::constants::PROFILE_STORAGE_KEY,
        ))
        .await
        .expect("read backup row")
        .expect("backup row present");
        assert!(
            !backup.contains("PLAINTEXT_AUTH") && !backup.contains("PLAINTEXT_MASTER"),
            "the quarantine copy must redact hydrated secrets, got: {backup}"
        );
        let backup_json: serde_json::Value = serde_json::from_str(&backup).expect("backup parses");
        assert_eq!(backup_json["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(backup_json["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);
        assert!(
            store.get(&super::auth_vault_reference()).await.is_ok(),
            "the plaintext migration itself still vaults the secrets"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn corrupt_schema_version_values_fail_ensure_without_touching_any_row() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;

        for raw in ["\"31\"", "31.5", "not-json{{{"] {
            install_empty_core_storage().await;
            seed_storage_rows(&[
                (
                    stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY,
                    raw.to_owned(),
                ),
                (
                    stremio_core::constants::LIBRARY_STORAGE_KEY,
                    "{\"keep\":1}".to_owned(),
                ),
            ])
            .await;

            let error = super::ensure_storage_schema_current()
                .await
                .expect_err("a corrupt schema_version must fail loudly, not stamp or wipe");
            assert!(
                matches!(error, super::EnvError::Serde(_)),
                "raw {raw:?}: expected Serde error, got {error:?}"
            );
            assert_eq!(
                super::query_storage_value(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                    .await
                    .expect("read schema row")
                    .as_deref(),
                Some(raw),
                "raw {raw:?}: schema row must be untouched"
            );
            assert_eq!(
                super::query_storage_value(stremio_core::constants::LIBRARY_STORAGE_KEY)
                    .await
                    .expect("read library row")
                    .as_deref(),
                Some("{\"keep\":1}"),
                "raw {raw:?}: library row must be untouched"
            );
            assert_eq!(
                super::query_storage_value(&super::corrupt_backup_key(
                    stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY
                ))
                .await
                .expect("read schema backup")
                .as_deref(),
                Some(raw),
                "raw {raw:?}: corrupt schema value must be quarantined verbatim"
            );

            super::shutdown_database().await;
        }
    }

    #[tokio::test]
    async fn unstamped_library_only_storage_is_stamped_not_wiped() {
        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let library_raw = serde_json::json!({"items": {"tt1": {"id": "tt1"}}}).to_string();
        seed_storage_rows(&[(
            stremio_core::constants::LIBRARY_STORAGE_KEY,
            library_raw.clone(),
        )])
        .await;

        super::ensure_storage_schema_current()
            .await
            .expect("unstamped storage with data stamps current");

        assert_eq!(
            super::query_storage_value(stremio_core::constants::LIBRARY_STORAGE_KEY)
                .await
                .expect("read library row")
                .as_deref(),
            Some(library_raw.as_str()),
            "the upstream v1 step must not run against unstamped local data"
        );
        let version =
            super::get_profile_storage::<u32>(stremio_core::constants::SCHEMA_VERSION_STORAGE_KEY)
                .await
                .expect("read schema version");
        assert_eq!(version, Some(stremio_core::constants::SCHEMA_VERSION));

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn missing_storage_keys_read_as_none_without_creating_backups() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let store = MemoryCredentialStore::default();

        for key in [
            stremio_core::constants::LIBRARY_STORAGE_KEY,
            stremio_core::constants::PROFILE_STORAGE_KEY,
        ] {
            let value = super::read_profile_storage_json_with(key, &store)
                .await
                .expect("missing key reads without error");
            assert_eq!(value, None, "missing {key} must read as None");
            assert_eq!(
                super::query_storage_value(&super::corrupt_backup_key(key))
                    .await
                    .expect("read backup slot"),
                None,
                "a plain missing key is not corruption and must not be quarantined"
            );
        }

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn sentinel_profile_without_vault_secret_reads_signed_out_and_preserves_the_row() {
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let raw = serde_json::json!({
            "auth": {"key": super::AUTH_VAULT_SENTINEL},
            "masterKey": super::MASTER_KEY_VAULT_SENTINEL,
        })
        .to_string();
        seed_storage_rows(&[(stremio_core::constants::PROFILE_STORAGE_KEY, raw.clone())]).await;

        let store = MemoryCredentialStore::default();
        let read = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("a missing auth credential must degrade to signed-out, not fail startup");
        assert_eq!(
            read, None,
            "missing auth credential reads as no stored profile (signed-out)"
        );
        assert_eq!(
            super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
                .await
                .expect("read profile row")
                .as_deref(),
            Some(raw.as_str()),
            "the degraded read must leave the sentinel row untouched for recovery"
        );
        assert_eq!(
            store.get(&super::auth_vault_reference()).await,
            Err(credential_store::CredentialError::Missing),
            "a degraded read must not invent or clear vault entries"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn missing_master_credential_degrades_only_the_master_slot() {
        use credential_store::{
            CredentialStore as _, MemoryCredentialStore, SecretKind, SecretValue,
        };

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let raw = serde_json::json!({
            "auth": {"key": super::AUTH_VAULT_SENTINEL},
            "masterKey": super::MASTER_KEY_VAULT_SENTINEL,
        })
        .to_string();
        seed_storage_rows(&[(stremio_core::constants::PROFILE_STORAGE_KEY, raw.clone())]).await;

        let store = MemoryCredentialStore::default();
        store
            .put(
                &super::auth_vault_reference(),
                SecretKind::StremioAuth,
                SecretValue::new(
                    serde_json::to_vec(&serde_json::json!("the-auth-token"))
                        .expect("serialize secret"),
                ),
            )
            .await
            .expect("seed auth secret");

        let profile = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("auth present: profile read must succeed")
        .expect("profile present");
        assert_eq!(
            profile["auth"]["key"],
            serde_json::json!("the-auth-token"),
            "the active session stays usable when only the master credential is gone"
        );
        assert_eq!(
            profile["masterKey"],
            serde_json::Value::Null,
            "the missing master slot degrades to absent instead of failing the read"
        );
        assert_eq!(
            super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
                .await
                .expect("read profile row")
                .as_deref(),
            Some(raw.as_str()),
            "the degraded read leaves the stored row untouched"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn locked_vault_blocks_profile_read_then_recovers_after_unlock() {
        use credential_store::{
            CredentialStore as _, MemoryCredentialStore, SecretKind, SecretValue,
        };

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let raw = serde_json::json!({"auth": {"key": super::AUTH_VAULT_SENTINEL}}).to_string();
        seed_storage_rows(&[(stremio_core::constants::PROFILE_STORAGE_KEY, raw.clone())]).await;

        let store = MemoryCredentialStore::default();
        store
            .put(
                &super::auth_vault_reference(),
                SecretKind::StremioAuth,
                SecretValue::new(
                    serde_json::to_vec(&serde_json::json!("the-auth-token"))
                        .expect("serialize secret"),
                ),
            )
            .await
            .expect("seed vault secret");

        store
            .force_error(Some(credential_store::CredentialError::Locked))
            .await;
        let error = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect_err("a locked vault must fail the read, not fall back to a guest profile");
        assert!(
            format!("{error:?}").contains("locked"),
            "error must name the locked vault: {error:?}"
        );
        assert_eq!(
            super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
                .await
                .expect("read profile row")
                .as_deref(),
            Some(raw.as_str()),
            "a locked-vault read must not touch the stored row"
        );

        store.force_error(None).await;
        let recovered = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("read succeeds once the vault unlocks")
        .expect("profile present");
        assert_eq!(
            recovered["auth"]["key"],
            serde_json::json!("the-auth-token")
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn profile_write_with_locked_vault_fails_before_touching_row_or_pair() {
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let store = MemoryCredentialStore::default();

        let original = serde_json::json!({
            "auth": {"key": "ORIG_AUTH"}, "masterKey": "ORIG_MASTER", "name": "orig",
        });
        super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(original),
        )
        .await
        .expect("seed profile write");

        store
            .force_error(Some(credential_store::CredentialError::Locked))
            .await;
        let replacement = serde_json::json!({
            "auth": {"key": "NEW_AUTH"}, "masterKey": "NEW_MASTER", "name": "new",
        });
        let error = super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(replacement),
        )
        .await
        .expect_err("a locked vault must fail the profile write");
        assert!(format!("{error:?}").contains("locked"), "{error:?}");

        store.force_error(None).await;
        let row = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read row")
            .expect("row present");
        let row_json: serde_json::Value = serde_json::from_str(&row).expect("row parses");
        assert_eq!(row_json["name"], "orig", "the previous row must survive");
        assert_eq!(
            serde_json::from_slice::<String>(
                store
                    .get(&super::auth_vault_reference())
                    .await
                    .unwrap()
                    .expose()
            )
            .expect("decode auth"),
            "ORIG_AUTH",
            "the previous auth generation must survive"
        );
        assert_eq!(
            serde_json::from_slice::<String>(
                store
                    .get(&super::master_key_vault_reference())
                    .await
                    .unwrap()
                    .expose()
            )
            .expect("decode master"),
            "ORIG_MASTER",
            "the previous master generation must survive"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn deleting_profile_removes_row_and_both_vault_slots() {
        use credential_store::{CredentialError, CredentialStore as _, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let store = MemoryCredentialStore::default();

        super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(serde_json::json!({
                "auth": {"key": "DEL_AUTH"}, "masterKey": "DEL_MASTER",
            })),
        )
        .await
        .expect("seed profile");
        assert!(
            super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
                .await
                .expect("read row")
                .is_some()
        );

        super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            None,
        )
        .await
        .expect("delete profile (logout)");

        assert_eq!(
            super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
                .await
                .expect("read row"),
            None,
            "logout must remove the profile row"
        );
        for reference in [
            super::auth_vault_reference(),
            super::master_key_vault_reference(),
        ] {
            assert_eq!(
                store.get(&reference).await,
                Err(CredentialError::Missing),
                "{} must be cleared on logout",
                reference.expose_id()
            );
        }
        let read_back = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("read after logout");
        assert_eq!(read_back, None, "a deleted profile reads as absent");

        super::shutdown_database().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_profile_writes_never_split_the_credential_pair() {
        use credential_store::MemoryCredentialStore;

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        let store: Arc<dyn credential_store::CredentialStore> =
            Arc::new(MemoryCredentialStore::default());

        let mut tasks = Vec::new();
        for writer in 0..8 {
            let task_store = Arc::clone(&store);
            tasks.push(tokio::spawn(async move {
                super::set_profile_storage_json_with(
                    task_store.as_ref(),
                    stremio_core::constants::PROFILE_STORAGE_KEY,
                    Some(serde_json::json!({
                        "auth": {"key": format!("auth-{writer}")},
                        "masterKey": format!("master-{writer}"),
                        "writer": writer,
                    })),
                )
                .await
            }));
        }
        for task in tasks {
            task.await.expect("writer task").expect("concurrent write");
        }

        let stored = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            store.as_ref(),
        )
        .await
        .expect("read final profile")
        .expect("profile present");
        let writer = stored["writer"].as_u64().expect("writer number");
        assert_eq!(
            stored["auth"]["key"],
            serde_json::json!(format!("auth-{writer}")),
            "auth slot must belong to the same write as the row"
        );
        assert_eq!(
            stored["masterKey"],
            serde_json::json!(format!("master-{writer}")),
            "master slot must belong to the same write as the row (no split pair)"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn plaintext_migration_failure_keeps_row_and_recovers_on_retry() {
        use credential_store::{CredentialStore as _, MemoryCredentialStore};

        let _test_guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;
        seed_storage_rows(&[(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            "{\"auth\":{\"key\":\"PLAIN_AUTH\"},\"masterKey\":\"PLAIN_MASTER\"}".to_owned(),
        )])
        .await;

        let shared = MemoryCredentialStore::default();
        let failing = FaultyStore {
            inner: shared.clone(),
            fail_master_puts: true,
        };
        let error = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &failing,
        )
        .await
        .expect_err("master-key migration failure must fail the read");
        assert!(format!("{error:?}").contains("failed"), "{error:?}");

        let row = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read row")
            .expect("row present");
        let row_json: serde_json::Value = serde_json::from_str(&row).expect("row parses");
        assert_eq!(
            row_json["auth"]["key"],
            serde_json::json!("PLAIN_AUTH"),
            "a failed migration leaves the original row for retry"
        );
        assert_eq!(row_json["masterKey"], serde_json::json!("PLAIN_MASTER"));
        // Characterization of the partial state: auth migrated before the
        // master put failed, so the vault holds auth but not master. The
        // row still carries both plaintext secrets, so retry is exact.
        assert_eq!(
            serde_json::from_slice::<String>(
                shared
                    .get(&super::auth_vault_reference())
                    .await
                    .unwrap()
                    .expose()
            )
            .expect("decode auth"),
            "PLAIN_AUTH"
        );
        assert_eq!(
            shared.get(&super::master_key_vault_reference()).await,
            Err(credential_store::CredentialError::Missing)
        );

        let healthy = FaultyStore {
            inner: shared,
            fail_master_puts: false,
        };
        let recovered = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &healthy,
        )
        .await
        .expect("retry migrates successfully")
        .expect("profile present");
        assert_eq!(recovered["auth"]["key"], serde_json::json!("PLAIN_AUTH"));
        assert_eq!(recovered["masterKey"], serde_json::json!("PLAIN_MASTER"));

        let row = super::query_storage_value(stremio_core::constants::PROFILE_STORAGE_KEY)
            .await
            .expect("read row")
            .expect("row present");
        let row_json: serde_json::Value = serde_json::from_str(&row).expect("row parses");
        assert_eq!(row_json["auth"]["key"], super::AUTH_VAULT_SENTINEL);
        assert_eq!(row_json["masterKey"], super::MASTER_KEY_VAULT_SENTINEL);

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn fetch_http_empty_success_body_deserializes_as_null_and_unit() {
        let (base, _captured, server) = serve_once_capture(http_response("200 OK", "", "")).await;
        let request = http::Request::builder()
            .method("GET")
            .uri(format!("{base}/api"))
            .body(())
            .expect("request");
        let value: serde_json::Value =
            super::DesktopEnv::fetch_http::<(), serde_json::Value>(request)
                .await
                .expect("empty 200 body reads as null");
        assert_eq!(value, serde_json::Value::Null);
        server.await.expect("capture server");

        let (base, _captured, server) =
            serve_once_capture(http_response("204 No Content", "", "")).await;
        let request = http::Request::builder()
            .method("GET")
            .uri(format!("{base}/api"))
            .body(())
            .expect("request");
        super::DesktopEnv::fetch_http::<(), ()>(request)
            .await
            .expect("empty 204 body reads as unit");
        server.await.expect("capture server");
    }

    #[tokio::test]
    async fn fetch_http_error_status_keeps_status_without_loading_huge_error_body() {
        let huge_body = "x".repeat(20_000);
        let (base, _captured, server) =
            serve_once_capture(http_response("503 Service Unavailable", "", &huge_body)).await;
        let request = http::Request::builder()
            .method("GET")
            .uri(format!("{base}/api"))
            .body(())
            .expect("request");
        let error = super::DesktopEnv::fetch_http::<(), serde_json::Value>(request)
            .await
            .expect_err("503 must error");
        let message = format!("{error:?}");
        assert!(message.contains("503"), "status preserved: {message}");
        assert!(
            !message.contains(&"x".repeat(600)),
            "the error snippet must stay bounded, got {} bytes",
            message.len()
        );
        server.await.expect("capture server");
    }

    #[tokio::test]
    async fn response_body_cap_rejects_oversized_bodies_and_accepts_under_cap() {
        let body = "y".repeat(4096);

        let (base, _captured, server) =
            serve_once_capture(http_response("200 OK", "", &body)).await;
        let response = reqwest::Client::new()
            .get(format!("{base}/blob"))
            .send()
            .await
            .expect("request succeeds");
        let error = super::read_response_body_capped(response, 1024)
            .await
            .expect_err("a body over the cap must be rejected");
        let message = format!("{error:?}");
        assert!(
            message.contains("exceeds 1024"),
            "cap named in error: {message}"
        );
        server.await.expect("capture server");

        let (base, _captured, server) =
            serve_once_capture(http_response("200 OK", "", &body)).await;
        let response = reqwest::Client::new()
            .get(format!("{base}/blob"))
            .send()
            .await
            .expect("request succeeds");
        let read = super::read_response_body_capped(response, 4096)
            .await
            .expect("a body at the exact cap reads fully");
        assert_eq!(read, body.as_bytes());
        server.await.expect("capture server");

        let (base, _captured, server) =
            serve_once_capture(http_response("200 OK", "", &body)).await;
        let response = reqwest::Client::new()
            .get(format!("{base}/blob"))
            .send()
            .await
            .expect("request succeeds");
        let err = super::read_response_body_capped(response, 4095)
            .await
            .expect_err("a body 1 byte over the cap must be rejected");
        assert!(format!("{err:?}").contains("exceeds 4095"));
        server.await.expect("capture server");
    }

    #[tokio::test]
    async fn corrupt_backup_key_empty_storage_and_load_profile_boundaries() {
        use stremio_core::runtime::Env;
        let _guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;

        assert_eq!(
            super::corrupt_backup_key("library"),
            "corrupt-backup:library"
        );
        assert!(
            !super::storage_has_any_row()
                .await
                .expect("empty storage query"),
            "fresh DB must report no rows"
        );
        assert!(
            super::load_profile()
                .await
                .expect("missing profile is Ok(None)")
                .is_none()
        );

        let store = credential_store::MemoryCredentialStore::default();
        let profile = stremio_core::types::profile::Profile::default();
        let profile_json = serde_json::to_value(&profile).expect("serialize default profile");
        super::set_profile_storage_json_with(
            &store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(profile_json),
        )
        .await
        .expect("set_profile_storage_json_with succeeds");
        let loaded_json = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &store,
        )
        .await
        .expect("read_profile_storage_json_with succeeds")
        .expect("saved profile is Some");
        let loaded: stremio_core::types::profile::Profile =
            serde_json::from_value(loaded_json).expect("deserialize saved profile");
        assert_eq!(loaded.uid(), profile.uid());
        super::DesktopEnv::set_storage("library", Some(&serde_json::json!({})))
            .await
            .expect("set_storage durable bucket succeeds");
        assert!(
            super::storage_has_any_row()
                .await
                .expect("populated storage query"),
            "populated DB must report rows"
        );

        super::shutdown_database().await;
    }

    #[tokio::test]
    async fn credential_generation_mismatch_refuses_stale_keyring_rehydration() {
        use credential_store::MemoryCredentialStore;

        let _guard = DATABASE_TEST_LOCK.lock().await;
        install_empty_core_storage().await;

        let keyring_store = MemoryCredentialStore::default();
        super::set_profile_storage_json_with(
            &keyring_store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(serde_json::json!({
                "auth": {"key": "account-a-token"},
                "masterKey": "account-a-master",
            })),
        )
        .await
        .expect("write account A to keyring store");

        let memory_store = MemoryCredentialStore::default();
        super::set_profile_storage_json_with(
            &memory_store,
            stremio_core::constants::PROFILE_STORAGE_KEY,
            Some(serde_json::json!({
                "auth": {"key": "account-b-token"},
                "masterKey": "account-b-master",
            })),
        )
        .await
        .expect("write account B to memory store");

        // Returning to keyring_store (which still holds Account A's secrets and gen1)
        // must NOT hydrate Account B's row (which recorded gen2).
        let read = super::read_profile_storage_json_with(
            stremio_core::constants::PROFILE_STORAGE_KEY,
            &keyring_store,
        )
        .await
        .expect("read with mismatched generation");
        assert_eq!(
            read, None,
            "mismatched credential generation must treat profile as signed out"
        );

        super::shutdown_database().await;
    }
}
