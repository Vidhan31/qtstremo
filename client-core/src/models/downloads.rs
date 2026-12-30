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
use futures_util::future;
use http::Request;
use stream_server::downloader::{
    DownloadManager, DownloadManagerEvent, DownloadNativeDetails, ImageCacheLookup, QueueReason,
};
use stremio_core::{
    constants::{
        DOWNLOAD_SUBTITLES_PER_LANGUAGE, SUBTITLES_RESOURCE_NAME, VIDEO_FILENAME_EXTRA_PROP,
        VIDEO_HASH_EXTRA_PROP, VIDEO_SIZE_EXTRA_PROP,
    },
    models::player::Selected,
    runtime::{
        Env, EnvError, Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionDownloads, ActionLoad, ActionStreamingServer},
    },
    types::{
        addon::{AggrRequest, Descriptor, ExtraExt, ResourcePath, ResourceRequest},
        downloads::{
            AddDownloadAsset, AddDownloadRequest, Download, DownloadAssetStatus, DownloadOwner,
            DownloadPackage, DownloadStatus, downloader_url,
        },
        profile::Profile,
        resource::{MetaItem, Stream, StreamSource, Subtitles},
        streams::ConvertedStreamSource,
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
        // Dispatch directly via the downloader HTTP endpoint instead of
        // `ActionDownloads::Add`, which upstream `stremio-core` gates on
        // `profile.has_feature(|f| f.downloads)`.
        let server_url = model.ctx.profile.settings.streaming_server_url.clone();
        let context = AddContext::new(&server_url, &self.ipc_key, &model.ctx.profile, meta_request);
        let stream = selected.stream.clone();
        drop(model);

        let this = self.clone();
        tokio::spawn(async move {
            let result = async {
                let download_url = compute_download_url(&stream, &server_url)
                    .ok_or_else(|| EnvError::Other("Stream cannot be downloaded".to_owned()))?;
                let meta_item = fetch_meta_item(&context.meta_request).await?;
                post_download(&context, &meta_item, download_url, stream, stream_request).await
            }
            .await;

            match result {
                Ok(_) => this.handle_core_download_added(),
                Err(error) => {
                    this.handle_core_download_error(DownloadEventErrorKind::Add, &error.message());
                }
            }
            this.refresh();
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
        // Dispatch directly via the downloader HTTP endpoint instead of
        // `ActionDownloads::AddSeason`, which upstream `stremio-core` gates on
        // `profile.has_feature(|f| f.downloads)`.
        let server_url = model.ctx.profile.settings.streaming_server_url.clone();
        let context = AddContext::new(
            &server_url,
            &self.ipc_key,
            &model.ctx.profile,
            meta_request.clone(),
        );
        let library_item = model.ctx.library.items.get(&meta_request.path.id).cloned();
        let uid = model.ctx.profile.uid();
        let downloaded = model
            .ctx
            .downloads
            .items
            .iter()
            .filter(|download| {
                download
                    .owner()
                    .is_none_or(|owner| Some(&owner.profile_id) == uid.as_ref())
            })
            .filter(|download| download.meta_id() == Some(&meta_request.path.id))
            .filter_map(Download::video_id)
            .map(ToOwned::to_owned)
            .collect::<Vec<_>>();
        let stream = selected.stream;
        drop(model);

        self.pending_season_add.store(true, Ordering::Release);
        let this = self.clone();
        tokio::spawn(async move {
            let result = fetch_and_post_season(
                context,
                server_url,
                stream,
                stream_request,
                library_item,
                downloaded,
            )
            .await;

            match result {
                Ok((download_ids, skipped)) => {
                    this.handle_core_season_added(&download_ids, skipped);
                }
                Err(error) => {
                    this.handle_core_download_error(
                        DownloadEventErrorKind::SeasonAdd,
                        &error.message(),
                    );
                }
            }
            this.refresh();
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
    let can_add = !server_mismatch && is_online;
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

struct AddContext {
    url: Url,
    addons: Vec<Descriptor>,
    owner: Option<DownloadOwner>,
    languages: Vec<String>,
    meta_request: ResourceRequest,
}

impl AddContext {
    fn new(
        server_url: &Url,
        ipc_key: &str,
        profile: &Profile,
        meta_request: ResourceRequest,
    ) -> Self {
        let mut languages = Vec::new();
        for lang in [
            &profile.settings.subtitles_language,
            &profile.settings.secondary_subtitles_language,
        ]
        .into_iter()
        .flatten()
        {
            if !languages.contains(lang) {
                languages.push(lang.clone());
            }
        }
        Self {
            url: downloader_url(server_url, ipc_key, "add", &[]),
            addons: profile.addons.clone(),
            owner: profile.auth.as_ref().map(|auth| DownloadOwner {
                profile_id: auth.user.id.clone(),
                account_id: auth
                    .user
                    .parent_id
                    .clone()
                    .unwrap_or_else(|| auth.user.id.clone()),
            }),
            languages,
            meta_request,
        }
    }
}

fn is_http(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

fn is_same_torrent(a: &Stream, b: &Stream) -> bool {
    matches!(
        (&a.source, &b.source),
        (
            StreamSource::Torrent { info_hash: a, .. },
            StreamSource::Torrent { info_hash: b, .. },
        ) if a == b
    )
}

fn compute_download_url(stream: &Stream, server_url: &Url) -> Option<Url> {
    let converted = stream.convert(Some(server_url)).ok()?;
    match &converted.source {
        ConvertedStreamSource::Url { url } if url.scheme() == "magnet" => None,
        ConvertedStreamSource::Url { url } if url.origin() == server_url.origin() => {
            let mut url = url.to_owned();
            url.query_pairs_mut()
                .append_pair("external", "1")
                .append_pair("download", "1");
            Some(url)
        }
        ConvertedStreamSource::Url { url } => Some(url.to_owned()),
        ConvertedStreamSource::Torrent { url, .. } => {
            let mut torrent_stream_url = url.clone();
            torrent_stream_url
                .query_pairs_mut()
                .clear()
                .append_pair("external", "1")
                .append_pair("download", "1");
            Some(torrent_stream_url)
        }
        _ => None,
    }
}

async fn fetch_meta_item(meta_request: &ResourceRequest) -> Result<MetaItem, EnvError> {
    let meta_response =
        DesktopEnv::addon_transport(&meta_request.base).resource(&meta_request.path);
    let mut meta_item = MetaItem::try_from(meta_response.await?)
        .map_err(|_| EnvError::Other("Meta response is not a meta item".to_owned()))?;
    meta_item
        .videos
        .iter_mut()
        .for_each(|video| video.streams.clear());
    Ok(meta_item)
}

async fn fetch_and_post_season(
    context: AddContext,
    server_url: Url,
    stream: Stream,
    stream_request: ResourceRequest,
    library_item: Option<stremio_core::types::library::LibraryItem>,
    downloaded: Vec<String>,
) -> Result<(Vec<String>, usize), EnvError> {
    let now = DesktopEnv::now();
    if !is_downloadable_stream(&stream) {
        return Err(EnvError::Other(
            "This source type does not support offline downloads".to_owned(),
        ));
    }
    let picked_url = compute_download_url(&stream, &server_url)
        .ok_or_else(|| EnvError::Other("Stream cannot be downloaded".to_owned()))?;
    let meta_item = fetch_meta_item(&context.meta_request).await?;
    let season = meta_item
        .videos
        .iter()
        .find(|video| video.id == stream_request.path.id)
        .and_then(|video| video.series_info.as_ref())
        .map(|series_info| series_info.season)
        .ok_or_else(|| EnvError::Other("Stream is not an episode".to_owned()))?;
    let watched = library_item.map(|item| item.state.watched_bitfield(&meta_item.videos));
    let episodes = meta_item
        .videos_by_season(season)
        .into_iter()
        .filter(|video| video.released.is_none_or(|released| released <= now))
        .filter(|video| {
            !watched
                .as_ref()
                .is_some_and(|bits| bits.get_video(&video.id))
        })
        .filter(|video| !downloaded.contains(&video.id))
        .collect::<Vec<_>>();
    let results = future::join_all(episodes.into_iter().map(|video| async {
        if video.id == stream_request.path.id {
            return Some(
                post_download(
                    &context,
                    &meta_item,
                    picked_url.clone(),
                    stream.clone(),
                    stream_request.clone(),
                )
                .await,
            );
        }
        stream.behavior_hints.binge_group.as_ref()?;
        let mut episode_request = stream_request.clone();
        episode_request.path.id.clone_from(&video.id);
        let response =
            DesktopEnv::addon_transport(&episode_request.base).resource(&episode_request.path);
        let streams = Vec::<Stream>::try_from(response.await.ok()?).ok()?;
        let matches = streams
            .into_iter()
            .filter(|episode_stream| episode_stream.is_binge_match(&stream))
            .collect::<Vec<_>>();
        let episode_stream = matches
            .iter()
            .filter(|episode_stream| is_downloadable_stream(episode_stream))
            .find(|episode_stream| is_same_torrent(episode_stream, &stream))
            .or_else(|| {
                matches
                    .iter()
                    .find(|episode_stream| is_downloadable_stream(episode_stream))
            })?
            .to_owned();
        let episode_url = compute_download_url(&episode_stream, &server_url)?;
        Some(
            post_download(
                &context,
                &meta_item,
                episode_url,
                episode_stream,
                episode_request,
            )
            .await,
        )
    }))
    .await;
    let episodes_count = results.len();
    let mut download_ids = Vec::new();
    let mut first_error = None;
    for item in results.into_iter().flatten() {
        match item {
            Ok(download) => download_ids.push(download.id),
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    let skipped = episodes_count - download_ids.len();
    match first_error {
        Some(error) if download_ids.is_empty() => Err(error),
        _ => Ok((download_ids, skipped)),
    }
}

async fn collect_subtitle_assets(
    context: &AddContext,
    stream: &Stream,
    stream_request: &ResourceRequest,
) -> Vec<AddDownloadAsset> {
    let subtitles_path = ResourcePath {
        resource: SUBTITLES_RESOURCE_NAME.to_owned(),
        r#type: stream_request.path.r#type.clone(),
        id: stream_request.path.id.clone(),
        extra: vec![]
            .extend_one(
                &VIDEO_HASH_EXTRA_PROP,
                stream.behavior_hints.video_hash.clone(),
            )
            .extend_one(
                &VIDEO_SIZE_EXTRA_PROP,
                stream
                    .behavior_hints
                    .video_size
                    .map(|size| size.to_string()),
            )
            .extend_one(
                &VIDEO_FILENAME_EXTRA_PROP,
                stream.behavior_hints.filename.clone(),
            ),
    };
    let subtitles_responses = AggrRequest::AllOfResource(subtitles_path)
        .plan(&context.addons)
        .into_iter()
        .map(|(_, request)| DesktopEnv::addon_transport(&request.base).resource(&request.path))
        .collect::<Vec<_>>();
    let addon_subtitles = future::join_all(subtitles_responses)
        .await
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|response| Vec::<Subtitles>::try_from(response).ok())
        .flatten();
    let subtitles = stream
        .subtitles
        .iter()
        .cloned()
        .chain(addon_subtitles)
        .filter(|subtitles| is_http(&subtitles.url))
        .collect::<Vec<_>>();
    context
        .languages
        .iter()
        .flat_map(|language| {
            subtitles
                .iter()
                .filter(|subtitles| subtitles.lang.eq_ignore_ascii_case(language))
                .take(DOWNLOAD_SUBTITLES_PER_LANGUAGE)
        })
        .enumerate()
        .map(|(index, subtitles)| AddDownloadAsset {
            key: format!("subtitles-{index}"),
            url: Some(subtitles.url.clone()),
            content: None,
            lang: Some(subtitles.lang.clone()),
            label: subtitles.label.clone(),
            id: Some(subtitles.id.clone()),
        })
        .collect()
}

async fn post_download(
    context: &AddContext,
    meta_item: &MetaItem,
    download_url: Url,
    stream: Stream,
    stream_request: ResourceRequest,
) -> Result<Download, EnvError> {
    let video = meta_item
        .videos
        .iter()
        .find(|video| video.id == stream_request.path.id)
        .cloned();
    let subtitles_assets = collect_subtitle_assets(context, &stream, &stream_request).await;

    let artwork = [
        ("poster", meta_item.preview.poster.clone()),
        ("background", meta_item.preview.background.clone()),
        ("logo", meta_item.preview.logo.clone()),
        (
            "thumbnail",
            video
                .as_ref()
                .and_then(|video| video.thumbnail.as_deref())
                .and_then(|thumbnail| Url::parse(thumbnail).ok()),
        ),
    ];
    let artwork_assets = artwork.into_iter().filter_map(|(key, url)| {
        Some(AddDownloadAsset {
            key: key.to_owned(),
            url: Some(url.filter(is_http)?),
            content: None,
            lang: None,
            label: None,
            id: None,
        })
    });

    let package = DownloadPackage {
        meta_request: context.meta_request.clone(),
        stream_request,
        stream,
        meta: meta_item.preview.clone(),
        video,
        owner: context.owner.clone(),
    };
    let meta_asset = AddDownloadAsset {
        key: "meta".to_owned(),
        url: None,
        content: Some(meta_item.clone()),
        lang: None,
        label: None,
        id: None,
    };
    let request = Request::post(context.url.as_str())
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(AddDownloadRequest {
            url: download_url,
            package,
            assets: std::iter::once(meta_asset)
                .chain(artwork_assets)
                .chain(subtitles_assets)
                .collect(),
        })
        .expect("request builder failed");
    DesktopEnv::fetch::<_, Download>(request).await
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

    #[test]
    fn compute_download_url_handles_http_torrent_and_rejects_unsupported() {
        let server = Url::parse("http://127.0.0.1:11470").unwrap();
        let make = |source: StreamSource| Stream {
            source,
            name: None,
            description: None,
            thumbnail: None,
            subtitles: Vec::new(),
            behavior_hints: stremio_core::types::resource::StreamBehaviorHints::default(),
            badges: Vec::new(),
        };

        let http_url = Url::parse("https://cdn.example.com/movie.mkv?token=abc").unwrap();
        assert_eq!(
            compute_download_url(
                &make(StreamSource::Url {
                    url: http_url.clone()
                }),
                &server
            ),
            Some(http_url)
        );

        let local_stream = Url::parse("http://127.0.0.1:11470/abc/0").unwrap();
        assert_eq!(
            compute_download_url(&make(StreamSource::Url { url: local_stream }), &server),
            Some(Url::parse("http://127.0.0.1:11470/abc/0?external=1&download=1").unwrap())
        );

        let magnet =
            Url::parse("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567").unwrap();
        assert_eq!(
            compute_download_url(&make(StreamSource::Url { url: magnet }), &server),
            None
        );

        assert_eq!(
            compute_download_url(
                &make(StreamSource::YouTube {
                    yt_id: "dQw4w9WgXcQ".to_owned(),
                }),
                &server
            ),
            None
        );

        let torrent = make(StreamSource::Torrent {
            info_hash: [0xABu8; 20],
            file_idx: Some(1),
            announce: Vec::new(),
            file_must_include: Vec::new(),
        });
        let torrent_dl = compute_download_url(&torrent, &server).expect("torrent download url");
        assert_eq!(torrent_dl.origin(), server.origin());
        let query: HashMap<_, _> = torrent_dl.query_pairs().into_owned().collect();
        assert_eq!(query.get("download").map(String::as_str), Some("1"));
        assert_eq!(query.get("external").map(String::as_str), Some("1"));
    }

    #[test]
    fn add_context_deduplicates_languages_and_maps_owner_ids() {
        use chrono::Utc;
        use stremio_core::types::addon::ResourcePath;
        use stremio_core::types::profile::{Auth, AuthKey, GDPRConsent, User, UserId};

        let server = Url::parse("http://127.0.0.1:11470").unwrap();
        let meta_request = ResourceRequest::new(
            Url::parse("https://v3-cinemeta.strem.io/manifest.json").unwrap(),
            ResourcePath::without_extra("meta", "movie", "tt1"),
        );

        // Signed-out profile: no owner, duplicate language collapses to one entry.
        let mut guest = Profile::default();
        guest.settings.subtitles_language = Some("eng".to_owned());
        guest.settings.secondary_subtitles_language = Some("eng".to_owned());
        let guest_ctx = AddContext::new(&server, "ipc-1", &guest, meta_request.clone());
        assert_eq!(guest_ctx.owner, None);
        assert_eq!(guest_ctx.languages, vec!["eng"]);

        let make_user = |id: &str, parent_id: Option<&str>| User {
            id: UserId(id.to_owned()),
            email: "user@example.com".to_owned(),
            fb_id: None,
            apple_id: None,
            avatar: None,
            last_modified: Utc::now(),
            date_registered: Utc::now(),
            trakt: None,
            premium_expire: None,
            premium_prefs: None,
            features: None,
            parent_id: parent_id.map(|p| UserId(p.to_owned())),
            gdpr_consent: GDPRConsent {
                tos: true,
                privacy: true,
                marketing: false,
                from: Some("test".to_owned()),
            },
        };

        // Master account: account_id equals profile_id.
        let mut master = Profile::default();
        master.auth = Some(Auth {
            key: AuthKey("k".to_owned()),
            user: make_user("master-1", None),
        });
        master.settings.subtitles_language = Some("eng".to_owned());
        master.settings.secondary_subtitles_language = Some("spa".to_owned());
        let master_ctx = AddContext::new(&server, "ipc-1", &master, meta_request.clone());
        assert_eq!(
            master_ctx
                .owner
                .as_ref()
                .map(|o| (o.profile_id.0.as_str(), o.account_id.0.as_str())),
            Some(("master-1", "master-1"))
        );
        assert_eq!(master_ctx.languages, vec!["eng", "spa"]);

        // Sub-profile: account_id is parent_id, profile_id is the child user id.
        let mut child = Profile::default();
        child.auth = Some(Auth {
            key: AuthKey("k".to_owned()),
            user: make_user("child-2", Some("master-1")),
        });
        let child_ctx = AddContext::new(&server, "ipc-1", &child, meta_request);
        assert_eq!(
            child_ctx
                .owner
                .as_ref()
                .map(|o| (o.profile_id.0.as_str(), o.account_id.0.as_str())),
            Some(("child-2", "master-1"))
        );
    }

    #[test]
    fn is_same_torrent_matches_by_info_hash_only() {
        let make = |source: StreamSource| Stream {
            source,
            name: None,
            description: None,
            thumbnail: None,
            subtitles: Vec::new(),
            behavior_hints: stremio_core::types::resource::StreamBehaviorHints::default(),
            badges: Vec::new(),
        };
        let t1 = make(StreamSource::Torrent {
            info_hash: [0x11u8; 20],
            file_idx: Some(0),
            announce: vec!["udp://a.example:6969".to_owned()],
            file_must_include: Vec::new(),
        });
        let t1_other_ep = make(StreamSource::Torrent {
            info_hash: [0x11u8; 20],
            file_idx: Some(1),
            announce: Vec::new(),
            file_must_include: Vec::new(),
        });
        let t2 = make(StreamSource::Torrent {
            info_hash: [0x22u8; 20],
            file_idx: Some(0),
            announce: Vec::new(),
            file_must_include: Vec::new(),
        });
        let http = make(StreamSource::Url {
            url: Url::parse("https://cdn.example.com/ep1.mkv").unwrap(),
        });

        assert!(is_same_torrent(&t1, &t1_other_ep));
        assert!(!is_same_torrent(&t1, &t2));
        assert!(!is_same_torrent(&t1, &http));
    }

    #[test]
    fn project_downloads_sync_gates_on_server_and_connectivity_not_supporter() {
        let server_url = Url::parse("http://127.0.0.1:11470").unwrap();
        let remote_url = Url::parse("https://remote.example.com:11470").unwrap();
        let mut profile = Profile::default();
        profile.settings.streaming_server_url = server_url.clone();
        assert!(profile.auth.is_none());
        assert!(!profile.has_feature::<DesktopEnv>(|f| f.downloads));

        let model = crate::app_model::test_model(
            profile,
            stremio_core::types::content_settings::ContentSettingsBucket::new(None),
        );
        let online = project_downloads_sync(
            &model,
            &HashMap::new(),
            &stream_server::downloader::DownloadsDiskUsage::default(),
            &server_url,
            true,
        );
        assert!(online.can_add);
        assert!(!online.server_mismatch);

        let offline = project_downloads_sync(
            &model,
            &HashMap::new(),
            &stream_server::downloader::DownloadsDiskUsage::default(),
            &server_url,
            false,
        );
        assert!(!offline.can_add);

        let mismatch = project_downloads_sync(
            &model,
            &HashMap::new(),
            &stream_server::downloader::DownloadsDiskUsage::default(),
            &remote_url,
            true,
        );
        assert!(!mismatch.can_add);
        assert!(mismatch.server_mismatch);
    }
}
