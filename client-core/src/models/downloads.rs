//! Native offline downloads controller, verified local playback registry,
//! on-device search projection, and real-time progress bridge.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use core_env::DesktopEnv;
use stream_server::downloader::{
    DownloadManager, DownloadManagerEvent, DownloadNativeDetails, ImageCacheLookup, QueueReason,
};
use stremio_core::{
    models::player::Selected,
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionDownloads, ActionLoad, ActionStreamingServer},
    },
    types::{
        addon::ResourceRequest,
        downloads::{Download, DownloadAssetStatus, DownloadStatus},
        profile::Profile,
        resource::{Stream, StreamSource},
    },
};
use url::Url;

use crate::{
    app_model::{AppModel, AppModelField},
    image_cache,
    models::progress_to_f32,
    navigation::{NavigationController, NavigationIntent},
    playback::PlaybackSelections,
    ui::{
        DownloadEstimateView, DownloadItemView, DownloadProgressPatch, DownloadTitleView,
        DownloadToastView, DownloadsDiskUsageView, DownloadsSyncView, LocalSearchDownloadView,
        PlayerOpeningView, UiEvent, UiHandle,
    },
};

/// Prefix for stable device-local image provider URLs so the ephemeral IPC key
/// never enters QML models or Qt's image cache.
pub const LOCAL_DOWNLOAD_IMAGE_PREFIX: &str = "local-download://";

/// Default Undo window for newly added single or season downloads.
pub const UNDO_TIMEOUT_MS: u32 = 10_000;

/// Read-only adapter exposing `client-core`'s encoded image cache to the server's
/// download asset fetcher without triggering duplicate network fetches.
#[derive(Debug)]
pub struct ClientImageCacheLookup;

impl ImageCacheLookup for ClientImageCacheLookup {
    fn get_cached_bytes(
        &self,
        url: String,
    ) -> Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + '_>> {
        Box::pin(async move { image_cache::try_get_cached_bytes_only(&url).await })
    }
}

/// Verified active local offline playback identity shared with `PlayerController`.
/// Only URLs matching this exact embedded origin, active IPC key, download ID,
/// and finished asset keys may bypass the public-HTTP-only checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedLocalPlayback {
    pub embedded_origin: String,
    pub ipc_key: String,
    pub download_id: String,
    pub meta_id: String,
    pub video_id: String,
    pub finished_subtitle_keys: HashSet<String>,
    pub local_poster_url: Option<String>,
    pub local_background_url: Option<String>,
}

impl VerifiedLocalPlayback {
    /// Returns `true` if `url` is the exact verified `/downloader/stream` endpoint
    /// for this active offline playback session.
    #[must_use]
    pub fn matches_media_url(&self, url: &Url) -> bool {
        if url.origin().ascii_serialization() != self.embedded_origin {
            return false;
        }
        let expected_path = format!("/{}/downloader/stream", self.ipc_key);
        if url.path() != expected_path {
            return false;
        }
        url.query_pairs()
            .any(|(k, v)| k == "id" && v == self.download_id)
    }

    /// Returns `true` if `url` is a verified finished `/downloader/asset` subtitle URL
    /// for this active offline playback session.
    #[must_use]
    pub fn matches_subtitle_url(&self, url: &Url) -> bool {
        if url.origin().ascii_serialization() != self.embedded_origin {
            return false;
        }
        let expected_path = format!("/{}/downloader/asset", self.ipc_key);
        if url.path() != expected_path {
            return false;
        }
        let mut id_ok = false;
        let mut key_ok = false;
        for (k, v) in url.query_pairs() {
            if k == "id" && v == self.download_id {
                id_ok = true;
            } else if k == "key" && self.finished_subtitle_keys.contains(v.as_ref()) {
                key_ok = true;
            }
        }
        id_ok && key_ok
    }
}

/// Shared holder for the currently verified local offline playback session.
#[derive(Default, Clone)]
pub struct LocalPlaybackRegistry(Arc<RwLock<Option<VerifiedLocalPlayback>>>);

impl_opaque_debug!(LocalPlaybackRegistry);

impl LocalPlaybackRegistry {
    pub fn set(&self, context: Option<VerifiedLocalPlayback>) {
        *self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = context;
    }

    #[must_use]
    pub fn get(&self) -> Option<VerifiedLocalPlayback> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn clear(&self) {
        self.set(None);
    }
}

/// Builds a stable device-local image URL for a download asset (no IPC key).
#[must_use]
pub fn local_download_image_url(download_id: &str, key: &str) -> String {
    format!("{LOCAL_DOWNLOAD_IMAGE_PREFIX}{download_id}/{key}")
}

/// Parses a `local-download://<id>/<key>` image URL back into `(id, key)`.
#[must_use]
pub fn parse_local_download_image_url(raw: &str) -> Option<(&str, &str)> {
    let rest = raw.strip_prefix(LOCAL_DOWNLOAD_IMAGE_PREFIX)?;
    let (id, key) = rest.split_once('/')?;
    if id.is_empty() || key.is_empty() || key.contains('/') {
        return None;
    }
    Some((id, key))
}

#[derive(Default)]
struct BatchRemoveState {
    pending_ids: HashSet<String>,
    removed_count: usize,
    failed_count: usize,
}

/// Controller coordinating Core's `downloads` model, the embedded [`DownloadManager`],
/// offline playback launch, estimates, batch removals, and power lifecycle hooks.
#[derive(Clone)]
pub struct DownloadsController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
    playback_selections: Arc<PlaybackSelections>,
    download_manager: Arc<DownloadManager>,
    embedded_server_url: Url,
    ipc_key: String,
    local_playback: LocalPlaybackRegistry,
    pending_season_add: Arc<AtomicBool>,
    batch_remove: Arc<Mutex<Option<BatchRemoveState>>>,
    is_online: Arc<AtomicBool>,
}

impl_opaque_debug!(DownloadsController);

