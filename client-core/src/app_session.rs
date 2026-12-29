//! UI-agnostic application session lifecycle and top-level domain controllers.
//!
//! [`AppSession`] owns startup initialization, embedded `stream-server`
//! orchestration, storage hydration, profile switching, stream actions,
//! playback engines, and graceful shutdown.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Context as _;
use core_env::DesktopEnv;
use stremio_core::{
    constants::{
        CONTENT_SETTINGS_STORAGE_KEY, DISMISSED_EVENTS_STORAGE_KEY, LIBRARY_RECENT_STORAGE_KEY,
        LIBRARY_STORAGE_KEY, NOTIFICATIONS_STORAGE_KEY, PROFILE_STORAGE_KEY,
        SEARCH_HISTORY_STORAGE_KEY, STREAM_PRESETS_STORAGE_KEY, STREAMING_SERVER_URL,
        STREAMING_SERVER_URLS_STORAGE_KEY, STREAMS_STORAGE_KEY,
    },
    models::{
        calendar::Calendar,
        catalog_with_filters::CatalogWithFilters,
        catalogs_with_extra::CatalogsWithExtra,
        common::Loadable,
        continue_watching_preview::ContinueWatchingPreview,
        ctx::Ctx,
        library_with_filters::{
            ContinueWatchingFilter, LibraryRequest, LibraryWithFilters, NotRemovedFilter, Sort,
        },
        local_search::LocalSearch,
        player::Player,
        streaming_server::StreamingServer,
    },
    runtime::{
        Env, Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLoad, ActionStreamingServer, CreateTorrentArgs},
    },
    types::{
        addon::Descriptor, profile::UID, resource::MetaItemPreview, server_urls::ServerUrlsBucket,
    },
};

use crate::{
    app_model::{AppModel, AppModelField},
    community_addons::CommunityAddonsController,
    config, db, deep_link, discord, event_loop, lock_handler,
    media_session::MediaSession,
    models::{
        self,
        addons::AddonsController,
        auth::AuthController,
        board::BoardController,
        calendar::CalendarController,
        details::DetailsController,
        discover::DiscoverController,
        library::LibraryController,
        search::SearchController,
        settings::{SettingsBootstrapView, SettingsController},
    },
    navigation::{NavigationController, NavigationIntent, Tab},
    paths,
    playback::PlaybackSelections,
    profile_scope, secure_settings,
    single_instance::AppCommand,
    ui::{PlayerOpeningView, UiEvent, UiHandle},
    ui_state::AppUiState,
};

fn streaming_server_at_startup(
    saved: &url::Url,
    embedded: url::Url,
    servers: &ServerUrlsBucket,
) -> url::Url {
    let loopback = match saved.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    // The embedded server's resolved port may have been saved after a fallback
    // bind. Explicitly added loopback endpoints belong to the server picker.
    if !matches!(saved.scheme(), "http" | "https")
        || saved.host().is_none()
        || saved == &*STREAMING_SERVER_URL
        || (loopback && !servers.items.contains_key(saved))
    {
        return embedded;
    }
    saved.clone()
}

/// Holds the hydrated `stremio-core` storage buckets read during startup.
pub struct StartupStorage {
    pub profile: stremio_core::types::profile::Profile,
    pub library: stremio_core::types::library::LibraryBucket,
    pub streams_bucket: stremio_core::types::streams::StreamsBucket,
    pub content_settings: stremio_core::types::content_settings::ContentSettingsBucket,
    pub stream_presets: stremio_core::types::stream_presets::StreamPresetsBucket,
    pub server_urls: stremio_core::types::server_urls::ServerUrlsBucket,
    pub notifications: stremio_core::types::notifications::NotificationsBucket,
    pub search_history: stremio_core::types::search_history::SearchHistoryBucket,
    pub dismissed_events: stremio_core::types::events::DismissedEventsBucket,
}

/// Parameters supplied by a frontend shell to bootstrap [`AppSession`].
pub struct SessionStartOptions {
    pub ui: UiHandle,
    pub navigation: NavigationController,
    pub ui_state: Arc<AppUiState>,
    pub initial_command: Option<AppCommand>,
    pub commands: tokio::sync::mpsc::UnboundedReceiver<AppCommand>,
    pub media_session: Arc<MediaSession>,
}

/// Controller for stream selection, ranking, clipboard deep links, and navigation.
#[derive(Clone)]
pub struct StreamActionController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    playback_selections: Arc<PlaybackSelections>,
    navigation: NavigationController,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
    discover: DiscoverController,
    clipboard: Arc<Mutex<Option<arboard::Clipboard>>>,
    play_generation: Arc<std::sync::atomic::AtomicU64>,
    play_commit_lock: Arc<Mutex<()>>,
}

