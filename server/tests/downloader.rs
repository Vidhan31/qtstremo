//! Integration tests for the persistent download manager and authenticated HTTP routes.

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    routing::get,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use stream_server::downloader::{
    DownloadAssetWireStatus, DownloadManager, DownloadPaths, DownloadWireStatus, TrustedInProcess,
    storage, types,
};
use stream_server::{AppState, build_router};
use tokio::net::TcpListener;
use tower::ServiceExt;

async fn setup_test_state(ipc_key: Option<&str>) -> (tempfile::TempDir, AppState) {
    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let engine_root = temp.path().join("engine");
    std::fs::create_dir_all(&config_dir).expect("mkdir config");
    std::fs::create_dir_all(&engine_root).expect("mkdir engine");
    let engine = Arc::new(
        enginefs::EngineFS::new(engine_root, enginefs::backend::BackendConfig::default())
            .await
            .expect("test engine"),
    );
    let mut state = AppState::new(
        engine,
        serde_json::from_value(json!({})).unwrap_or_default(),
        config_dir,
    );
    state.http_addr = SocketAddr::from(([127, 0, 0, 1], 11470));
    state
        .download_manager
        .set_ipc_key(ipc_key.map(ToOwned::to_owned))
        .await;
    (temp, state)
}

#[derive(Clone, Copy)]
enum ConnectMode {
    WithPeer,
    WithoutPeer,
}

async fn spawn_router(state: AppState, mode: ConnectMode) -> SocketAddr {
    let app = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        if matches!(mode, ConnectMode::WithPeer) {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        } else {
            let _ = axum::serve(listener, app).await;
        }
    });
    addr
}