impl DownloadsController {
    #[expect(
        clippy::too_many_arguments,
        reason = "controller owns runtime, embedded server handle, IPC key, selection registry, and local playback context"
    )]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
        playback_selections: Arc<PlaybackSelections>,
        download_manager: Arc<DownloadManager>,
        embedded_server_url: Url,
        ipc_key: String,
        local_playback: LocalPlaybackRegistry,
    ) -> Self {
        Self {
            runtime,
            navigation,
            ui,
            playback_selections,
            download_manager,
            embedded_server_url,
            ipc_key,
            local_playback,
            pending_season_add: Arc::new(AtomicBool::new(false)),
            batch_remove: Arc::new(Mutex::new(None)),
            is_online: Arc::new(AtomicBool::new(true)),
        }
    }

    #[must_use]
    pub fn embedded_server_url(&self) -> &Url {
        &self.embedded_server_url
    }

    #[must_use]
    pub fn ipc_key(&self) -> &str {
        &self.ipc_key
    }

    #[must_use]
    pub fn local_playback_registry(&self) -> &LocalPlaybackRegistry {
        &self.local_playback
    }

    #[must_use]
    pub fn download_manager(&self) -> &Arc<DownloadManager> {
        &self.download_manager
    }

    /// Resolves a `local-download://<id>/<key>` image asset straight from the embedded
    /// download manager without touching the network or exposing `ipc_key`.
    pub async fn read_local_image_bytes(&self, id: &str, key: &str) -> Result<Vec<u8>, String> {
        let Some((path, _ct, _len)) = self.download_manager.resolve_asset(id, key).await else {
            return Err("download asset unavailable".to_owned());
        };
        tokio::fs::read(&path)
            .await
            .map_err(|err| format!("failed reading download asset: {err}"))
    }

    /// Returns `true` when the active profile's streaming server URL matches the embedded server.
    #[must_use]
    pub fn is_using_embedded_server(&self) -> bool {
        self.runtime.model().is_ok_and(|model| {
            model.ctx.profile.settings.streaming_server_url.origin()
                == self.embedded_server_url.origin()
        })
    }

    /// Restores `streaming_server_url` back to the embedded server and refreshes downloads.
    pub fn switch_to_local_server(&self) {
        let target = self.embedded_server_url.clone();
        crate::models::settings::update_profile_settings(&self.runtime, |settings| {
            settings.streaming_server_url.clone_from(&target);
        });
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::StreamingServer(ActionStreamingServer::SetIpcKey(self.ipc_key.clone())),
        });
        self.sync_now();
    }

    /// Starts listening to [`DownloadManagerEvent`] updates and projects incremental
    /// row patches directly to the UI without polling `getAll` every second.
    pub fn start_event_bridge(&self) -> tokio::task::JoinHandle<()> {
        let mut rx = self.download_manager.subscribe();
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(DownloadManagerEvent::Progress {
                        id,
                        progress,
                        downloaded,
                        total,
                        speed,
                        queue_reason,
                        ..
                    }) => {
                        this.ui
                            .emit(UiEvent::DownloadProgressUpdated(DownloadProgressPatch {
                                id,
                                status: "running".to_owned(),
                                queue_reason: queue_reason_str(queue_reason).to_owned(),
                                progress: progress_to_f32(progress),
                                downloaded_bytes: downloaded,
                                total_bytes: total,
                                speed_bytes_per_sec: speed,
                            }));
                    }
                    Ok(DownloadManagerEvent::StateChanged { .. }) => {
                        if this.is_using_embedded_server() {
                            this.runtime.dispatch(RuntimeAction {
                                field: Some(AppModelField::Ctx),
                                action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Refresh)),
                            });
                        }
                        this.sync_now();
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        this.refresh();
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    }

    /// Refreshes Core's downloads index from the embedded server and projects native state.
    pub fn refresh(&self) {
        if self.is_using_embedded_server() {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Refresh)),
            });
        }
        self.sync_now();
    }

    /// Projects the current Core model + native details + disk usage snapshot to the UI.
    pub fn sync_now(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            let details_list = this.download_manager.list_details().await;
            let disk_usage = this.download_manager.disk_usage().await;
            let active_count = this.download_manager.active_transfer_count().await;
            let details_map: HashMap<String, DownloadNativeDetails> = details_list
                .into_iter()
                .map(|d| (d.id.clone(), d))
                .collect();

            let Ok(model) = this.runtime.model() else {
                return;
            };
            let view = project_downloads_sync(
                &model,
                &details_map,
                &disk_usage,
                &this.embedded_server_url,
                this.is_online.load(Ordering::Acquire),
            );
            let active_u32 = u32::try_from(active_count).unwrap_or(u32::MAX);
            drop(model);
            this.ui
                .emit(UiEvent::DownloadsActiveCountChanged(active_u32));
            this.ui.emit(UiEvent::DownloadsSynced(view));
        });
    }

    /// Returns number of active running transfers (used by close-while-downloading prompt).
    pub fn active_transfer_count_blocking(&self) -> u32 {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return 0;
        };
        let count = tokio::task::block_in_place(|| {
            handle.block_on(self.download_manager.active_transfer_count())
        });
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Queues a single stream download resolved from an opaque Details `selection_id`.
    pub fn add_selection(&self, selection_id: &str) {
        let Some((selected, _)) = self.playback_selections.resolve(selection_id) else {
            self.emit_toast(
                "This stream selection is no longer available",
                true,
                Vec::new(),
            );
            return;
        };
        self.dispatch_add_selected(&selected);
    }

    /// Queues the currently playing stream for download.
    pub fn add_current_player_stream(&self) {
        let selected = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.player.selected.clone());
        let Some(selected) = selected else {
            self.emit_toast("No active stream to download", true, Vec::new());
            return;
        };
        if self.local_playback.get().is_some() {
            self.emit_toast("Already playing an offline download", false, Vec::new());
            return;
        }
        self.dispatch_add_selected(&selected);
    }

    fn dispatch_add_selected(&self, selected: &Selected) {
        if !self.is_using_embedded_server() {
            self.emit_toast(
                "Switch back to the local streaming server to save offline downloads",
                true,
                Vec::new(),
            );
            return;
        }
        let Ok(model) = self.runtime.model() else {
            return;
        };
        if !model.ctx.profile.has_feature::<DesktopEnv>(|f| f.downloads) {
            drop(model);
            self.emit_toast(
                "Offline downloads require a Stremio Supporter subscription",
                true,
                Vec::new(),
            );
            return;
        }
        let (Some(stream_request), Some(meta_request)) = (
            selected.stream_request.clone(),
            selected.meta_request.clone(),
        ) else {
            drop(model);
            self.emit_toast(
                "This stream cannot be saved for offline playback",
                true,
                Vec::new(),
            );
            return;
        };
        if !is_downloadable_stream(&selected.stream) {
            drop(model);
            self.emit_toast(
                "This source type does not support offline downloads",
                true,
                Vec::new(),
            );
            return;
        }
        drop(model);

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Add {
                stream: selected.stream.clone(),
                stream_request,
                meta_request,
            })),
        });
    }

    /// Queues unwatched episodes from the selected episode's season sharing its binge group.
    pub fn add_season_for_selection(&self, selection_id: &str) {
        if self.pending_season_add.load(Ordering::Acquire) {
            self.emit_toast(
                "A season download request is already in progress",
                false,
                Vec::new(),
            );
            return;
        }
        let Some((selected, _)) = self.playback_selections.resolve(selection_id) else {
            self.emit_toast(
                "This stream selection is no longer available",
                true,
                Vec::new(),
            );
            return;
        };
        if !self.is_using_embedded_server() {
            self.emit_toast(
                "Switch back to the local streaming server to save offline downloads",
                true,
                Vec::new(),
            );
            return;
        }
        let Ok(model) = self.runtime.model() else {
            return;
        };
        if !model.ctx.profile.has_feature::<DesktopEnv>(|f| f.downloads) {
            drop(model);
            self.emit_toast(
                "Offline downloads require a Stremio Supporter subscription",
                true,
                Vec::new(),
            );
            return;
        }
        if selected.stream.behavior_hints.binge_group.is_none() {
            drop(model);
            self.emit_toast(
                "This stream does not support season matching",
                true,
                Vec::new(),
            );
            return;
        }
        let (Some(stream_request), Some(meta_request)) = (
            selected.stream_request.clone(),
            selected.meta_request.clone(),
        ) else {
            drop(model);
            self.emit_toast("Season metadata is unavailable", true, Vec::new());
            return;
        };
        drop(model);

        self.pending_season_add.store(true, Ordering::Release);
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::AddSeason {
                stream: selected.stream,
                stream_request,
                meta_request,
            })),
        });
    }

    /// Computes exact torrent piece coverage and required destination space for `selection_id`.
    pub fn estimate_selection(&self, selection_id: String) {
        let Some((selected, _)) = self.playback_selections.resolve(&selection_id) else {
            return;
        };
        let this = self.clone();
        tokio::spawn(async move {
            let view = match &selected.stream.source {
                StreamSource::Torrent {
                    info_hash,
                    file_idx,
                    ..
                } => {
                    let hash = hex::encode(info_hash);
                    let req_idx = file_idx.map_or_else(|| "-1".to_owned(), |i| i.to_string());
                    let filters = selected
                        .stream
                        .behavior_hints
                        .filename
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>();
                    let total_hint = selected.stream.behavior_hints.video_size.unwrap_or(0);
                    let est = this
                        .download_manager
                        .estimate_torrent(&hash, &req_idx, &filters, total_hint)
                        .await;
                    DownloadEstimateView {
                        selection_id,
                        total_bytes: est.total_bytes,
                        cached_bytes: est.cached_bytes,
                        remaining_network_bytes: est.remaining_network_bytes,
                        required_destination_bytes: est.required_destination_bytes,
                        available_bytes: est.available_bytes.unwrap_or(0),
                        available_known: est.available_bytes.is_some(),
                        has_enough_space: est.has_enough_space,
                        error: String::new(),
                    }
                }
                StreamSource::Url { .. } => {
                    let total_hint = selected.stream.behavior_hints.video_size.unwrap_or(0);
                    let disk = this.download_manager.disk_usage().await;
                    let has_enough_space = match disk.available_bytes {
                        Some(avail) if total_hint > 0 => avail >= total_hint,
                        _ => true,
                    };
                    DownloadEstimateView {
                        selection_id,
                        total_bytes: total_hint,
                        cached_bytes: 0,
                        remaining_network_bytes: total_hint,
                        required_destination_bytes: total_hint,
                        available_bytes: disk.available_bytes.unwrap_or(0),
                        available_known: disk.available_bytes.is_some(),
                        has_enough_space,
                        error: String::new(),
                    }
                }
                _ => DownloadEstimateView {
                    selection_id,
                    error: "Source does not support offline downloads".to_owned(),
                    ..Default::default()
                },
            };
            this.ui.emit(UiEvent::DownloadEstimateUpdated(view));
        });
    }

    pub fn pause(&self, id: String) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Pause(id))),
        });
    }

    pub fn resume(&self, id: String) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Resume(id))),
        });
    }

    pub fn remove(&self, id: String) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Remove(id))),
        });
    }

    /// Removes multiple downloads and reports a consolidated batch summary toast.
    pub fn remove_many(&self, ids: Vec<String>) {
        let unique: HashSet<String> = ids.into_iter().filter(|id| !id.is_empty()).collect();
        if unique.is_empty() {
            return;
        }
        if unique.len() == 1
            && let Some(id) = unique.iter().next().cloned()
        {
            self.remove(id);
            return;
        }
        {
            let mut guard = self
                .batch_remove
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = Some(BatchRemoveState {
                pending_ids: unique.clone(),
                removed_count: 0,
                failed_count: 0,
            });
        }
        for id in unique {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::Downloads(ActionDownloads::Remove(id))),
            });
        }
    }

    pub fn pause_all_active(&self) {
        let ids: Vec<String> = self
            .runtime
            .model()
            .ok()
            .map(|model| {
                let uid = model.ctx.profile.uid();
                model
                    .ctx
                    .downloads
                    .visible(&uid)
                    .filter(|d| d.status == DownloadStatus::Running)
                    .map(|d| d.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        for id in ids {
            self.pause(id);
        }
    }

    pub fn resume_all_paused(&self) {
        let ids: Vec<String> = self
            .runtime
            .model()
            .ok()
            .map(|model| {
                let uid = model.ctx.profile.uid();
                model
                    .ctx
                    .downloads
                    .visible(&uid)
                    .filter(|d| d.status == DownloadStatus::Paused)
                    .map(|d| d.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        for id in ids {
            self.resume(id);
        }
    }

    /// Retries failed subtitle/artwork assets without re-downloading the media file.
    pub fn retry_missing_assets(&self, id: String) {
        let this = self.clone();
        tokio::spawn(async move {
            match this.download_manager.retry_missing_assets(&id).await {
                Ok(0) => {
                    this.emit_toast("No failed assets to retry", false, Vec::new());
                }
                Ok(count) => {
                    this.emit_toast(
                        format!("Retrying {count} missing asset(s)"),
                        false,
                        Vec::new(),
                    );
                }
                Err(err) => {
                    this.emit_toast(format!("Could not retry assets: {err:?}"), true, Vec::new());
                }
            }
        });
    }

    /// Launches verified offline playback for a visible finished download ID.
    pub fn play_download(&self, download_id: &str) {
        let Ok(model) = self.runtime.model() else {
            return;
        };
        let uid = model.ctx.profile.uid();
        let Some(download) = model
            .ctx
            .downloads
            .visible(&uid)
            .find(|d| d.id == download_id && d.status == DownloadStatus::Finished)
            .cloned()
        else {
            drop(model);
            self.emit_toast(
                "This download is not available for playback",
                true,
                Vec::new(),
            );
            return;
        };
        let Some(stream) = model
            .ctx
            .downloads
            .local_stream(&self.embedded_server_url, &download)
        else {
            drop(model);
            self.emit_toast(
                "Could not construct offline playback stream",
                true,
                Vec::new(),
            );
            return;
        };
        drop(model);

        let this = self.clone();
        let download_id = download_id.to_owned();
        tokio::spawn(async move {
            if let Some(details) = this.download_manager.get_details(&download_id).await
                && !details.file_available
            {
                let msg = if details.drive_available {
                    "Downloaded file is missing from disk"
                } else {
                    "Downloads drive is unavailable"
                };
                this.emit_toast(msg, true, Vec::new());
                return;
            }
            this.launch_verified_local(&download, stream);
        });
    }

    /// Resolves and launches verified offline playback if a finished download exists
    /// for `(meta_id, video_id)`. Returns `true` if handled locally.
    pub fn try_play_offline_for_video(&self, meta_id: &str, video_id: &str) -> bool {
        let Ok(model) = self.runtime.model() else {
            return false;
        };
        let uid = model.ctx.profile.uid();
        let Some(download) = model
            .ctx
            .downloads
            .visible(&uid)
            .filter(|d| {
                d.status == DownloadStatus::Finished
                    && d.meta_id() == Some(meta_id)
                    && d.video_id() == Some(video_id)
            })
            .max_by_key(|d| {
                (
                    d.owner()
                        .is_none_or(|o| Some(&o.profile_id) == uid.as_ref()),
                    d.created_at,
                )
            })
            .cloned()
        else {
            return false;
        };
        let Some(stream) = model
            .ctx
            .downloads
            .local_stream(&self.embedded_server_url, &download)
        else {
            return false;
        };
        drop(model);
        // Core's local_stream() does not verify disk or volume presence; check
        // natively so Quick Play retains its saved-stream fallback when unavailable.
        if !self
            .download_manager
            .is_download_available_sync(&download.id)
        {
            return false;
        }
        self.launch_verified_local(&download, stream);
        true
    }

    fn launch_verified_local(&self, download: &Download, stream: Stream) {
        let finished_subtitle_keys: HashSet<String> = download
            .assets
            .iter()
            .filter(|a| {
                a.key.starts_with("subtitles-") && a.status == DownloadAssetStatus::Finished
            })
            .map(|a| a.key.clone())
            .collect();
        let local_poster_url = download
            .finished_asset("poster")
            .map(|_| local_download_image_url(&download.id, "poster"));
        let local_background_url = download
            .finished_asset("background")
            .map(|_| local_download_image_url(&download.id, "background"));
        let meta_id = download.meta_id().unwrap_or_default().to_owned();
        let video_id = download.video_id().unwrap_or_default().to_owned();
        self.local_playback.set(Some(VerifiedLocalPlayback {
            embedded_origin: self.embedded_server_url.origin().ascii_serialization(),
            ipc_key: self.ipc_key.clone(),
            download_id: download.id.clone(),
            meta_id,
            video_id: video_id.clone(),
            finished_subtitle_keys,
            local_poster_url,
            local_background_url,
        }));

        let (meta_request, stream_request) = match &download.package {
            Some(pkg) => (
                Some(pkg.meta_request.clone()),
                Some(pkg.stream_request.clone()),
            ),
            None => (None, None),
        };
        let title = download
            .package
            .as_ref()
            .map(|p| {
                if let Some(video) = &p.video
                    && let Some(series) = &video.series_info
                {
                    if video.title.trim().is_empty() {
                        format!("{} ({}x{})", p.meta.name, series.season, series.episode)
                    } else {
                        format!(
                            "{} - {} ({}x{})",
                            p.meta.name,
                            video.title.trim(),
                            series.season,
                            series.episode
                        )
                    }
                } else {
                    p.meta.name.clone()
                }
            })
            .or_else(|| download.file_name.clone())
            .unwrap_or_else(|| "Offline download".to_owned());
        let is_series = download
            .package
            .as_ref()
            .is_some_and(|p| p.meta.r#type == "series");

        let selected = Selected {
            stream,
            stream_request,
            meta_request,
            // Avoid querying remote subtitle addons for a verified offline copy.
            subtitles_path: None,
        };
        self.ui.emit(UiEvent::PlayerOpening(PlayerOpeningView {
            title,
            stream_name: "Offline".to_owned(),
            is_series,
            active_video_id: video_id,
            clear_menus: true,
        }));
        let transition = self.navigation.dispatch(NavigationIntent::OpenPlayer);
        if transition.changed {
            self.ui.emit(UiEvent::NavigationChanged(transition.after));
        }
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Load(ActionLoad::Player(Box::new(selected))),
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "forwards player buffering flag directly to DownloadManager"
    )]
    pub fn notify_player_buffering(&self, buffering: bool) {
        self.download_manager.set_player_buffering(buffering);
    }

    pub fn notify_system_sleep(&self) {
        let manager = Arc::clone(&self.download_manager);
        tokio::spawn(async move {
            manager.checkpoint_for_sleep().await;
        });
    }

    pub fn notify_system_wake(&self) {
        let manager = Arc::clone(&self.download_manager);
        tokio::spawn(async move {
            manager.resume_after_wake().await;
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "direct online/offline connectivity state setter"
    )]
    pub fn set_online(&self, online: bool) {
        let prev = self.is_online.swap(online, Ordering::AcqRel);
        if prev != online {
            self.sync_now();
        }
    }

    /// Handles Core download completion and error events, emitting user-safe toasts
    /// (never logging or displaying `download_url`).
    pub fn handle_core_download_added(&self) {
        self.emit_toast("Download started", false, Vec::new());
    }

    pub fn handle_core_season_added(&self, download_ids: &[String], skipped: usize) {
        self.pending_season_add.store(false, Ordering::Release);
        let added = download_ids.len();
        if added == 0 {
            let msg = if skipped > 0 {
                format!("No matching streams found ({skipped} episode(s) skipped)")
            } else {
                "All unwatched episodes in this season are already downloaded".to_owned()
            };
            self.emit_toast(msg, false, Vec::new());
            return;
        }
        let msg = if skipped > 0 {
            format!("Added {added} episode(s) to Downloads ({skipped} skipped)")
        } else {
            format!("Added {added} episode(s) to Downloads")
        };
        self.emit_toast(msg, false, download_ids.to_vec());
    }

    pub fn handle_core_download_removed(&self, id: &str) {
        let summary = {
            let mut guard = self
                .batch_remove
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(batch) = guard.as_mut()
                && batch.pending_ids.remove(id)
            {
                batch.removed_count += 1;
                if batch.pending_ids.is_empty() {
                    let done = guard.take().expect("checked Some");
                    Some((done.removed_count, done.failed_count))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some((removed, failed)) = summary {
            let msg = if failed > 0 {
                format!("Removed {removed} download(s) ({failed} failed)")
            } else {
                format!("Removed {removed} download(s)")
            };
            self.emit_toast(msg, failed > 0, Vec::new());
        } else {
            let has_batch = self
                .batch_remove
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some();
            if !has_batch {
                self.emit_toast("Download removed", false, Vec::new());
            }
        }
    }

    pub fn handle_core_download_error(&self, kind: DownloadEventErrorKind, message: &str) {
        match kind {
            DownloadEventErrorKind::SeasonAdd => {
                self.pending_season_add.store(false, Ordering::Release);
            }
            DownloadEventErrorKind::Remove(id) => {
                let summary = {
                    let mut guard = self
                        .batch_remove
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(batch) = guard.as_mut()
                        && batch.pending_ids.remove(&id)
                    {
                        batch.failed_count += 1;
                        if batch.pending_ids.is_empty() {
                            let done = guard.take().expect("checked Some");
                            Some((done.removed_count, done.failed_count))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some((removed, failed)) = summary {
                    let msg = if removed > 0 {
                        format!("Removed {removed} download(s) ({failed} failed)")
                    } else {
                        format!("Failed to remove {failed} download(s)")
                    };
                    self.emit_toast(msg, true, Vec::new());
                    return;
                }
            }
            DownloadEventErrorKind::Add => {}
        }
        let safe_msg = if message.trim().is_empty() {
            "Download operation failed".to_owned()
        } else {
            message.to_owned()
        };
        self.emit_toast(safe_msg, true, Vec::new());
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "mirrors DownloadToastView.is_error severity flag"
    )]
    fn emit_toast(&self, message: impl Into<String>, is_error: bool, undo_ids: Vec<String>) {
        let undo_timeout_ms = if undo_ids.is_empty() {
            0
        } else {
            UNDO_TIMEOUT_MS
        };
        self.ui.emit(UiEvent::DownloadToast(DownloadToastView {
            message: message.into(),
            is_error,
            undo_ids,
            undo_timeout_ms,
        }));
    }
}

/// Classification of a failed Core download event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadEventErrorKind {
    Add,
    SeasonAdd,
    Remove(String),
}

/// Returns `true` when `stream` uses a source type supported for managed offline downloads.
#[must_use]
pub fn is_downloadable_stream(stream: &Stream) -> bool {
    match &stream.source {
        StreamSource::Url { url } => {
            matches!(url.scheme(), "http" | "https")
                && !url.path().ends_with("/downloader/stream")
                && !url.path().to_ascii_lowercase().ends_with(".m3u8")
        }
        StreamSource::Torrent { .. } => true,
        _ => false,
    }
}

/// Returns `true` if `model` has a visible finished offline download matching `(meta_id, video_id)`.
#[must_use]
pub fn has_finished_offline_copy(model: &AppModel, meta_id: &str, video_id: &str) -> bool {
    let uid = model.ctx.profile.uid();
    model.ctx.downloads.visible(&uid).any(|d| {
        d.status == DownloadStatus::Finished
            && d.meta_id() == Some(meta_id)
            && d.video_id() == Some(video_id)
    })
}

/// Finds a matching download record for a specific stream source/video pair.
#[must_use]
pub fn find_matching_download<'a>(
    model: &'a AppModel,
    stream: &Stream,
    stream_request: Option<&ResourceRequest>,
) -> Option<&'a Download> {
    let video_id = stream_request.map(|r| r.path.id.as_str())?;
    let uid = model.ctx.profile.uid();
    model.ctx.downloads.items.iter().find(|d| {
        d.owner().is_none_or(|owner| {
            uid.as_ref()
                .is_some_and(|id| owner.profile_id == *id || owner.account_id == *id)
        }) && d.video_id() == Some(video_id)
            && d.package
                .as_ref()
                .is_some_and(|pkg| same_stream_identity(&pkg.stream, stream))
    })
}

/// Attaches live download ID, status, and normalized `0..=1` progress from
/// `model.ctx.downloads` onto rebuilt Details stream views.
pub fn enrich_stream_views_with_downloads(
    model: &AppModel,
    selections: &PlaybackSelections,
    views: &mut [crate::playback::StreamSelectionView],
) {
    for view in views {
        let Some((selected, _)) = selections.resolve(&view.id) else {
            continue;
        };
        if let Some(download) =
            find_matching_download(model, &selected.stream, selected.stream_request.as_ref())
        {
            view.download_id.clone_from(&download.id);
            status_str(download.status).clone_into(&mut view.download_status);
            view.download_progress = progress_to_f32((download.progress / 100.0).clamp(0.0, 1.0));
        }
    }
}

fn same_stream_identity(a: &Stream, b: &Stream) -> bool {
    match (&a.source, &b.source) {
        (StreamSource::Url { url: ua }, StreamSource::Url { url: ub }) => ua == ub,
        (
            StreamSource::Torrent {
                info_hash: ha,
                file_idx: ia,
                ..
            },
            StreamSource::Torrent {
                info_hash: hb,
                file_idx: ib,
                ..
            },
        ) => ha == hb && ia == ib,
        _ => false,
    }
}

/// Builds "On this device" search matches from visible personal downloads.
/// Works completely offline even when catalog search is unavailable.
#[must_use]
pub fn build_on_device_search_results(
    model: &AppModel,
    query: &str,
) -> Vec<LocalSearchDownloadView> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let uid = model.ctx.profile.uid();
    let mut results = Vec::new();
    for download in model.ctx.downloads.visible(&uid) {
        if download.status != DownloadStatus::Finished {
            continue;
        }
        let pkg = download.package.as_ref();
        let title = pkg
            .map(|p| p.meta.name.as_str())
            .or(download.file_name.as_deref())
            .unwrap_or("Offline file");
        let episode_title = pkg
            .and_then(|p| p.video.as_ref())
            .map_or("", |v| v.title.as_str());
        let (season, episode) = pkg
            .and_then(|p| p.video.as_ref())
            .and_then(|v| v.series_info.as_ref())
            .map_or((None, None), |si| (Some(si.season), Some(si.episode)));
        let code = match (season, episode) {
            (Some(s), Some(e)) => format!("s{s:02}e{e:02}"),
            _ => String::new(),
        };
        let short_code = match (season, episode) {
            (Some(s), Some(e)) => format!("{s}x{e}"),
            _ => String::new(),
        };
        let matches = title.to_ascii_lowercase().contains(&q)
            || episode_title.to_ascii_lowercase().contains(&q)
            || (!code.is_empty() && code.contains(&q))
            || (!short_code.is_empty() && short_code.contains(&q));
        if !matches {
            continue;
        }
        let subtitle = match (season, episode) {
            (Some(s), Some(e)) if !episode_title.is_empty() => {
                format!("S{s:02}E{e:02} · {episode_title}")
            }
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
            _ => episode_title.to_owned(),
        };
        let poster_url = download
            .finished_asset("poster")
            .map(|_| local_download_image_url(&download.id, "poster"))
            .unwrap_or_default();
        results.push(LocalSearchDownloadView {
            download_id: download.id.clone(),
            meta_id: download.meta_id().unwrap_or_default().to_owned(),
            media_type: pkg.map_or_else(|| "movie".to_owned(), |p| p.meta.r#type.clone()),
            video_id: download.video_id().unwrap_or_default().to_owned(),
            title: title.to_owned(),
            subtitle,
            poster_url,
            status: "finished".to_owned(),
        });
    }
    results
}

fn queue_reason_str(reason: QueueReason) -> &'static str {
    match reason {
        QueueReason::None => "",
        QueueReason::WaitingForPlayback => "waitingForPlayback",
        QueueReason::WaitingForSlot => "waitingForSlot",
        QueueReason::WaitingForPackTurn => "waitingForPackTurn",
        QueueReason::PausedByUser => "pausedByUser",
        QueueReason::PausedForSleep => "pausedForSleep",
        QueueReason::PausedForShutdown => "pausedForShutdown",
        QueueReason::DriveUnavailable => "driveUnavailable",
        QueueReason::FileMissing => "fileMissing",
        QueueReason::RemovalDeferred => "removalDeferred",
    }
}

fn status_str(status: DownloadStatus) -> &'static str {
    match status {
        DownloadStatus::Running => "running",
        DownloadStatus::Paused => "paused",
        DownloadStatus::Finished => "finished",
        DownloadStatus::Error => "error",
    }
}

fn language_matches(available: &[String], preferred: &str) -> bool {
    let pref = preferred.trim().to_ascii_lowercase();
    if pref.is_empty() {
        return true;
    }
    let prefix = pref.get(..2).unwrap_or(&pref);
    available.iter().any(|lang| {
        let lower = lang.trim().to_ascii_lowercase();
        lower == pref
            || lower.starts_with(prefix)
            || pref.starts_with(lower.get(..2).unwrap_or(&lower))
    })
}

fn aggregate_title_status(items: &[DownloadItemView]) -> (&'static str, f32) {
    let unfinished: Vec<&DownloadItemView> =
        items.iter().filter(|i| i.status != "finished").collect();
    if unfinished.is_empty() {
        return ("finished", 100.0);
    }
    // Priority: Running > Error > Paused (matches upstream Web format.ts).
    let status = if unfinished.iter().any(|i| i.status == "running") {
        "running"
    } else if unfinished.iter().any(|i| i.status == "error") {
        "error"
    } else {
        "paused"
    };
    let mut total_weight = 0u64;
    let mut done_weight = 0u64;
    for item in &unfinished {
        if item.total_bytes > 0 {
            total_weight = total_weight.saturating_add(item.total_bytes);
            done_weight = done_weight.saturating_add(item.downloaded_bytes.min(item.total_bytes));
        }
    }
    let progress = if total_weight > 0 {
        #[expect(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "aggregate percentage ratio fits f64"
        )]
        {
            progress_to_f32((done_weight as f64 / total_weight as f64 * 100.0).clamp(0.0, 100.0))
        }
    } else {
        let sum: f32 = unfinished.iter().map(|i| i.progress).sum();
        let denom = u32::try_from(unfinished.len()).unwrap_or(1).max(1);
        #[expect(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "small item count fits f32"
        )]
        {
            sum / denom as f32
        }
    };
    (status, progress)
}

#[expect(
    clippy::too_many_lines,
    clippy::fn_params_excessive_bools,
    reason = "projects upstream Core download groups merged with native server details, disk usage, and track flags"
)]
fn project_downloads_sync(
    model: &AppModel,
    details_map: &HashMap<String, DownloadNativeDetails>,
    disk_usage: &stream_server::downloader::DownloadsDiskUsage,
    embedded_server_url: &Url,
    is_online: bool,
) -> DownloadsSyncView {
    let profile: &Profile = &model.ctx.profile;
    let current_uid = profile.uid();
    let authenticated = profile.auth.is_some();
    let server_mismatch =
        profile.settings.streaming_server_url.origin() != embedded_server_url.origin();
    let can_add = authenticated
        && !server_mismatch
        && is_online
        && profile.has_feature::<DesktopEnv>(|f| f.downloads);
    let pref_audio = profile.settings.audio_language.as_deref().unwrap_or("");
    let pref_sub = profile.settings.subtitles_language.as_deref().unwrap_or("");

    let mut active_count = 0u32;
    let mut total_speed = 0u64;
    let mut titles = Vec::with_capacity(model.downloads.titles.len());

    for group in &model.downloads.titles {
        let owner_profile_id = group
            .owner_profile_id
            .as_ref()
            .map(|id| id.0.clone())
            .unwrap_or_default();
        let is_own_profile = group
            .owner_profile_id
            .as_ref()
            .is_none_or(|id| current_uid.as_ref() == Some(id));
        let meta_id = group
            .meta
            .as_ref()
            .map(|m| m.id.clone())
            .unwrap_or_default();
        let is_individual_files = group.meta.is_none();
        let media_type = group
            .meta
            .as_ref()
            .map_or_else(|| "file".to_owned(), |m| m.r#type.clone());
        let title_name = group
            .meta
            .as_ref()
            .map_or_else(|| "Individual files".to_owned(), |m| m.name.clone());
        let newest_poster = group
            .items
            .iter()
            .find(|i| i.download.finished_asset("poster").is_some())
            .map(|i| local_download_image_url(&i.download.id, "poster"))
            .unwrap_or_default();
        let newest_bg = group
            .items
            .iter()
            .find(|i| i.download.finished_asset("background").is_some())
            .map(|i| local_download_image_url(&i.download.id, "background"))
            .unwrap_or_default();

        let mut items = Vec::with_capacity(group.items.len());
        let mut downloaded_sum = 0u64;
        let mut finished_count = 0u32;

        for entry in &group.items {
            let d = &entry.download;
            let native = details_map.get(&d.id);
            let status = status_str(d.status);
            if status == "running" {
                active_count = active_count.saturating_add(1);
                total_speed = total_speed.saturating_add(d.speed);
            }
            if status == "finished" {
                finished_count = finished_count.saturating_add(1);
            }
            downloaded_sum = downloaded_sum.saturating_add(d.downloaded);

            let (season, episode, episode_title) = d
                .package
                .as_ref()
                .and_then(|p| p.video.as_ref())
                .map_or((-1, -1, String::new()), |v| {
                    let (s, e) = v.series_info.as_ref().map_or((-1, -1), |si| {
                        (
                            i32::try_from(si.season).unwrap_or(-1),
                            i32::try_from(si.episode).unwrap_or(-1),
                        )
                    });
                    (s, e, v.title.clone())
                });

            let thumbnail_url = d
                .finished_asset("thumbnail")
                .map(|_| local_download_image_url(&d.id, "thumbnail"))
                .unwrap_or_default();

            let mut subtitle_languages: Vec<String> = native.map_or_else(
                || {
                    d.assets
                        .iter()
                        .filter(|a| {
                            a.key.starts_with("subtitles-")
                                && a.status == DownloadAssetStatus::Finished
                        })
                        .filter_map(|a| a.lang.clone())
                        .collect()
                },
                |n| n.offline_subtitle_languages.clone(),
            );
            subtitle_languages.sort();
            subtitle_languages.dedup();
            let audio_languages = native
                .map(|n| n.audio_languages.clone())
                .unwrap_or_default();
            let tracks_probed = native.is_some_and(|n| n.tracks_probed);
            let file_available = native.map_or(status == "finished", |n| n.file_available);
            let drive_available = native.is_none_or(|n| n.drive_available);
            let failed_asset_count = native.map_or_else(
                || {
                    u32::try_from(
                        d.assets
                            .iter()
                            .filter(|a| a.status == DownloadAssetStatus::Error)
                            .count(),
                    )
                    .unwrap_or(0)
                },
                |n| u32::try_from(n.failed_asset_count).unwrap_or(0),
            );
            let queue_reason = native
                .map_or("", |n| queue_reason_str(n.queue_reason))
                .to_owned();
            let missing_preferred_audio = tracks_probed
                && !pref_audio.is_empty()
                && !language_matches(&audio_languages, pref_audio);
            let missing_preferred_subtitle = tracks_probed
                && !pref_sub.is_empty()
                && !language_matches(&subtitle_languages, pref_sub);

            items.push(DownloadItemView {
                id: d.id.clone(),
                meta_id: d.meta_id().unwrap_or_default().to_owned(),
                video_id: d.video_id().unwrap_or_default().to_owned(),
                media_type: media_type.clone(),
                title: title_name.clone(),
                episode_title,
                season,
                episode,
                file_name: d.file_name.clone().unwrap_or_default(),
                thumbnail_url,
                status: status.to_owned(),
                queue_reason,
                progress: progress_to_f32(d.progress),
                total_bytes: d.total,
                downloaded_bytes: d.downloaded,
                speed_bytes_per_sec: d.speed,
                error: d.error.clone().unwrap_or_default(),
                created_at_ms: d.created_at.map_or(0, |dt| dt.timestamp_millis()),
                watched: entry.watched,
                playback_progress: progress_to_f32(entry.playback_progress),
                playback_time_left_ms: entry.playback_time_left,
                subtitle_languages,
                audio_languages,
                tracks_probed,
                missing_preferred_audio,
                missing_preferred_subtitle,
                failed_asset_count,
                file_available,
                drive_available,
                can_play: status == "finished" && file_available && drive_available,
                is_own_profile,
            });
        }

        let (aggregate_status, aggregate_progress) = aggregate_title_status(&items);
        let key = if is_individual_files {
            format!("files:{owner_profile_id}")
        } else {
            format!("{meta_id}:{owner_profile_id}")
        };
        titles.push(DownloadTitleView {
            key,
            meta_id,
            media_type,
            title: title_name,
            poster_url: newest_poster,
            background_url: newest_bg,
            owner_profile_id,
            is_own_profile,
            is_individual_files,
            total_bytes: group.size,
            downloaded_bytes: downloaded_sum,
            aggregate_status: aggregate_status.to_owned(),
            aggregate_progress,
            finished_count,
            items,
        });
    }

    DownloadsSyncView {
        loaded: model.downloads.loaded,
        failed: model.downloads.failed,
        authenticated,
        can_add,
        server_mismatch,
        is_online,
        active_count,
        total_speed_bytes_per_sec: total_speed,
        disk_usage: DownloadsDiskUsageView {
            media_bytes: disk_usage.media_bytes,
            asset_bytes: disk_usage.asset_bytes,
            reserved_bytes: disk_usage.reserved_bytes,
            available_bytes: disk_usage.available_bytes.unwrap_or(0),
            available_known: disk_usage.available_bytes.is_some(),
            drive_available: disk_usage.drive_available,
            download_count: u32::try_from(disk_usage.download_count).unwrap_or(u32::MAX),
        },
        titles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_local_playback_requires_exact_origin_key_id_and_asset() {
        let ctx = VerifiedLocalPlayback {
            embedded_origin: "http://127.0.0.1:11470".to_owned(),
            ipc_key: "key-abc".to_owned(),
            download_id: "dl-1".to_owned(),
            meta_id: "tt1".to_owned(),
            video_id: "tt1".to_owned(),
            finished_subtitle_keys: HashSet::from(["subtitles-0".to_owned()]),
            local_poster_url: None,
            local_background_url: None,
        };

        assert!(
            ctx.matches_media_url(
                &Url::parse("http://127.0.0.1:11470/key-abc/downloader/stream?id=dl-1&external=1")
                    .unwrap()
            )
        );
        assert!(
            !ctx.matches_media_url(
                &Url::parse("http://127.0.0.1:11471/key-abc/downloader/stream?id=dl-1&external=1")
                    .unwrap()
            )
        );
        assert!(
            !ctx.matches_media_url(
                &Url::parse("http://127.0.0.1:11470/wrong/downloader/stream?id=dl-1&external=1")
                    .unwrap()
            )
        );
        assert!(
            !ctx.matches_media_url(
                &Url::parse("http://127.0.0.1:11470/key-abc/downloader/stream?id=dl-2&external=1")
                    .unwrap()
            )
        );

        assert!(
            ctx.matches_subtitle_url(
                &Url::parse(
                    "http://127.0.0.1:11470/key-abc/downloader/asset?id=dl-1&key=subtitles-0"
                )
                .unwrap()
            )
        );
        assert!(
            !ctx.matches_subtitle_url(
                &Url::parse(
                    "http://127.0.0.1:11470/key-abc/downloader/asset?id=dl-1&key=subtitles-9"
                )
                .unwrap()
            )
        );
    }

    #[test]
    fn aggregate_title_status_weights_unfinished_by_bytes_with_upstream_priority() {
        let items = vec![
            DownloadItemView {
                status: "finished".to_owned(),
                total_bytes: 1000,
                downloaded_bytes: 1000,
                progress: 100.0,
                ..Default::default()
            },
            DownloadItemView {
                status: "paused".to_owned(),
                total_bytes: 100,
                downloaded_bytes: 50,
                progress: 50.0,
                ..Default::default()
            },
            DownloadItemView {
                status: "running".to_owned(),
                total_bytes: 300,
                downloaded_bytes: 150,
                progress: 50.0,
                ..Default::default()
            },
        ];
        let (status, progress) = aggregate_title_status(&items);
        assert_eq!(status, "running");
        assert!((progress - 50.0).abs() < 0.01);
    }

    #[test]
    fn local_download_image_url_round_trips_and_rejects_traversal() {
        let url = local_download_image_url("dl-42", "poster");
        assert_eq!(url, "local-download://dl-42/poster");
        assert_eq!(
            parse_local_download_image_url(&url),
            Some(("dl-42", "poster"))
        );
        assert_eq!(
            parse_local_download_image_url("local-download://dl-42/a/b"),
            None
        );
        assert_eq!(
            parse_local_download_image_url("local-download:///poster"),
            None
        );
        assert_eq!(
            parse_local_download_image_url("local-download://dl-42/"),
            None
        );
        assert_eq!(
            parse_local_download_image_url("https://example.com/p.jpg"),
            None
        );
    }

    #[test]
    fn is_downloadable_stream_accepts_http_and_torrent_only() {
        let make = |source: StreamSource| Stream {
            source,
            name: None,
            description: None,
            thumbnail: None,
            subtitles: Vec::new(),
            behavior_hints: stremio_core::types::resource::StreamBehaviorHints::default(),
            badges: Vec::new(),
        };
        assert!(is_downloadable_stream(&make(StreamSource::Url {
            url: Url::parse("https://cdn.example.com/movie.mkv").unwrap(),
        })));
        assert!(!is_downloadable_stream(&make(StreamSource::Url {
            url: Url::parse("https://cdn.example.com/live.m3u8").unwrap(),
        })));
        assert!(!is_downloadable_stream(&make(StreamSource::Url {
            url: Url::parse("http://127.0.0.1:11470/key/downloader/stream?id=1").unwrap(),
        })));
        assert!(is_downloadable_stream(&make(StreamSource::Torrent {
            info_hash: [1u8; 20],
            file_idx: Some(0),
            announce: Vec::new(),
            file_must_include: Vec::new(),
        })));
        assert!(!is_downloadable_stream(&make(StreamSource::YouTube {
            yt_id: "abc".to_owned(),
        })));
    }
}