impl StreamActionController {
    pub fn ranking_mode_changed(&self, mode: &str) {
        let mode = match mode {
            "Quality" => stream_ranking::RankingMode::Quality,
            "Smallest" => stream_ranking::RankingMode::Smallest,
            "Seeders" => stream_ranking::RankingMode::Seeders,
            "Original" => stream_ranking::RankingMode::Original,
            _ => stream_ranking::RankingMode::Smart,
        };
        self.playback_selections.set_ranking_mode(mode);
        self.project_current_streams();
        persist_profile_setting(
            &self.runtime,
            "stream-ranking-mode",
            ranking_mode_name(mode),
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "show is the direct value of the stream-filter visibility setting"
    )]
    pub fn show_filtered_changed(&self, show: bool) {
        self.playback_selections.set_show_filtered(show);
        self.project_current_streams();
        persist_profile_setting(
            &self.runtime,
            "stream-show-filtered",
            if show { "true" } else { "false" },
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "stream selection is an ordered playback transaction with cancellation and UI state updates"
    )]
    pub fn play_stream(&self, selection_id: &str) {
        tracing::debug!(%selection_id, "playback selection requested");
        let Some((selected, stream_name)) = self.playback_selections.resolve(selection_id) else {
            tracing::warn!(%selection_id, "playback selection expired");
            self.ui.emit(UiEvent::ErrorMessage(
                "That stream is no longer available. Choose it again.".to_owned(),
            ));
            return;
        };

        let (request_gen, expected_nav_revision, expected_meta_id) = {
            let _commit_guard = self
                .play_commit_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            let request_gen = self
                .play_generation
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            let expected_nav_revision = self.navigation.snapshot().revision;
            let expected_meta_id = self.runtime.model().ok().and_then(|model| {
                model
                    .meta_details
                    .selected
                    .as_ref()
                    .map(|sel| sel.meta_path.id.clone())
            });
            (request_gen, expected_nav_revision, expected_meta_id)
        };

        let ui = self.ui.clone();
        let runtime = Arc::clone(&self.runtime);
        let navigation = self.navigation.clone();
        let play_generation = Arc::clone(&self.play_generation);
        let play_commit_lock = Arc::clone(&self.play_commit_lock);
        tokio::spawn(async move {
            let _commit_guard = play_commit_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let current_gen = play_generation.load(std::sync::atomic::Ordering::SeqCst);
            if current_gen != request_gen {
                tracing::debug!(request_gen, current_gen, "superseded play request dropped");
                return;
            }
            let current_revision = navigation.snapshot().revision;
            if current_revision != expected_nav_revision {
                tracing::debug!(
                    expected_nav_revision,
                    current_revision,
                    "play request dropped: navigation changed since the click"
                );
                return;
            }

            let Some((title, is_series, active_video_id)) =
                runtime.model().ok().and_then(|model| {
                    let selected_id = model
                        .meta_details
                        .selected
                        .as_ref()
                        .map(|sel| sel.meta_path.id.as_str());
                    if selected_id != expected_meta_id.as_deref() {
                        return None;
                    }
                    let is_series = model
                        .meta_details
                        .selected
                        .as_ref()
                        .is_some_and(|sel| sel.meta_path.r#type == "series");
                    let meta_item = selected_id.and_then(|id| {
                        model
                            .meta_details
                            .meta_items
                            .iter()
                            .find_map(|res| match &res.content {
                                Some(Loadable::Ready(item)) if item.preview.id == id => Some(item),
                                _ => None,
                            })
                    });
                    let video_id = selected
                        .stream_request
                        .as_ref()
                        .map(|req| req.path.id.clone())
                        .unwrap_or_default();
                    let detail_title = meta_item
                        .map(|item| item.preview.name.as_str())
                        .unwrap_or_default();
                    let title = if is_series {
                        if let Some(ep) =
                            meta_item.and_then(|item| item.videos.iter().find(|v| v.id == video_id))
                        {
                            let season = ep
                                .series_info
                                .as_ref()
                                .map(|info| info.season)
                                .unwrap_or_default();
                            let ep_num = ep
                                .series_info
                                .as_ref()
                                .map(|info| info.episode)
                                .unwrap_or_default();
                            if !ep.title.is_empty() && ep.title != detail_title {
                                if ep_num > 0 && season > 0 {
                                    format!("{detail_title} - {} ({season}x{ep_num})", ep.title)
                                } else {
                                    format!("{detail_title} - {}", ep.title)
                                }
                            } else if ep_num > 0 && season > 0 {
                                format!("{detail_title} ({season}x{ep_num})")
                            } else {
                                detail_title.to_owned()
                            }
                        } else {
                            detail_title.to_owned()
                        }
                    } else {
                        detail_title.to_owned()
                    };
                    Some((title, is_series, video_id))
                })
            else {
                tracing::debug!(
                    request_gen,
                    "play request dropped: details selection changed or model unavailable"
                );
                return;
            };

            ui.emit(UiEvent::PlayerOpening(PlayerOpeningView {
                title,
                stream_name,
                is_series,
                active_video_id,
                clear_menus: true,
            }));
            ui.emit(UiEvent::PlayerFocusAppShortcuts);
            let transition = navigation.dispatch(NavigationIntent::OpenPlayer);
            if transition.changed {
                ui.emit(UiEvent::NavigationChanged(transition.after));
            }
            runtime.dispatch(RuntimeAction {
                field: None,
                action: Action::Load(ActionLoad::Player(Box::new(selected))),
            });
        });
    }

    pub fn play_url_magnet_from_clipboard(&self) {
        let text = self
            .clipboard
            .lock()
            .ok()
            .and_then(|mut cb| cb.as_mut()?.get_text().ok())
            .unwrap_or_default();
        let trimmed = text.trim();
        if !trimmed.is_empty()
            && (trimmed.starts_with("magnet:")
                || trimmed.starts_with("stremio:")
                || trimmed.starts_with("http://")
                || trimmed.starts_with("https://"))
        {
            deep_link::handle_command(
                AppCommand::Open(trimmed.to_owned()),
                &self.ui,
                &self.runtime,
                &self.navigation,
                &self.ui_state,
            );
        } else {
            self.ui.emit(UiEvent::ErrorMessage(
                "Clipboard does not contain a valid URL or magnet link.".to_owned(),
            ));
        }
    }

    pub fn copy_stream_link(&self, selection_id: &str) -> bool {
        let Ok(model) = self.runtime.model() else {
            tracing::warn!(%selection_id, "copy stream link failed: model unavailable");
            return false;
        };
        let settings = model.ctx.profile.settings.clone();
        let streaming_server_url = model.streaming_server.base_url.clone();
        drop(model);

        let Some((selected, _)) = self.playback_selections.resolve(selection_id) else {
            tracing::warn!(%selection_id, "copy stream link failed: selection expired");
            return false;
        };
        let sdl = stremio_core::deep_links::StreamDeepLinks::from((
            &selected.stream,
            streaming_server_url.as_ref(),
            &settings,
        ));
        let link = sdl
            .external_player
            .streaming
            .unwrap_or_else(|| match &selected.stream.source {
                stremio_core::types::resource::StreamSource::Url { url } => url.to_string(),
                stremio_core::types::resource::StreamSource::YouTube { yt_id } => {
                    format!("https://youtube.com/watch?v={yt_id}")
                }
                stremio_core::types::resource::StreamSource::Torrent { info_hash, .. } => {
                    format!("magnet:?xt=urn:btih:{}", hex::encode(info_hash))
                }
                _ => String::new(),
            });
        if link.is_empty() {
            tracing::warn!(%selection_id, "copy stream link failed: no link for this stream");
            return false;
        }
        self.copy_to_clipboard(link, selection_id)
    }

    fn copy_to_clipboard(&self, link: String, selection_id: &str) -> bool {
        let mut guard = match self.clipboard.lock() {
            Ok(guard) => guard,
            Err(error) => {
                tracing::warn!(%selection_id, error = %error, "clipboard lock poisoned");
                return false;
            }
        };
        if let Some(cb) = guard.as_mut() {
            let ok = cb.set_text(link).is_ok();
            if !ok {
                tracing::warn!(%selection_id, "clipboard write failed");
            }
            ok
        } else {
            tracing::warn!(%selection_id, "no clipboard backend available");
            false
        }
    }

    pub fn copy_magnet_link(&self, selection_id: &str) -> bool {
        let Ok(model) = self.runtime.model() else {
            tracing::warn!(%selection_id, "copy magnet link failed: model unavailable");
            return false;
        };
        let settings = model.ctx.profile.settings.clone();
        let streaming_server_url = model.streaming_server.base_url.clone();
        drop(model);

        let Some((selected, _)) = self.playback_selections.resolve(selection_id) else {
            tracing::warn!(%selection_id, "copy magnet link failed: selection expired");
            return false;
        };
        let sdl = stremio_core::deep_links::StreamDeepLinks::from((
            &selected.stream,
            streaming_server_url.as_ref(),
            &settings,
        ));
        let link = sdl
            .external_player
            .magnet
            .unwrap_or_else(|| match &selected.stream.source {
                stremio_core::types::resource::StreamSource::Torrent { info_hash, .. } => {
                    format!("magnet:?xt=urn:btih:{}", hex::encode(info_hash))
                }
                _ => String::new(),
            });
        if link.is_empty() {
            tracing::warn!(%selection_id, "copy magnet link failed: no magnet for this stream");
            self.ui.emit(UiEvent::ErrorMessage(
                "No magnet link available for this stream.".to_owned(),
            ));
            return false;
        }
        self.copy_to_clipboard(link, selection_id)
    }

    pub fn open_external_url(&self, url: &str) {
        if let Err(error) = open::that(url) {
            tracing::error!(%error, url = %core_env::sanitized_url_for_log(url), "failed to open external url");
        }
    }

    pub fn navigation_back(&self) {
        let transition = self.navigation.dispatch(NavigationIntent::Back);
        self.ui.emit(UiEvent::NavigationChanged(transition.after));
        self.ui.emit(UiEvent::DetailsLoading(false));
    }

    pub fn navigation_forward(&self) {
        let transition = self.navigation.dispatch(NavigationIntent::Forward);
        self.ui.emit(UiEvent::NavigationChanged(transition.after));
        self.ui.emit(UiEvent::DetailsLoading(false));
    }

    pub fn tab_changed(&self, tab: i32) {
        let _tab_span = tracing::info_span!("Tab_Changed", tab).entered();
        tracing::info!(tab, "active tab changed by user");
        let Ok(selected_tab) = Tab::try_from(tab) else {
            tracing::warn!(tab, "ignoring invalid tab navigation");
            return;
        };
        let continue_watching =
            selected_tab == Tab::Library && self.ui_state.take_continue_watching_tab_entry();
        self.ui_state.set_continue_watching_mode(continue_watching);
        self.ui
            .emit(UiEvent::LibraryContinueWatchingMode(continue_watching));
        let transition = self
            .navigation
            .dispatch(NavigationIntent::SelectTab(selected_tab));
        self.ui.emit(UiEvent::NavigationChanged(transition.after));
        self.ui.emit(UiEvent::Loading(false));
        sync_tab_from_model(
            selected_tab,
            &self.runtime,
            &self.navigation,
            &self.ui,
            &self.ui_state,
        );
        match selected_tab {
            Tab::Movies => self.discover.type_changed("movie"),
            Tab::Shows => self.discover.type_changed("series"),
            Tab::Anime => self.discover.type_changed("anime"),
            Tab::Kids => {
                self.discover.type_changed("movie");
                let discover = self.discover.clone();
                let navigation = self.navigation.clone();
                let post_type_revision = navigation.snapshot().revision;
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    let snapshot = navigation.snapshot();
                    if snapshot.revision == post_type_revision && snapshot.root_tab() == Tab::Kids {
                        discover.genre_changed("Family");
                    }
                });
            }
            _ => {}
        }
        if selected_tab == Tab::Calendar && models::calendar::ensure_loaded(&self.runtime) {
            self.ui.emit(UiEvent::CalendarLoading(true));
        }
    }

    fn project_current_streams(&self) {
        let Ok(model) = self.runtime.model() else {
            return;
        };
        let mut views = self.playback_selections.rebuild(
            &model.meta_details,
            &model.ctx.profile.addons,
            &model.ctx.content_settings,
        );
        models::downloads::enrich_stream_views_with_downloads(
            &model,
            &self.playback_selections,
            &mut views,
        );
        drop(model);
        event_loop::project_stream_selection_views(&self.ui, views);
    }
}