#[tokio::test]
async fn downloader_rejects_disabled_missing_peer_wrong_key_and_cross_origin() {
    let (_tmp, mut state) = setup_test_state(None).await;
    let client = reqwest::Client::new();

    let disabled_addr = spawn_router(state.clone(), ConnectMode::WithPeer).await;
    let resp = client
        .get(format!("http://{disabled_addr}/any-key/downloader/getAll"))
        .send()
        .await
        .expect("send");
    assert_eq!(
        resp.status(),
        StatusCode::NOT_FOUND,
        "disabled without IPC key"
    );

    state
        .download_manager
        .set_ipc_key(Some("secret-key-123".to_owned()))
        .await;
    state.http_addr = SocketAddr::from(([127, 0, 0, 1], 0));

    // Peerless request without TrustedInProcess must fail closed.
    let no_peer_addr = spawn_router(state.clone(), ConnectMode::WithoutPeer).await;
    let resp = client
        .get(format!(
            "http://{no_peer_addr}/secret-key-123/downloader/getAll"
        ))
        .send()
        .await
        .expect("send");
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "untrusted peerless caller rejected"
    );

    // Real loopback peer tests.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let loopback_addr = listener.local_addr().expect("addr");
    state.http_addr = loopback_addr;
    let app = build_router(state.clone());
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    // Wrong IPC key rejected.
    let resp = client
        .get(format!(
            "http://{loopback_addr}/wrong-key/downloader/getAll"
        ))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN, "wrong key rejected");

    // Cross-origin rejected and no permissive CORS header emitted.
    let resp = client
        .get(format!(
            "http://{loopback_addr}/secret-key-123/downloader/getAll"
        ))
        .header(header::ORIGIN, "https://evil.example")
        .send()
        .await
        .expect("send");
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "cross-origin rejected"
    );
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "downloader must not emit permissive CORS"
    );

    // Valid loopback request succeeds with bare JSON array.
    let resp = client
        .get(format!(
            "http://{loopback_addr}/secret-key-123/downloader/getAll"
        ))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
    let parsed: Value = resp.json().await.expect("json");
    assert_eq!(parsed, json!([]));

    // Valid peerless request WITH TrustedInProcess succeeds.
    let mut request = Request::get("/secret-key-123/downloader/getAll")
        .body(Body::empty())
        .expect("request");
    request.extensions_mut().insert(TrustedInProcess);
    let resp = build_router(state)
        .oneshot(request)
        .await
        .expect("response");
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn downloader_rejects_invalid_payloads_before_adding_downloads() {
    let (_tmp, state) = setup_test_state(Some("k1")).await;
    let app = build_router(state);
    let post = |body: String| {
        let mut request = Request::post("/k1/downloader/add")
            .body(Body::from(body))
            .expect("request");
        request.extensions_mut().insert(TrustedInProcess);
        app.clone().oneshot(request)
    };

    let oversized = " ".repeat(types::MAX_ADD_BODY_BYTES + 1);
    let resp = post(oversized).await.expect("response");
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // The root object plus 32 arrays exceeds the depth limit by one.
    let nested = format!(
        r#"{{"url":"https://example.com/video","package":{}0{}}}"#,
        "[".repeat(32),
        "]".repeat(32)
    );
    let resp = post(nested).await.expect("response");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(resp.into_body(), 1024)
        .await
        .expect("body");
    let error: Value = serde_json::from_slice(&body).expect("error response");
    assert_eq!(
        error["error"]["message"],
        "download payload nesting exceeds maximum depth"
    );

    // A type error must not echo the submitted value.
    let resp = post(r#"{"url":"https://example.com/video","assets":"private"}"#.to_owned())
        .await
        .expect("response");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(resp.into_body(), 1024)
        .await
        .expect("body");
    let error: Value = serde_json::from_slice(&body).expect("error response");
    assert_eq!(error["error"]["message"], "invalid download payload");
}

#[tokio::test]
async fn downloader_validates_add_payload_and_strips_inline_content() {
    let (_tmp, mut state) = setup_test_state(Some("k1")).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    state.http_addr = addr;
    let app = build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let client = reqwest::Client::new();

    // Duplicate asset key -> 400.
    let dup = json!({
        "url": "https://cdn.example/movie.mkv",
        "assets": [
            {"key": "poster", "url": "https://img.example/a.jpg"},
            {"key": "poster", "url": "https://img.example/b.jpg"}
        ]
    });
    let resp = client
        .post(format!("http://{addr}/k1/downloader/add"))
        .json(&dup)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Invalid asset key -> 400.
    let bad_key = json!({
        "url": "https://cdn.example/movie.mkv",
        "assets": [
            {"key": "../escape", "url": "https://img.example/a.jpg"}
        ]
    });
    let resp = client
        .post(format!("http://{addr}/k1/downloader/add"))
        .json(&bad_key)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Private/loopback direct URL rejected (SSRF protection).
    let ssrf = json!({
        "url": "http://127.0.0.1:9999/secret.bin"
    });
    let resp = client
        .post(format!("http://{addr}/k1/downloader/add"))
        .json(&ssrf)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Valid add with inline meta stores meta durably and omits `content` in wire JSON.
    let valid = json!({
        "url": "https://cdn.example/movie.mkv",
        "package": {
            "metaRequest": {"base": "https://meta.example/manifest.json", "path": {"resource": "meta", "type": "movie", "id": "tt1", "extra": []}},
            "streamRequest": {"base": "https://stream.example/manifest.json", "path": {"resource": "stream", "type": "movie", "id": "tt1", "extra": []}},
            "stream": {"url": "https://cdn.example/movie.mkv"},
            "meta": {"id": "tt1", "type": "movie", "name": "Example"},
            "owner": {"profileId": "p1", "accountId": "a1"}
        },
        "assets": [
            {"key": "meta", "content": {"id": "tt1", "type": "movie", "name": "Example", "videos": []}}
        ]
    });
    let resp = client
        .post(format!("http://{addr}/k1/downloader/add"))
        .json(&valid)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::OK);
    let record: Value = resp.json().await.expect("record json");
    assert_eq!(record["status"], "running");
    assert!(record["createdAt"].is_i64());
    assert!(
        record["assets"][0].get("content").is_none(),
        "inline content stripped"
    );
    assert_eq!(record["assets"][0]["status"], "finished");

    // Inline `meta` asset is immediately servable from /asset with raw MetaItem JSON.
    let id = record["id"].as_str().expect("id");
    let resp = client
        .get(format!(
            "http://{addr}/k1/downloader/asset?id={id}&key=meta"
        ))
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    let meta: Value = resp.json().await.expect("meta json");
    assert_eq!(meta["id"], "tt1");
}