const FOCUS_SYNC_DEBOUNCE: Duration = Duration::from_secs(5);

/// Controller for native window lifecycle events (focus sync, dropped `.torrent` files).
#[derive(Clone)]
pub struct WindowController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    ui_state: Arc<AppUiState>,
}

impl WindowController {
    /// Synchronizes library, addons, profile, and notifications when the window regains focus.
    pub fn dispatch_focus_sync(&self) {
        if !self.ui_state.focus_sync_elapsed(FOCUS_SYNC_DEBOUNCE) {
            return;
        }
        self.sync_now();
    }

    /// Immediately synchronizes library, addons, profile, and notifications with the Stremio API.
    pub fn sync_now(&self) {
        // Consume any retained flag this direct dispatch satisfies;
        // a failed claim inside the dispatch re-retains it.
        let _ = self.ui_state.take_pending_sync();
        dispatch_sync_now_actions(&self.runtime, &self.ui_state);
    }

    /// Returns `true` when `path` is a `.torrent` file (case-insensitive).
    #[must_use]
    pub fn is_torrent_file(path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("torrent"))
    }

    /// Reads and imports a dropped `.torrent` file into the embedded streaming server.
    pub fn import_dropped_torrent(&self, path: PathBuf) {
        if !Self::is_torrent_file(&path) {
            return;
        }
        let runtime = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            let display_path = core_env::path_for_log(&path);
            let read_result = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
            match read_result {
                Ok(Ok(bytes)) => {
                    runtime.dispatch(RuntimeAction {
                        field: Some(AppModelField::StreamingServer),
                        action: Action::StreamingServer(ActionStreamingServer::CreateTorrent(
                            CreateTorrentArgs::File(bytes),
                        )),
                    });
                    tracing::info!(path = %display_path, "torrent file imported from window drop");
                }
                Ok(Err(error)) => {
                    tracing::warn!(path = %display_path, %error, "failed to read dropped torrent file");
                }
                Err(error) => {
                    tracing::warn!(path = %display_path, %error, "torrent import task stopped");
                }
            }
        });
    }
}

/// Dispatches one manual/focus refresh against the currently installed
/// profile and advances the focus-sync debounce at that moment. The
/// add-on pull is serialized behind any in-flight pull; when busy it is
/// queued and dispatched by the event loop on its completion.
pub(crate) fn dispatch_sync_now_actions(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    ui_state: &AppUiState,
) {
    // A refresh pull dispatched while a profile operation (create/update/
    // delete, or a switch) is in flight captures the outgoing account's
    // auth key; core then discards its result without emitting a
    // completion, stranding the refresh claim forever, and a delivered
    // completion would be misattributed to the manager operation. Retain
    // the request instead: the next manual/focus sync replays it.
    if ui_state.profile_manager_operation_in_flight() || ui_state.profile_switch_in_flight() {
        ui_state.request_pending_sync();
        return;
    }
    let (has_auth, auth_key) = runtime.model().map_or((false, None), |model| {
        (
            model.ctx.profile.auth.is_some(),
            model.ctx.profile.auth_key().cloned(),
        )
    });
    // Serialize user pulls behind the one in-flight pull: when busy, the
    // claim itself retains the whole refresh atomically (under the same
    // lock that releases the slot), and the event loop replays it once
    // the in-flight completion is consumed.
    if has_auth && !ui_state.try_claim_refresh_user_pull() {
        return;
    }
    ui_state.mark_sync_started();
    let claim_addon_pull = ui_state.try_claim_standalone_addon_pull(auth_key);
    for action in [
        claim_addon_pull.then_some(ActionCtx::PullAddonsFromAPI),
        has_auth.then_some(ActionCtx::PullUserFromAPI { token: None }),
        has_auth.then_some(ActionCtx::SyncLibraryWithAPI),
        has_auth.then_some(ActionCtx::PullNotifications),
    ]
    .into_iter()
    .flatten()
    {
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(action),
        });
    }
}

/// Owns the running headless application runtime, embedded server, playback engines,
/// and all UI-agnostic domain controllers.
pub struct AppSession {
    server_handle: stream_server::ServerHandle,
    pub runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    pub navigation: NavigationController,
    pub ui: UiHandle,
    pub ui_state: Arc<AppUiState>,
    pub playback_selections: Arc<PlaybackSelections>,
    pub discord_rpc: Arc<discord::DiscordRpc>,
    pub auth: AuthController,
    pub board: BoardController,
    pub calendar: CalendarController,
    pub discover: DiscoverController,
    pub library: LibraryController,
    pub search: SearchController,
    pub addons: AddonsController,
    pub content_settings: crate::models::content_settings::ContentSettingsController,
    pub community_addons: CommunityAddonsController,
    pub details: DetailsController,
    pub player: crate::models::player::PlayerController,
    pub downloads: crate::models::downloads::DownloadsController,
    pub settings: SettingsController,
    pub settings_bootstrap: SettingsBootstrapView,
    pub profiles: crate::models::profiles_manager::ProfilesManagerController,
    pub streams: StreamActionController,
    pub window: WindowController,
    downloads_event_task: tokio::task::JoinHandle<()>,
    event_loop_shutdown: tokio::sync::oneshot::Sender<()>,
    event_loop_task: tokio::task::JoinHandle<event_loop::RuntimeEventReceiver>,
    command_task: tokio::task::JoinHandle<()>,
}

/// Keeps the `stremio-core` runtime event receiver alive while Tokio worker
/// threads finish shutting down, so in-flight effects that emit an event
/// during teardown never hit `TrySendError::Disconnected` and panic.
#[derive(Default)]
pub struct ShutdownEventGuard {
    _rx: Option<event_loop::RuntimeEventReceiver>,
}

impl_opaque_debug!(
    StartupStorage,
    SessionStartOptions,
    StreamActionController,
    WindowController,
    AppSession,
    ShutdownEventGuard,
);