#[tokio::test]
async fn shared_assets_deduplicate_per_profile_and_reclaim_on_last_remove() {
    let temp = tempfile::tempdir().expect("tempdir");
    let paths = DownloadPaths::from_config_dir(temp.path());
    paths.ensure_dirs().expect("dirs");
    let mut index = types::DownloadsIndexFile::default();
    let payload = b"same-poster-bytes";

    let (k1, _) =
        storage::store_shared_asset(&paths, &mut index, Some("alice"), "image/jpeg", payload)
            .await
            .expect("store 1");
    let (k2, _) =
        storage::store_shared_asset(&paths, &mut index, Some("alice"), "image/jpeg", payload)
            .await
            .expect("store 2");
    let (k_bob, _) =
        storage::store_shared_asset(&paths, &mut index, Some("bob"), "image/jpeg", payload)
            .await
            .expect("store bob");

    assert_eq!(
        k1, k2,
        "identical asset within same profile shares one entry"
    );
    assert_ne!(k1, k_bob, "different profiles never share asset entries");
    assert_eq!(index.shared_assets[&k1].ref_count, 2);

    assert!(storage::release_shared_asset(&paths, &mut index, &k1).is_none());
    let last_path =
        storage::release_shared_asset(&paths, &mut index, &k1).expect("last ref deletes");
    assert!(last_path.exists());
    std::fs::remove_file(&last_path).expect("remove");
    assert!(!last_path.exists());
    assert!(
        index.shared_assets.contains_key(&k_bob),
        "bob asset untouched"
    );
}

#[tokio::test]
async fn corrupt_index_is_quarantined_and_cache_root_overlap_is_rejected() {
    let (temp, mut state) = setup_test_state(Some("k1")).await;
    let paths = DownloadPaths::from_config_dir(&temp.path().join("config"));
    paths.ensure_dirs().expect("dirs");
    std::fs::write(&paths.index_path, "{not-json").expect("corrupt index");
    let (_idx, clean) = storage::load_index(&paths);
    assert!(!clean, "corrupt index reports unclean load");
    assert!(!paths.index_path.exists(), "corrupt index moved aside");
    let quarantined = std::fs::read_dir(&paths.root)
        .expect("read dir")
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("index.corrupt.")
        });
    assert!(quarantined, "quarantined backup file exists");
    assert!(
        paths.quarantine_marker_path.exists(),
        "durable quarantine marker exists"
    );

    // A clean empty index written afterward must still load as unclean while quarantined.
    let sentinel_media = paths.media_path("keepme1234").expect("media path");
    std::fs::write(&sentinel_media, b"keep").expect("write sentinel media");
    storage::save_index(&paths, &types::DownloadsIndexFile::default())
        .await
        .expect("save empty index");
    let (_reloaded, clean_after_restart) = storage::load_index(&paths);
    assert!(
        !clean_after_restart,
        "quarantine persists across restarts until resolved"
    );
    let _mgr = DownloadManager::new(
        &temp.path().join("config"),
        Arc::clone(&state.engine),
        Arc::clone(&state.download_engine),
        false,
        Some("k1".to_owned()),
    );
    assert!(
        sentinel_media.exists(),
        "orphan sweep must not delete media while quarantined"
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    state.http_addr = addr;
    let app = build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    // Moving cacheRoot onto/inside persistent downloads dir is rejected with 400.
    let overlap_patch = json!({
        "cacheRoot": paths.root.join("nested").to_string_lossy()
    });
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/settings"))
        .json(&overlap_patch)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Missing-ancestor `..` traversal resolving inside downloads dir is also rejected.
    let config_dir = temp.path().join("config");
    let traversal_patch = json!({
        "cacheRoot": format!("{}/missing-cache/../downloads/media", config_dir.to_string_lossy())
    });
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/settings"))
        .json(&traversal_patch)
        .send()
        .await
        .expect("send");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[cfg(unix)]
struct RestorePerms {
    path: std::path::PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl Drop for RestorePerms {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.mode));
    }
}

#[cfg(unix)]
async fn assert_readable_when_dir_read_only(
    manager: &DownloadManager,
    root: &std::path::Path,
    id: &str,
) {
    use std::os::unix::fs::PermissionsExt;
    let orig_mode = std::fs::metadata(root)
        .expect("root meta")
        .permissions()
        .mode();
    let _restore = RestorePerms {
        path: root.to_path_buf(),
        mode: orig_mode,
    };
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o555)).expect("set read-only");
    if !storage::is_dir_writable(root) {
        let ro_details = manager.get_details(id).await.expect("details read-only");
        assert!(
            ro_details.file_available,
            "readable file must remain playable on a read-only directory"
        );
        assert_eq!(
            ro_details.queue_reason,
            stream_server::downloader::QueueReason::None
        );
    }
}