impl AppSession {
    /// Runs asynchronous startup, profile preflight, storage hydration, embedded server
    /// launch, and runtime initialization, returning the live [`AppSession`].
    #[expect(
        clippy::too_many_lines,
        reason = "startup stages share ownership and ordering constraints across runtime, server, and UI initialization"
    )]
    pub async fn start(options: SessionStartOptions) -> anyhow::Result<Self> {
        let SessionStartOptions {
            ui,
            navigation,
            ui_state,
            initial_command,
            commands,
            media_session,
        } = options;

        core_env::install_runtime_handle(tokio::runtime::Handle::current());
        lock_handler::init_db_with_lock_handling(paths::get().database()).await?;
        let credential_store: Arc<dyn credential_store::CredentialStore> =
            credential_store::selected_store();
        core_env::install_credential_store(Arc::clone(&credential_store));
        secure_settings::install(Arc::clone(&credential_store));

        config::init_config().await;
        let mut config = config::load_config();
        let legacy_tidb_key =
            (!config.tidb_api_key.is_empty()).then(|| config.tidb_api_key.clone());

        if let Ok(active_tab) = Tab::try_from(config.active_tab) {
            let transition = navigation.dispatch(NavigationIntent::SelectTab(active_tab));
            if transition.changed {
                ui.emit(UiEvent::NavigationChanged(transition.after));
            }
        }

        let ipc_key = uuid::Uuid::new_v4().to_string();
        let server_cfg = stream_server::ServerConfig {
            http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], config.torrent_port)),
            config_dir: Some(paths::get().streaming_server().to_path_buf()),
            cache_dir: Some(paths::get().streaming_server_cache().to_path_buf()),
            print_startup: true,
            init_logging: false,
            download_ipc_key: Some(ipc_key.clone()),
            ..stream_server::ServerConfig::embedded()
        };
        tracing::info!("launching stream-server engine");
        let server_task = tokio::task::spawn_blocking(move || stream_server::start(server_cfg));

        // Bring upstream storage schema to SCHEMA_VERSION (v31)
        // before any bucket is read, without wiping data written by
        // desktop builds that never stamped a schema version.
        core_env::ensure_storage_schema_current()
            .await
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;

        let storage_task = tokio::spawn(load_startup_storage());
        let server_handle = server_task
            .await
            .map_err(|error| anyhow::anyhow!("stream-server startup task failed: {error}"))?
            .map_err(|error| anyhow::anyhow!("failed to start stream-server: {error:#}"))?;
        let mut startup_storage = storage_task
            .await
            .map_err(|error| anyhow::anyhow!("storage startup task failed: {error}"))?
            .context("startup storage could not be read")?;
        // Reuse the profile already hydrated by `load_startup_storage`
        // instead of calling `profile_scope::active_scope()` before
        // `ensure_storage_schema_current()` (which duplicated the profile
        // load and hit the OS credential vault twice on startup).
        let startup_scope = profile_scope::scope_for_uid(startup_storage.profile.uid().as_ref());
        secure_settings::activate_scope(&startup_scope, legacy_tidb_key)
            .await
            .context("could not load the profile credential settings")?;
        if !config.tidb_api_key.is_empty() && credential_store.is_durable() {
            config.tidb_api_key.clear();
            config::save_config_async(&config)
                .await
                .context("could not remove a migrated provider key from local storage")?;
        }
        let server_url = format!("http://{}", server_handle.http_addr());
        let embedded_url = url::Url::parse(&server_url)?;
        core_env::install_embedded_ipc_key(Some(ipc_key.clone()));
        let download_manager = stream_server::GLOBAL_STATE
            .read()
            .ok()
            .and_then(|guard| guard.as_ref().map(|s| Arc::clone(&s.download_manager)))
            .ok_or_else(|| anyhow::anyhow!("stream-server download manager unavailable"))?;
        download_manager
            .set_image_cache_lookup(Arc::new(crate::models::downloads::ClientImageCacheLookup))
            .await;
        startup_storage.profile.settings.streaming_server_url = streaming_server_at_startup(
            &startup_storage.profile.settings.streaming_server_url,
            embedded_url.clone(),
            &startup_storage.server_urls,
        );
        ui.emit(UiEvent::ServerStatus {
            url: startup_storage
                .profile
                .settings
                .streaming_server_url
                .to_string(),
            status: "Online".to_owned(),
        });

        let StartupStorage {
            profile,
            library,
            streams_bucket,
            content_settings,
            stream_presets,
            server_urls,
            notifications,
            search_history,
            dismissed_events,
        } = startup_storage;

        let (continue_watching_preview, continue_watching_preview_effects) =
            ContinueWatchingPreview::new(&library, &notifications);
        let (discover_model, discover_effects) =
            CatalogWithFilters::<MetaItemPreview>::new(&profile);
        let (library_model, library_effects) =
            LibraryWithFilters::<NotRemovedFilter>::new(&library, &notifications);
        let (continue_watching_model, continue_watching_effects) =
            LibraryWithFilters::<ContinueWatchingFilter>::new(&library, &notifications);
        let (remote_addons, remote_addons_effects) =
            CatalogWithFilters::<Descriptor>::new(&profile);
        let (streaming_server, streaming_server_effects) =
            StreamingServer::new::<DesktopEnv>(&profile);
        let (local_search, local_search_effects) = LocalSearch::new::<DesktopEnv>();

        let (profiles_manager, profiles_manager_effects) =
            stremio_core::models::profiles_manager::ProfilesManager::new();
        let model = AppModel {
            ctx: Ctx::new(
                profile,
                library,
                streams_bucket,
                content_settings,
                stream_presets,
                server_urls,
                notifications,
                search_history,
                dismissed_events,
            ),
            auth_link: stremio_core::models::link::Link::default(),
            data_export: stremio_core::models::data_export::DataExport::default(),
            continue_watching_preview,
            board: CatalogsWithExtra::default(),
            board_catalogs: stremio_core::models::board_catalogs::BoardCatalogs::default(),
            discover: discover_model,
            library: library_model,
            continue_watching: continue_watching_model,
            search: CatalogsWithExtra::default(),
            local_search,
            calendar: Calendar::default(),
            meta_details: stremio_core::models::meta_details::MetaDetails::default(),
            player: Player {
                collect_seek_logs: true,
                ..Default::default()
            },
            remote_addons,
            addon_details: stremio_core::models::addon_details::AddonDetails::default(),
            streaming_server,
            downloads: stremio_core::models::downloads::Downloads::default(),
            profiles_manager,
        };

        let mut all_effects = Vec::new();
        all_effects.extend(continue_watching_preview_effects);
        all_effects.extend(discover_effects);
        all_effects.extend(library_effects);
        all_effects.extend(continue_watching_effects);
        all_effects.extend(remote_addons_effects);
        all_effects.extend(streaming_server_effects);
        all_effects.extend(local_search_effects);
        all_effects.extend(profiles_manager_effects);

        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, all_effects, 1000);
        let runtime = Arc::new(runtime);

        let discord_rpc = Arc::new(discord::DiscordRpc::new());
        let playback_selections = Arc::new(PlaybackSelections::default());
        // Scope from the live session identity just installed in the
        // runtime, not a second storage read: the stored profile lags the
        // live one across a switch (async storage push), and this startup
        // path must agree with the profile the UI is about to drive.
        let ranking_scope = runtime
            .model()
            .ok()
            .map(|model| profile_scope::scope_for_uid(model.ctx.profile.uid().as_ref()));
        let ranking_mode_str = match &ranking_scope {
            Some(scope_id) => db::get_profile_setting(scope_id, "stream-ranking-mode")
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| "Smart".to_owned()),
            None => "Smart".to_owned(),
        };
        let ranking_mode = match ranking_mode_str.as_str() {
            "Quality" => stream_ranking::RankingMode::Quality,
            "Smallest" => stream_ranking::RankingMode::Smallest,
            "Seeders" => stream_ranking::RankingMode::Seeders,
            "Original" => stream_ranking::RankingMode::Original,
            _ => stream_ranking::RankingMode::Smart,
        };
        playback_selections.set_ranking_mode(ranking_mode);
        let show_filtered = match &ranking_scope {
            Some(scope_id) => matches!(
                db::get_profile_setting(scope_id, "stream-show-filtered").await,
                Ok(Some(value)) if value == "true"
            ),
            None => false,
        };
        playback_selections.set_show_filtered(show_filtered);
        ui.emit(UiEvent::RankingSettings {
            mode: ranking_mode_str,
            show_filtered,
        });

        let community_addons = CommunityAddonsController::new();
        let local_playback = crate::models::downloads::LocalPlaybackRegistry::default();
        let downloads = crate::models::downloads::DownloadsController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&playback_selections),
            Arc::clone(&download_manager),
            embedded_url.clone(),
            ipc_key.clone(),
            local_playback.clone(),
        );
        let downloads_event_task = downloads.start_event_bridge();
        let player = Arc::new(
            crate::models::player::PlayerController::new(
                Arc::clone(&runtime),
                navigation.clone(),
                ui.clone(),
                media_session,
            )
            .with_downloads(local_playback, downloads.clone()),
        );
        let (event_loop_shutdown, event_loop_shutdown_rx) = tokio::sync::oneshot::channel();
        let event_loop_task = event_loop::start_event_loop(
            rx,
            event_loop_shutdown_rx,
            Arc::clone(&runtime),
            ui.clone(),
            Arc::clone(&ui_state),
            Arc::clone(&playback_selections),
            navigation.clone(),
            Arc::clone(&discord_rpc),
            community_addons.clone(),
            Arc::clone(&player),
            Some(downloads.clone()),
        );

        // Target Ctx specifically so we initialize the modern downloads index
        // without triggering the duplicate legacy StreamingServer.downloads fetch.
        if downloads.is_using_embedded_server() {
            runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::StreamingServer(ActionStreamingServer::SetIpcKey(ipc_key)),
            });
        }

        let auth = AuthController::new(Arc::clone(&runtime), ui.clone(), Arc::clone(&ui_state));
        let board = BoardController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        )
        .with_downloads(downloads.clone());
        let calendar =
            CalendarController::new(Arc::clone(&runtime), navigation.clone(), ui.clone());
        let discover = DiscoverController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let library = LibraryController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        )
        .with_downloads(downloads.clone());
        let search = SearchController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let addons = AddonsController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let content_settings = crate::models::content_settings::ContentSettingsController::new(
            Arc::clone(&runtime),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let details = DetailsController::new(Arc::clone(&runtime), navigation.clone(), ui.clone());
        let playback_port: Option<Arc<dyn crate::models::settings::PlaybackSettingsPort>> = None;
        let (settings, settings_bootstrap) = SettingsController::new(
            Arc::clone(&runtime),
            config.clone(),
            ui.clone(),
            playback_port,
        );

        let profiles_controller = crate::models::profiles_manager::ProfilesManagerController::new(
            Arc::clone(&runtime),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let streams_controller = StreamActionController {
            runtime: Arc::clone(&runtime),
            playback_selections: Arc::clone(&playback_selections),
            navigation: navigation.clone(),
            ui: ui.clone(),
            ui_state: Arc::clone(&ui_state),
            discover: discover.clone(),
            clipboard: Arc::new(Mutex::new(arboard::Clipboard::new().ok())),
            play_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            play_commit_lock: Arc::new(Mutex::new(())),
        };
        let window_controller = WindowController {
            runtime: Arc::clone(&runtime),
            ui_state: Arc::clone(&ui_state),
        };

        // Track the initial add-on refresh explicitly so the board stays in
        // its loading state (instead of flashing an empty state) until it
        // settles. The stored account is already installed at startup, and
        // for a guest core answers the pull synchronously with its official
        // add-ons, so every path settles through the pull's completion.
        ui_state.begin_profile_addons_sync();
        let startup_auth_key = runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.auth_key().cloned());
        if ui_state.arm_profile_addons_pull(startup_auth_key) {
            runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::PullAddonsFromAPI),
            });
        }

        if let Ok(initial_tab) = Tab::try_from(navigation.active_tab_index()) {
            sync_tab_from_model(initial_tab, &runtime, &navigation, &ui, &ui_state);
            if initial_tab == Tab::Calendar && models::calendar::ensure_loaded(&runtime) {
                ui.emit(UiEvent::CalendarLoading(true));
            }
        }
        ui.emit(UiEvent::Loading(false));
        trigger_initial_load(&runtime);

        let command_task = deep_link::start_command_receiver(
            commands,
            ui.clone(),
            Arc::clone(&runtime),
            navigation.clone(),
            Arc::clone(&ui_state),
        );
        if let Some(command) = initial_command {
            deep_link::handle_command(command, &ui, &runtime, &navigation, &ui_state);
        }
        tracing::info!("background application startup completed");

        Ok(Self {
            server_handle,
            runtime,
            navigation,
            ui,
            ui_state,
            playback_selections,
            discord_rpc,
            auth,
            board,
            calendar,
            discover,
            library,
            search,
            addons,
            content_settings,
            community_addons,
            details,
            player: (*player).clone(),
            downloads,
            settings,
            settings_bootstrap,
            profiles: profiles_controller,
            streams: streams_controller,
            window: window_controller,
            downloads_event_task,
            event_loop_shutdown,
            event_loop_task,
            command_task,
        })
    }

    /// Shuts down background tasks, the embedded server, and checkpoints the database.
    pub fn shutdown(self) -> anyhow::Result<()> {
        self.shutdown_keeping_event_rx().0
    }

    /// Shuts down background tasks, the embedded server, and checkpoints the database,
    /// returning a [`ShutdownEventGuard`] that keeps the `stremio-core` event channel
    /// connected until the caller finishes tearing down the Tokio runtime.
    pub fn shutdown_keeping_event_rx(self) -> (anyhow::Result<()>, ShutdownEventGuard) {
        // Flush the latest idle-lock activity once (throttled writes may
        // lag up to a minute) so a cold restart measures from actual
        // last activity rather than the last persisted tick. The stored
        // timestamp is flushed as-is: stamping the quit time would extend
        // the idle window past the quit and, after an auto-lock, would
        // let a relaunch inside the timeout skip the PIN lock screen.
        let last_activity_ms = self.ui_state.profile_lock_last_activity_ms();
        if last_activity_ms > 0 {
            crate::models::profiles_manager::record_profile_activity(
                &self.runtime,
                &self.ui_state,
                last_activity_ms,
                true,
            );
        }
        self.player.report_unload();
        self.downloads_event_task.abort();
        core_env::install_embedded_ipc_key(None);
        self.command_task.abort();
        // Signal the event loop to stop emitting UI updates and return `rx`
        // rather than aborting it: dropping `rx` while `stremio-core` effects
        // are still running on `stremio-qt-tokio` causes `Runtime::emit` to
        // panic on `TrySendError::Disconnected` (aborting release builds).
        let _ = self.event_loop_shutdown.send(());
        let mut event_loop_task = self.event_loop_task;
        let event_rx_guard = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                match tokio::time::timeout(Duration::from_secs(2), &mut event_loop_task).await {
                    Ok(Ok(mut rx)) => {
                        while rx.try_recv().is_ok() {}
                        ShutdownEventGuard { _rx: Some(rx) }
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "event loop task ended with error during shutdown");
                        ShutdownEventGuard::default()
                    }
                    Err(_) => {
                        tracing::warn!("timed out waiting for event loop task during shutdown");
                        event_loop_task.abort();
                        ShutdownEventGuard::default()
                    }
                }
            })
        });
        if let Err(error) = self.server_handle.shutdown() {
            tracing::warn!(%error, "stream-server was already stopped");
        }
        let server_result = self.server_handle.join();

        let mut first_error: Option<anyhow::Error> = None;
        match server_result {
            Ok(Some(source)) => tracing::info!(?source, "stream-server stopped"),
            Ok(None) => tracing::info!("stream-server stopped"),
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                } else {
                    tracing::error!(%error, "stream-server shutdown failed");
                }
            }
        }
        let checkpoint_result = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                // The activity flush above persists through the sequential
                // core executor; land that queue before checkpointing takes
                // the database connection, or the write can be lost.
                match tokio::time::timeout(
                    Duration::from_secs(5),
                    core_env::flush_sequential_executor(),
                )
                .await
                {
                    Ok(()) => {}
                    Err(_) => {
                        tracing::warn!(
                            "timed out flushing sequential core executor before database checkpoint"
                        );
                    }
                }
                db::close_and_checkpoint_db().await
            })
        });
        core_env::clear_runtime_handle();
        let result = match (first_error, checkpoint_result) {
            (Some(error), Err(checkpoint_error)) => {
                tracing::error!(
                    %checkpoint_error,
                    "database WAL checkpoint also failed during shutdown"
                );
                Err(anyhow::anyhow!(
                    "{error} (database WAL checkpoint failed: {checkpoint_error})"
                ))
            }
            (Some(error), Ok(())) => Err(error),
            (None, Err(checkpoint_error)) => Err(checkpoint_error),
            (None, Ok(())) => Ok(()),
        };
        (result, event_rx_guard)
    }
}

/// Clears the global runtime handle registered in `core_env` when tearing down
/// a session whose startup failed before [`AppSession::shutdown`] could run.
pub fn clear_runtime_handle() {
    core_env::clear_runtime_handle();
}

pub fn trigger_initial_load(runtime: &Arc<Runtime<DesktopEnv, AppModel>>) {
    let rt = Arc::clone(runtime);
    tokio::spawn(async move {
        rt.dispatch(RuntimeAction {
            field: None,
            action: Action::Load(ActionLoad::CatalogWithFilters(None)),
        });
        rt.dispatch(RuntimeAction {
            field: Some(AppModelField::Board),
            action: Action::Load(ActionLoad::CatalogsWithExtra(
                stremio_core::models::catalogs_with_extra::Selected {
                    r#type: None,
                    extra: vec![],
                },
            )),
        });
        rt.dispatch(RuntimeAction {
            field: Some(AppModelField::LocalSearch),
            action: Action::Load(ActionLoad::LocalSearch),
        });
        rt.dispatch(RuntimeAction {
            field: None,
            action: Action::Load(ActionLoad::LibraryWithFilters(
                stremio_core::models::library_with_filters::Selected {
                    request: LibraryRequest {
                        r#type: None,
                        sort: Sort::LastWatched,
                        page:
                            stremio_core::models::library_with_filters::LibraryRequestPage::default(
                            ),
                    },
                },
            )),
        });
    });
}