#[tokio::test]
async fn published_file_recovered_on_restart_and_details_refresh_availability() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let engine_root = temp.path().join("engine");
    std::fs::create_dir_all(&config_dir).expect("mkdir");
    std::fs::create_dir_all(&engine_root).expect("mkdir");
    let engine = Arc::new(
        enginefs::EngineFS::new(engine_root, enginefs::backend::BackendConfig::default())
            .await
            .expect("engine"),
    );
    let paths = DownloadPaths::from_config_dir(&config_dir);
    paths.ensure_dirs().expect("dirs");
    let id = "recover012345678";
    let final_path = paths.media_path(id).expect("media path");
    std::fs::write(&final_path, b"complete-video-bytes").expect("write final");

    let mut index = types::DownloadsIndexFile::default();
    index.items.insert(
        id.to_owned(),
        stream_server::downloader::StoredDownload {
            id: id.to_owned(),
            url: "https://cdn.example/video.mp4".to_owned(),
            source: stream_server::downloader::ResolvedSource::Http {
                url: "https://cdn.example/video.mp4".to_owned(),
                headers: Vec::new(),
                etag: None,
                last_modified: None,
            },
            status: DownloadWireStatus::Running,
            queue_reason: stream_server::downloader::QueueReason::None,
            progress: 99.0,
            total: 20,
            downloaded: 20,
            speed: 0,
            error: None,
            file_name: Some("video.mp4".to_owned()),
            name: Some("Recover".to_owned()),
            player_url: None,
            created_at: 1_700_000_000_000,
            content_type: Some("video/mp4".to_owned()),
            owner_profile_id: None,
            package: None,
            assets: Vec::new(),
            probed_tracks: None,
            volume_id: None,
            pending_removal: false,
            media_published: false,
            episode_order: None,
        },
    );
    storage::save_index(&paths, &index).await.expect("save");

    let manager = DownloadManager::new(
        &config_dir,
        Arc::clone(&engine),
        engine,
        false,
        Some("k1".to_owned()),
    );
    let recovered = manager.get_wire(id).await.expect("recovered record");
    assert_eq!(recovered.status, DownloadWireStatus::Finished);
    assert_eq!(recovered.downloaded, 20);
    assert!(manager.is_download_available_sync(id));

    // Missing file marks unavailable; restoring it clears stale FileMissing state.
    std::fs::remove_file(&final_path).expect("remove final");
    assert!(!manager.is_download_available_sync(id));
    let missing_details = manager.get_details(id).await.expect("details missing");
    assert!(!missing_details.file_available);
    assert_eq!(
        missing_details.queue_reason,
        stream_server::downloader::QueueReason::FileMissing
    );

    std::fs::write(&final_path, b"complete-video-bytes").expect("restore final");
    let restored_details = manager.get_details(id).await.expect("details restored");
    assert!(restored_details.file_available);
    assert_eq!(
        restored_details.queue_reason,
        stream_server::downloader::QueueReason::None
    );

    // Readable finished media must remain playable when destination directory becomes read-only.
    #[cfg(unix)]
    assert_readable_when_dir_read_only(&manager, &paths.root, id).await;
}

#[tokio::test]
async fn asset_content_type_allowlist_and_nosniff_and_plaintext_creds_rejected() {
    assert_eq!(
        types::sanitize_asset_content_type("poster", "image/svg+xml"),
        "application/octet-stream"
    );
    assert_eq!(
        types::sanitize_asset_content_type("poster", "text/html"),
        "application/octet-stream"
    );
    assert_eq!(
        types::sanitize_asset_content_type("poster", "image/png; charset=binary"),
        "image/png"
    );
    assert_eq!(
        types::sanitize_asset_content_type("meta", "text/html"),
        "application/octet-stream"
    );
    assert_eq!(
        types::sanitize_asset_content_type("subtitles-0", "text/html"),
        "text/plain; charset=utf-8"
    );

    let url = url::Url::parse("http://user:pass@93.184.216.34/movie.mkv").expect("url");
    let err = stream_server::downloader::fetch::reject_plaintext_http_credentials(&url)
        .expect_err("plaintext credentials rejected");
    assert!(err.contains("credentials"), "unexpected error: {err}");
    let https_url = url::Url::parse("https://user:pass@93.184.216.34/movie.mkv").expect("url");
    assert!(
        stream_server::downloader::fetch::reject_plaintext_http_credentials(&https_url).is_ok()
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end fixture exercises HEAD, 200, 206, suffix range, and 416 responses on one server"
)]
async fn offline_media_stream_supports_head_ranges_suffix_and_416() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config_dir = temp.path().join("config");
    let engine_root = temp.path().join("engine");
    std::fs::create_dir_all(&config_dir).expect("mkdir");
    std::fs::create_dir_all(&engine_root).expect("mkdir");
    let engine = Arc::new(
        enginefs::EngineFS::new(engine_root, enginefs::backend::BackendConfig::default())
            .await
            .expect("engine"),
    );

    let fixture_bytes: Vec<u8> = (0u32..1024)
        .map(|i| u8::try_from(i % 251).expect("byte"))
        .collect();
    let fixture_for_route = fixture_bytes.clone();
    let fixture_app = Router::new().route(
        "/movie.mp4",
        get(move || {
            let bytes = fixture_for_route.clone();
            async move { ([(header::CONTENT_TYPE, "video/mp4")], bytes) }
        }),
    );
    let fix_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let fix_addr = fix_listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(fix_listener, fixture_app).await;
    });

    let mut state = AppState::new(
        Arc::clone(&engine),
        serde_json::from_value(json!({})).unwrap_or_default(),
        config_dir.clone(),
    );
    let paths = DownloadPaths::from_config_dir(&config_dir);
    paths.ensure_dirs().expect("dirs");
    let id = "deadbeef01234567";
    std::fs::write(paths.media_path(id).expect("media"), &fixture_bytes).expect("write media");
    let mut index = types::DownloadsIndexFile::default();
    index.items.insert(
        id.to_owned(),
        stream_server::downloader::StoredDownload {
            id: id.to_owned(),
            url: format!("http://{fix_addr}/movie.mp4"),
            source: stream_server::downloader::ResolvedSource::Http {
                url: format!("http://{fix_addr}/movie.mp4"),
                headers: Vec::new(),
                etag: None,
                last_modified: None,
            },
            status: DownloadWireStatus::Finished,
            queue_reason: stream_server::downloader::QueueReason::None,
            progress: 100.0,
            total: 1024,
            downloaded: 1024,
            speed: 0,
            error: None,
            file_name: Some("movie.mp4".to_owned()),
            name: Some("Fixture".to_owned()),
            player_url: None,
            created_at: 1_700_000_000_000,
            content_type: Some("video/mp4".to_owned()),
            owner_profile_id: Some("p1".to_owned()),
            package: None,
            assets: vec![stream_server::downloader::StoredAsset {
                key: "subtitles-0".to_owned(),
                status: DownloadAssetWireStatus::Finished,
                url: Some(format!("http://{fix_addr}/sub.srt")),
                inline: false,
                lang: Some("eng".to_owned()),
                label: Some("English".to_owned()),
                id: Some("s1".to_owned()),
                size: Some(40),
                content_type: Some("application/x-subrip".to_owned()),
                shared_hash: None,
                error: None,
            }],
            probed_tracks: None,
            volume_id: None,
            pending_removal: false,
            media_published: true,
            episode_order: None,
        },
    );
    storage::save_index(&paths, &index).await.expect("save");
    state.download_manager = DownloadManager::new(
        &config_dir,
        Arc::clone(&engine),
        engine,
        false,
        Some("key9".to_owned()),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    state.http_addr = addr;
    let app = build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let client = reqwest::Client::new();

    // HEAD full
    let resp = client
        .request(
            Method::HEAD,
            format!("http://{addr}/key9/downloader/stream?id={id}&external=1"),
        )
        .send()
        .await
        .expect("head");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()),
        Some("1024")
    );
    assert_eq!(
        resp.headers()
            .get(header::ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );

    // 206 byte range
    let resp = client
        .get(format!(
            "http://{addr}/key9/downloader/stream?id={id}&external=1"
        ))
        .header(header::RANGE, "bytes=10-19")
        .send()
        .await
        .expect("range");
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok()),
        Some("bytes 10-19/1024")
    );
    let slice = resp.bytes().await.expect("slice");
    assert_eq!(slice.as_ref(), &fixture_bytes[10..=19]);

    // Suffix range
    let resp = client
        .get(format!(
            "http://{addr}/key9/downloader/stream?id={id}&external=1"
        ))
        .header(header::RANGE, "bytes=-4")
        .send()
        .await
        .expect("suffix");
    assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
    let suffix = resp.bytes().await.expect("suffix");
    assert_eq!(suffix.as_ref(), &fixture_bytes[1020..1024]);

    // Unsatisfiable range -> 416 with bytes */1024
    let resp = client
        .get(format!(
            "http://{addr}/key9/downloader/stream?id={id}&external=1"
        ))
        .header(header::RANGE, "bytes=2000-3000")
        .send()
        .await
        .expect("416");
    assert_eq!(resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        resp.headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok()),
        Some("bytes */1024")
    );
}