/// Synchronizes a single tab view immediately from the current runtime model snapshot.
#[expect(
    clippy::too_many_lines,
    reason = "this exhaustive tab projection keeps related frontend state updates in one ordered dispatch"
)]
pub fn sync_tab_from_model(
    tab: Tab,
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: &NavigationController,
    ui: &UiHandle,
    ui_state: &AppUiState,
) {
    if navigation.active_tab_index() != tab.index() {
        return;
    }

    match tab {
        Tab::Board => {
            models::board::sync_from_runtime(runtime, ui, ui_state);
        }
        Tab::Discover | Tab::Movies | Tab::Shows | Tab::Anime | Tab::Kids => {
            models::discover::clear_sync_state();
            if let Some(discover) = runtime.model().ok().map(|model| model.discover.clone()) {
                let (has_next_page, maybe_view) =
                    models::discover::build_sync(&discover, runtime, navigation, ui);
                if let Some(view) = maybe_view {
                    ui.emit(UiEvent::DiscoverSynced(view));
                } else {
                    ui.emit(UiEvent::DiscoverHasNextPage(has_next_page));
                }
            }
        }
        Tab::Library => {
            models::library::clear_sync_state();
            let continue_watching_mode = ui_state.continue_watching_mode();
            let snapshot = runtime
                .model()
                .ok()
                .map(|model| (model.library.clone(), model.continue_watching.clone()));
            if let Some((library, continue_watching_library)) = snapshot {
                if continue_watching_mode {
                    let ((has_next_page, authenticated), maybe_view) = models::library::build_sync(
                        &continue_watching_library,
                        runtime,
                        models::library::LibraryViewMode::ContinueWatching,
                    );
                    if let Some(view) = maybe_view {
                        ui.emit(UiEvent::LibrarySynced(view));
                    } else {
                        ui.emit(UiEvent::LibraryMeta {
                            has_next_page,
                            authenticated,
                        });
                    }
                } else {
                    let ((has_next_page, authenticated), maybe_view) = models::library::build_sync(
                        &library,
                        runtime,
                        models::library::LibraryViewMode::FullLibrary,
                    );
                    if let Some(view) = maybe_view {
                        ui.emit(UiEvent::LibrarySynced(view));
                    } else {
                        ui.emit(UiEvent::LibraryMeta {
                            has_next_page,
                            authenticated,
                        });
                    }
                }
            }
        }
        Tab::Addons => {
            let snapshot = runtime.model().ok().map(|model| {
                (
                    model.remote_addons.clone(),
                    model.ctx.profile.addons.clone(),
                )
            });
            if let Some((remote_addons, installed_addons)) = snapshot
                && let Some((has_next_page, items)) = models::addons::build_sync(
                    &remote_addons,
                    &installed_addons,
                    &ui_state.addons_search_query(),
                )
            {
                ui.emit(UiEvent::AddonsSynced {
                    has_next_page,
                    items,
                });
            }
        }
        Tab::Calendar => {
            if let Some(calendar) = runtime.model().ok().map(|model| model.calendar.clone())
                && let Some(view) = models::calendar::build_sync(&calendar)
            {
                ui.emit(UiEvent::CalendarSynced(view));
            }
        }
        Tab::Downloads => {
            // Downloads refreshes directly via `DownloadsController::refresh` when selected.
        }
        Tab::Settings => {
            let snapshot = runtime.model().ok().map(|model| {
                (
                    model.ctx.profile.settings.clone(),
                    model
                        .ctx
                        .profile
                        .auth
                        .as_ref()
                        .map(|auth| auth.user.id.0.clone())
                        .unwrap_or_default(),
                    model.ctx.profile.has_trakt::<DesktopEnv>(),
                    model.ctx.streaming_server_urls.clone(),
                    models::settings::streaming_server_status_label(
                        &model.streaming_server.settings,
                    ),
                    match &model.streaming_server.settings {
                        Loadable::Ready(settings) => Some(settings.clone()),
                        _ => None,
                    },
                    match &model.streaming_server.network_info {
                        Loadable::Ready(info) => Some(info.clone()),
                        _ => None,
                    },
                    match &model.streaming_server.device_info {
                        Loadable::Ready(info) => Some(info.clone()),
                        _ => None,
                    },
                    model
                        .streaming_server
                        .remote_url
                        .as_ref()
                        .map(ToString::to_string),
                    model.board_catalogs.clone(),
                    model.ctx.profile.clone(),
                    model.ctx.content_settings.clone(),
                )
            });
            if let Some((
                settings,
                user_id,
                trakt,
                server_urls,
                streaming_server_status,
                streaming_settings,
                network_info,
                device_info,
                streaming_remote_url,
                board_catalogs,
                profile,
                content_settings,
            )) = snapshot
            {
                models::settings::sync(
                    ui,
                    &settings,
                    &user_id,
                    trakt,
                    &server_urls,
                    streaming_server_status,
                    streaming_settings.as_ref(),
                    network_info.as_ref(),
                    device_info.as_ref(),
                    streaming_remote_url.as_deref(),
                );
                if board_catalogs.selected.is_none() {
                    runtime.dispatch(RuntimeAction {
                        field: Some(AppModelField::BoardCatalogs),
                        action: Action::Load(ActionLoad::BoardCatalogs(
                            stremio_core::models::board_catalogs::Selected { all: false },
                        )),
                    });
                }
                models::settings::clear_board_catalogs_sync_state();
                models::settings::sync_board_catalogs(
                    ui,
                    &board_catalogs,
                    &profile,
                    &content_settings,
                );
            }
        }
    }
}

/// Ownership decision for a stored bucket relative to the startup profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BucketOwner {
    /// Stored and live uids agree: keep as-is.
    Keep,
    /// Legacy/guest-stamped bucket (`uid == None`) under a signed-in
    /// profile: adopt its contents and restamp with the live uid.
    Adopt,
    /// Stored bucket belongs to a different (or a signed-in) user than the
    /// live profile — e.g. a crash between the profile push and the bucket
    /// pushes of a switch/logout: discard it rather than leaking the other
    /// profile's rows into this session.
    Reset,
}

fn uid_tag(uid: &UID) -> String {
    uid.as_ref().map_or_else(
        || "<none>".to_owned(),
        |user| core_env::opaque_id_tag(&user.0),
    )
}

fn bucket_owner(stored_uid: &UID, current_uid: &UID) -> BucketOwner {
    match (stored_uid, current_uid) {
        (Some(stored), Some(current)) if stored == current => BucketOwner::Keep,
        (None, Some(_)) => BucketOwner::Adopt,
        (None, None) => BucketOwner::Keep,
        _ => BucketOwner::Reset,
    }
}

fn reconcile_bucket<T>(
    bucket: T,
    current_uid: &UID,
    label: &'static str,
    uid_of: impl FnOnce(&T) -> UID,
    mut restamp: impl FnMut(&mut T),
    empty: impl FnOnce() -> T,
) -> T {
    let stored_uid = uid_of(&bucket);
    match bucket_owner(&stored_uid, current_uid) {
        BucketOwner::Keep => bucket,
        BucketOwner::Adopt => {
            tracing::info!(
                label,
                "adopting legacy unstamped startup bucket into the active profile"
            );
            let mut bucket = bucket;
            restamp(&mut bucket);
            bucket
        }
        BucketOwner::Reset => {
            tracing::warn!(label, stored_uid = %uid_tag(&stored_uid), current_uid = %uid_tag(current_uid), "discarding startup bucket owned by a different profile");
            empty()
        }
    }
}

#[tracing::instrument]
#[expect(
    clippy::too_many_lines,
    reason = "startup hydration enumerates every storage bucket against the profile identity"
)]
pub async fn load_startup_storage() -> anyhow::Result<StartupStorage> {
    let (
        profile_result,
        library_recent_result,
        library_result,
        streams_result,
        content_settings_result,
        stream_presets_result,
        server_urls_result,
        legacy_server_urls_result,
        notifications_result,
        search_history_result,
        dismissed_events_result,
    ) = tokio::join!(
        DesktopEnv::get_storage::<stremio_core::types::profile::Profile>(PROFILE_STORAGE_KEY),
        DesktopEnv::get_storage::<stremio_core::types::library::LibraryBucket>(
            LIBRARY_RECENT_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::library::LibraryBucket>(LIBRARY_STORAGE_KEY),
        DesktopEnv::get_storage::<stremio_core::types::streams::StreamsBucket>(STREAMS_STORAGE_KEY),
        DesktopEnv::get_storage::<stremio_core::types::content_settings::ContentSettingsBucket>(
            CONTENT_SETTINGS_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::stream_presets::StreamPresetsBucket>(
            STREAM_PRESETS_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::server_urls::ServerUrlsBucket>(
            STREAMING_SERVER_URLS_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::server_urls::ServerUrlsBucket>(
            "server_urls"
        ),
        DesktopEnv::get_storage::<stremio_core::types::notifications::NotificationsBucket>(
            NOTIFICATIONS_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::search_history::SearchHistoryBucket>(
            SEARCH_HISTORY_STORAGE_KEY
        ),
        DesktopEnv::get_storage::<stremio_core::types::events::DismissedEventsBucket>(
            DISMISSED_EVENTS_STORAGE_KEY
        ),
    );

    // The profile identity gates every bucket below: a read *error* (as
    // opposed to an absent profile on a fresh install) must fail startup
    // instead of degrading to a guest session over a signed-in user's
    // buckets, mirroring `profile_scope::active_scope`'s refusal to guess.
    let profile = match profile_result {
        Ok(value) => value.unwrap_or_default(),
        Err(error) => {
            return Err(anyhow::anyhow!(error.to_string()))
                .context("could not read the stored profile identity");
        }
    };
    let profile_uid = profile.uid();
    // Library merges are uid-guarded by `merge_bucket` itself.
    let mut library = stremio_core::types::library::LibraryBucket::new(profile_uid.clone(), vec![]);
    if let Some(recent_bucket) = storage_value(LIBRARY_RECENT_STORAGE_KEY, library_recent_result) {
        library.merge_bucket(recent_bucket);
    }
    if let Some(other_bucket) = storage_value(LIBRARY_STORAGE_KEY, library_result) {
        library.merge_bucket(other_bucket);
    }
    // Every other bucket is reconciled against the profile identity: a
    // bucket stamped with a different user (crash mid-switch/logout, when
    // profile and bucket pushes land independently) is discarded instead
    // of hydrating this session with the other profile's rows.
    let streams_bucket = storage_value(STREAMS_STORAGE_KEY, streams_result).map_or_else(
        || stremio_core::types::streams::StreamsBucket::new(profile_uid.clone()),
        |bucket| {
            reconcile_bucket(
                bucket,
                &profile_uid,
                "streams",
                |bucket| bucket.uid.clone(),
                |bucket| bucket.uid.clone_from(&profile_uid),
                || stremio_core::types::streams::StreamsBucket::new(profile_uid.clone()),
            )
        },
    );
    let content_settings = storage_value(CONTENT_SETTINGS_STORAGE_KEY, content_settings_result)
        .map_or_else(
            || {
                stremio_core::types::content_settings::ContentSettingsBucket::new(
                    profile_uid.clone(),
                )
            },
            |bucket| {
                reconcile_bucket(
                    bucket,
                    &profile_uid,
                    "content_settings",
                    |bucket| bucket.uid.clone(),
                    |bucket| bucket.uid.clone_from(&profile_uid),
                    || {
                        stremio_core::types::content_settings::ContentSettingsBucket::new(
                            profile_uid.clone(),
                        )
                    },
                )
            },
        );
    let stream_presets = storage_value(STREAM_PRESETS_STORAGE_KEY, stream_presets_result)
        .map_or_else(
            || stremio_core::types::stream_presets::StreamPresetsBucket::new(profile_uid.clone()),
            |bucket| {
                reconcile_bucket(
                    bucket,
                    &profile_uid,
                    "stream_presets",
                    |bucket| bucket.uid.clone(),
                    |bucket| bucket.uid.clone_from(&profile_uid),
                    || {
                        stremio_core::types::stream_presets::StreamPresetsBucket::new(
                            profile_uid.clone(),
                        )
                    },
                )
            },
        );
    let server_urls = storage_value(STREAMING_SERVER_URLS_STORAGE_KEY, server_urls_result)
        .or_else(|| storage_value("server_urls", legacy_server_urls_result))
        .map_or_else(
            || {
                stremio_core::types::server_urls::ServerUrlsBucket::new::<DesktopEnv>(
                    profile_uid.clone(),
                )
            },
            |bucket| {
                reconcile_bucket(
                    bucket,
                    &profile_uid,
                    "server_urls",
                    |bucket| bucket.uid.clone(),
                    |bucket| bucket.uid.clone_from(&profile_uid),
                    || {
                        stremio_core::types::server_urls::ServerUrlsBucket::new::<DesktopEnv>(
                            profile_uid.clone(),
                        )
                    },
                )
            },
        );
    let notifications = storage_value(NOTIFICATIONS_STORAGE_KEY, notifications_result).map_or_else(
        || {
            stremio_core::types::notifications::NotificationsBucket::new::<DesktopEnv>(
                profile_uid.clone(),
                vec![],
            )
        },
        |bucket| {
            reconcile_bucket(
                bucket,
                &profile_uid,
                "notifications",
                |bucket| bucket.uid.clone(),
                |bucket| bucket.uid.clone_from(&profile_uid),
                || {
                    stremio_core::types::notifications::NotificationsBucket::new::<DesktopEnv>(
                        profile_uid.clone(),
                        vec![],
                    )
                },
            )
        },
    );
    let search_history = storage_value(SEARCH_HISTORY_STORAGE_KEY, search_history_result)
        .map_or_else(
            || stremio_core::types::search_history::SearchHistoryBucket::new(profile_uid.clone()),
            |bucket| {
                reconcile_bucket(
                    bucket,
                    &profile_uid,
                    "search_history",
                    |bucket| bucket.uid.clone(),
                    |bucket| bucket.uid.clone_from(&profile_uid),
                    || {
                        stremio_core::types::search_history::SearchHistoryBucket::new(
                            profile_uid.clone(),
                        )
                    },
                )
            },
        );
    let dismissed_events = storage_value(DISMISSED_EVENTS_STORAGE_KEY, dismissed_events_result)
        .map_or_else(
            || stremio_core::types::events::DismissedEventsBucket::new(profile_uid.clone()),
            |bucket| {
                reconcile_bucket(
                    bucket,
                    &profile_uid,
                    "dismissed_events",
                    |bucket| bucket.uid.clone(),
                    |bucket| bucket.uid.clone_from(&profile_uid),
                    || stremio_core::types::events::DismissedEventsBucket::new(profile_uid.clone()),
                )
            },
        );

    tracing::info!(
        addons_count = profile.addons.len(),
        library_items_count = library.items.len(),
        notifications_count = notifications.items.len(),
        search_history_count = search_history.items.len(),
        "startup storage hydrated"
    );

    Ok(StartupStorage {
        profile,
        library,
        streams_bucket,
        content_settings,
        stream_presets,
        server_urls,
        notifications,
        search_history,
        dismissed_events,
    })
}

fn storage_value<T>(
    key: &str,
    result: Result<Option<T>, stremio_core::runtime::EnvError>,
) -> Option<T> {
    match result {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(%error, key, "startup storage bucket could not be read");
            None
        }
    }
}

fn ranking_mode_name(mode: stream_ranking::RankingMode) -> &'static str {
    match mode {
        stream_ranking::RankingMode::Smart => "Smart",
        stream_ranking::RankingMode::Quality => "Quality",
        stream_ranking::RankingMode::Smallest => "Smallest",
        stream_ranking::RankingMode::Seeders => "Seeders",
        stream_ranking::RankingMode::Original => "Original",
    }
}

/// Persists a desktop per-account preference under the scope of the
/// profile live in the runtime *at call time*. Reading the stored profile
/// back from storage here would race a profile switch (the stored copy
/// lags the live session), writing the preference into the outgoing
/// profile's bucket; the live model is the identity the user acted on.
fn persist_profile_setting(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    key: &'static str,
    value: &'static str,
) {
    let Some(scope_id) = runtime
        .model()
        .ok()
        .map(|model| profile_scope::scope_for_uid(model.ctx.profile.uid().as_ref()))
    else {
        tracing::warn!(
            key,
            "could not persist profile setting without the active identity"
        );
        return;
    };
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(async move {
                if let Err(error) = db::set_profile_setting(&scope_id, key, value).await {
                    tracing::warn!(%error, key, "could not persist profile setting");
                }
            });
        }
        Err(error) => {
            tracing::warn!(%error, key, "could not persist profile setting without a runtime");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiSink;
    use stremio_core::{
        models::{
            common::{Loadable, ResourceLoadable},
            meta_details::MetaDetails,
        },
        types::{
            addon::{ResourcePath, ResourceRequest},
            content_settings::ContentSettingsBucket,
            profile::Profile,
            resource::Stream,
        },
    };

    #[test]
    fn startup_updates_the_embedded_address_and_preserves_external_servers() {
        let parse = |value| url::Url::parse(value).expect("valid server URL");
        let embedded = parse("http://127.0.0.1:32123");
        let mut servers = ServerUrlsBucket::default();
        servers.add_url::<DesktopEnv>(parse("http://127.0.0.1:11471"));
        for saved in [
            "http://127.0.0.1:11470",
            "http://127.0.0.1:32122/",
            "file:///tmp/invalid-server",
        ] {
            assert_eq!(
                streaming_server_at_startup(&parse(saved), embedded.clone(), &servers),
                embedded,
                "saved URL {saved} should use the current embedded server"
            );
        }
        for saved in ["https://remote.example/stremio/", "http://127.0.0.1:11471"] {
            assert_eq!(
                streaming_server_at_startup(&parse(saved), embedded.clone(), &servers),
                parse(saved),
                "saved URL {saved} should survive startup"
            );
        }
    }

    struct RecordingSink(Arc<Mutex<Vec<UiEvent>>>);

    impl UiSink for RecordingSink {
        fn send(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }

        fn quit(&self) {}
    }

    fn recorded(events: &Arc<Mutex<Vec<UiEvent>>>) -> Vec<UiEvent> {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn stream_details(content_id: &str) -> MetaDetails {
        let stream: Stream = serde_json::from_value(serde_json::json!({
            "name": "Some Stream",
            "url": "https://example.com/stream",
        }))
        .expect("stream fixture");
        MetaDetails {
            streams: vec![ResourceLoadable {
                request: ResourceRequest {
                    base: url::Url::parse("https://addon.example/manifest.json")
                        .expect("valid url"),
                    path: ResourcePath {
                        resource: "stream".to_owned(),
                        r#type: "movie".to_owned(),
                        id: content_id.to_owned(),
                        extra: vec![],
                    },
                },
                content: Some(Loadable::Ready(vec![stream])),
            }],
            ..Default::default()
        }
    }

    fn test_controller(
        content_id: &str,
    ) -> (
        StreamActionController,
        Arc<PlaybackSelections>,
        Arc<Mutex<Vec<UiEvent>>>,
    ) {
        let bucket = ContentSettingsBucket::new(None);
        let model = crate::app_model::test_model(Profile::default(), bucket.clone());
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        // Keep the receiver open for the test's lifetime (event_loop pattern).
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);

        let events = Arc::new(Mutex::new(Vec::new()));
        let ui = UiHandle::new(RecordingSink(Arc::clone(&events)));
        let navigation = NavigationController::new(Tab::Board.index());
        let ui_state = Arc::new(AppUiState::new());
        let discover = DiscoverController::new(
            Arc::clone(&runtime),
            navigation.clone(),
            ui.clone(),
            Arc::clone(&ui_state),
        );
        let selections = Arc::new(PlaybackSelections::default());
        let addon = crate::models::fixture_addon(
            "https://addon.example/manifest.json",
            "Addon",
            serde_json::json!([]),
        );
        let views = selections.rebuild(&stream_details(content_id), &[addon], &bucket);
        assert_eq!(views.len(), 1, "fixture rebuild yields one stream view");

        let controller = StreamActionController {
            runtime,
            playback_selections: Arc::clone(&selections),
            navigation,
            ui,
            ui_state,
            discover,
            clipboard: Arc::new(Mutex::new(None)),
            play_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            play_commit_lock: Arc::new(Mutex::new(())),
        };
        (controller, selections, events)
    }

    #[test]
    fn stale_stream_id_from_previous_title_is_expired_for_play_and_copy() {
        let (controller, selections, events) = test_controller("ttA");
        let addon = crate::models::fixture_addon(
            "https://addon.example/manifest.json",
            "Addon",
            serde_json::json!([]),
        );
        let bucket = ContentSettingsBucket::new(None);
        let stale_id = "stream:ttA:0:0".to_owned();
        assert!(
            selections.resolve(&stale_id).is_some(),
            "current title selection resolves before navigation"
        );

        // Navigate to another title: the same indices now belong to ttB.
        let views_b = selections.rebuild(&stream_details("ttB"), &[addon], &bucket);
        assert_eq!(views_b.len(), 1);

        controller.play_stream(&stale_id);
        let snapshot = recorded(&events);
        assert_eq!(
            snapshot.len(),
            1,
            "expired play emits only the notice: {snapshot:?}"
        );
        assert!(
            matches!(&snapshot[0], UiEvent::ErrorMessage(message) if message == "That stream is no longer available. Choose it again."),
            "stale id reports expiry instead of playing the new title's stream: {snapshot:?}"
        );
        assert!(!controller.copy_stream_link(&stale_id));
        assert!(!controller.copy_magnet_link(&stale_id));
        assert!(
            selections.resolve(&views_b[0].id).is_some(),
            "current title selection still resolves"
        );
    }

    #[tokio::test]
    async fn double_play_stream_only_latest_click_opens_the_player() {
        let (controller, _selections, events) = test_controller("ttA");
        let current_id = "stream:ttA:0:0";

        // Pre-navigate to the player route so the first spawn's own
        // OpenPlayer dispatch is a no-op: the navigation revision then
        // cannot mask the generation guard this test isolates.
        controller.navigation.dispatch(NavigationIntent::OpenPlayer);

        controller.play_stream(current_id);
        controller.play_stream(current_id);

        // Let both queued spawns run: the generation guard must retire the
        // first click, so exactly one PlayerOpening is ever emitted.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let openings = recorded(&events)
                .iter()
                .filter(|event| matches!(event, UiEvent::PlayerOpening(_)))
                .count();
            if openings >= 1 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "latest click never opened the player: {:?}",
                recorded(&events)
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let openings = recorded(&events)
            .iter()
            .filter(|event| matches!(event, UiEvent::PlayerOpening(_)))
            .count();
        assert_eq!(openings, 1, "stale first click must not open the player");
    }

    #[tokio::test]
    async fn navigation_before_spawn_retires_pending_play() {
        let (controller, _selections, events) = test_controller("ttA");

        controller.play_stream("stream:ttA:0:0");
        // Navigate away before the spawned transaction gets to run.
        controller
            .navigation
            .dispatch(NavigationIntent::SelectTab(Tab::Discover));

        tokio::time::sleep(Duration::from_millis(200)).await;
        let openings = recorded(&events)
            .iter()
            .filter(|event| matches!(event, UiEvent::PlayerOpening(_)))
            .count();
        assert_eq!(
            openings, 0,
            "play transaction must be retired by the navigation revision check"
        );
    }

    #[test]
    fn recognizes_torrent_extension_case_insensitively() {
        assert!(WindowController::is_torrent_file(Path::new(
            "movie.torrent"
        )));
        assert!(WindowController::is_torrent_file(Path::new("show.TORRENT")));
        assert!(!WindowController::is_torrent_file(Path::new("video.mp4")));
    }

    #[test]
    fn bucket_owner_matrix_covers_switch_crash_states() {
        use stremio_core::types::profile::UserId;

        let uid = |id: &str| Some(UserId(id.to_owned()));
        assert_eq!(bucket_owner(&uid("a"), &uid("a")), BucketOwner::Keep);
        assert_eq!(bucket_owner(&uid("a"), &uid("b")), BucketOwner::Reset);
        assert_eq!(
            bucket_owner(&uid("a"), &None),
            BucketOwner::Reset,
            "a signed-in bucket must not hydrate a guest session"
        );
        assert_eq!(
            bucket_owner(&None, &uid("a")),
            BucketOwner::Adopt,
            "legacy unstamped buckets are adopted by the signed-in profile"
        );
        assert_eq!(bucket_owner(&None, &None), BucketOwner::Keep);
    }

    #[test]
    fn reconcile_bucket_resets_foreign_and_restamps_legacy() {
        use chrono::Utc;
        use stremio_core::types::{profile::UserId, search_history::SearchHistoryBucket};

        let current = Some(UserId("current".to_owned()));
        let mut foreign = SearchHistoryBucket::new(Some(UserId("foreign".to_owned())));
        foreign.items.insert("query".to_owned(), Utc::now());
        let reset = reconcile_bucket(
            foreign,
            &current,
            "search_history",
            |bucket| bucket.uid.clone(),
            |bucket| bucket.uid.clone_from(&current),
            || SearchHistoryBucket::new(current.clone()),
        );
        assert!(reset.items.is_empty(), "foreign rows are discarded");
        assert_eq!(reset.uid, current);

        let mut legacy = SearchHistoryBucket::new(None);
        legacy.items.insert("query".to_owned(), Utc::now());
        let adopted = reconcile_bucket(
            legacy,
            &current,
            "search_history",
            |bucket| bucket.uid.clone(),
            |bucket| bucket.uid.clone_from(&current),
            || SearchHistoryBucket::new(current.clone()),
        );
        assert_eq!(adopted.items.len(), 1, "legacy rows survive adoption");
        assert_eq!(adopted.uid, current, "adopted bucket is restamped");
    }

    #[test]
    fn sync_dispatch_is_retained_not_claimed_during_profile_operation() {
        use stremio_core::types::content_settings::ContentSettingsBucket;

        let model =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None));
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        let ui_state = Arc::new(AppUiState::new());

        assert!(ui_state.begin_profile_manager_operation());
        dispatch_sync_now_actions(&runtime, &ui_state);
        assert!(
            ui_state.take_pending_sync(),
            "the refresh is retained for replay after the operation settles"
        );
        assert!(
            ui_state.try_claim_refresh_user_pull(),
            "no refresh claim was taken behind the profile operation"
        );
        assert!(ui_state.consume_profile_manager_operation());
    }

    #[test]
    fn sync_dispatch_is_retained_during_profile_switch() {
        use stremio_core::types::content_settings::ContentSettingsBucket;

        let model =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None));
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        let ui_state = Arc::new(AppUiState::new());

        ui_state.mark_profile_switch_started();
        dispatch_sync_now_actions(&runtime, &ui_state);
        assert!(ui_state.take_pending_sync());
        assert!(ui_state.try_claim_refresh_user_pull());
    }
}
