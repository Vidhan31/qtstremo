use std::sync::{Arc, Mutex, OnceLock};

use core_env::DesktopEnv;
use stremio_core::{
    models::library_with_filters::{
        LibraryFilter, LibraryRequest, LibraryWithFilters, Selected, Sort,
    },
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLibraryWithFilters, ActionLoad},
    },
    types::streams::StreamsItemKey,
};

use crate::{
    app_model::{AppModel, AppModelField},
    models::{
        Fingerprint, SyncFingerprint, clear_sync_fingerprint, library_details_video_id,
        pagination::{PaginationIdentity, PaginationScope, gate as pagination_gate},
        sync_fingerprint_changed,
    },
    navigation::NavigationController,
    ui::{LibrarySyncView, MediaCardView, UiHandle},
    ui_state::AppUiState,
};

static SEARCH_QUERY: OnceLock<Mutex<String>> = OnceLock::new();
static ACTIVE_TYPE_LABEL: OnceLock<Mutex<String>> = OnceLock::new();
static ACTIVE_SORT_LABEL: OnceLock<Mutex<String>> = OnceLock::new();
static LAST_SYNC_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryViewMode {
    ContinueWatching,
    FullLibrary,
}

fn get_search_query() -> &'static Mutex<String> {
    SEARCH_QUERY.get_or_init(|| Mutex::new(String::new()))
}

/// Whether another page exists and how many items are loaded, for
/// either library projection (full library or Continue Watching).
fn library_page_state<F: LibraryFilter>(library: &LibraryWithFilters<F>) -> (bool, usize) {
    (
        library.selectable.next_page.is_some(),
        library.catalog.len(),
    )
}

fn active_type_slot() -> &'static Mutex<String> {
    ACTIVE_TYPE_LABEL.get_or_init(|| Mutex::new("All".to_owned()))
}

fn active_sort_slot() -> &'static Mutex<String> {
    ACTIVE_SORT_LABEL.get_or_init(|| Mutex::new("Last Watched".to_owned()))
}

fn sort_from_label(label: &str) -> Sort {
    match label {
        "A–Z" | "A-Z" => Sort::Name,
        "Z–A" | "Z-A" => Sort::NameReverse,
        "Most Watched" => Sort::TimesWatched,
        "Watched" => Sort::Watched,
        "Not Watched" => Sort::NotWatched,
        _ => Sort::LastWatched,
    }
}

fn sort_label(sort: &Sort) -> &'static str {
    match sort {
        Sort::LastWatched => "Last Watched",
        Sort::Name => "A–Z",
        Sort::NameReverse => "Z–A",
        Sort::TimesWatched => "Most Watched",
        Sort::Watched => "Watched",
        Sort::NotWatched => "Not Watched",
    }
}

fn type_from_label(label: &str) -> Option<String> {
    match label {
        "All" => None,
        "Movies" => Some("movie".to_owned()),
        "Series" => Some("series".to_owned()),
        "Others" => Some("other".to_owned()),
        value => Some(value.to_lowercase()),
    }
}

fn type_label(value: Option<&str>) -> &'static str {
    match value {
        Some("movie") => "Movies",
        Some("series") => "Series",
        Some("other") => "Others",
        _ => "All",
    }
}

pub fn clear_sync_state() {
    clear_sync_fingerprint(&LAST_SYNC_STATE);
    pagination_gate().reset(PaginationScope::Library);
    pagination_gate().reset(PaginationScope::ContinueWatching);
}

#[derive(Clone)]
pub struct LibraryController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
    downloads: Option<crate::models::downloads::DownloadsController>,
}

impl_opaque_debug!(LibraryController);

impl LibraryController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
        ui_state: Arc<AppUiState>,
    ) -> Self {
        Self {
            runtime,
            navigation,
            ui,
            ui_state,
            downloads: None,
        }
    }

    #[must_use]
    pub fn with_downloads(
        mut self,
        downloads: crate::models::downloads::DownloadsController,
    ) -> Self {
        self.downloads = Some(downloads);
        self
    }

    pub fn load_next_page(&self) {
        let continue_watching = self.ui_state.continue_watching_mode();
        let identity = self.runtime.model().ok().and_then(|model| {
            if continue_watching {
                model
                    .continue_watching
                    .selectable
                    .next_page
                    .as_ref()
                    .and_then(|next_page| {
                        PaginationIdentity::new(
                            PaginationScope::ContinueWatching,
                            model
                                .continue_watching
                                .selected
                                .as_ref()
                                .map(|selected| &selected.request),
                            &next_page.request,
                        )
                    })
            } else {
                model
                    .library
                    .selectable
                    .next_page
                    .as_ref()
                    .and_then(|next_page| {
                        PaginationIdentity::new(
                            PaginationScope::Library,
                            model
                                .library
                                .selected
                                .as_ref()
                                .map(|selected| &selected.request),
                            &next_page.request,
                        )
                    })
            }
        });
        if pagination_gate().try_begin(identity) {
            self.runtime.dispatch(RuntimeAction {
                field: Some(if continue_watching {
                    AppModelField::ContinueWatching
                } else {
                    AppModelField::Library
                }),
                action: Action::LibraryWithFilters(ActionLibraryWithFilters::LoadNextPage),
            });
        }
    }

    pub fn type_changed(&self, label: &str) {
        self.ui.emit(crate::ui::UiEvent::LibraryResetScroll);
        label.clone_into(
            &mut *active_type_slot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        clear_sync_state();
        let r_type = type_from_label(label);
        let sort_text = active_sort_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let sort = sort_from_label(&sort_text);
        let continue_watching = self.ui_state.continue_watching_mode();

        // Dispatch synchronously: `Runtime::dispatch` updates the model
        // inline, so a spawned task could only reorder this selection
        // against the next type/sort change and leave the library
        // filtered by the older request.
        self.runtime.dispatch(RuntimeAction {
            field: Some(if continue_watching {
                AppModelField::ContinueWatching
            } else {
                AppModelField::Library
            }),
            action: Action::Load(ActionLoad::LibraryWithFilters(Selected {
                request: LibraryRequest {
                    r#type: r_type,
                    sort,
                    page: stremio_core::models::library_with_filters::LibraryRequestPage::default(),
                },
            })),
        });
    }

    pub fn sort_changed(&self, label: &str) {
        self.ui.emit(crate::ui::UiEvent::LibraryResetScroll);
        label.clone_into(
            &mut *active_sort_slot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let type_text = active_type_slot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let r_type = type_from_label(&type_text);
        clear_sync_state();
        let sort = sort_from_label(label);
        let continue_watching = self.ui_state.continue_watching_mode();
        // Synchronous dispatch, as in `type_changed`: no spawned task
        // may reorder this sort against a later filter change.
        self.runtime.dispatch(RuntimeAction {
            field: Some(if continue_watching {
                AppModelField::ContinueWatching
            } else {
                AppModelField::Library
            }),
            action: Action::Load(ActionLoad::LibraryWithFilters(Selected {
                request: LibraryRequest {
                    r#type: r_type,
                    sort,
                    page: stremio_core::models::library_with_filters::LibraryRequestPage::default(),
                },
            })),
        });
    }

    /// Pages through the whole library while a search query is active,
    /// so the projection filter sees every item rather than only the
    /// pages the scroll position happened to load. Library pages are
    /// cumulative slices of the on-disk bucket, so exhausting them is
    /// local work with no network involved. The loop stops as soon as
    /// a dispatch fails to grow the catalog (last page reached, or the
    /// pagination gate refused a duplicate dispatch).
    fn load_all_pages_for_search(&self, query: &str) {
        if query.trim().is_empty() {
            return;
        }
        while let Some((has_next_page, loaded_count)) = self.runtime.model().ok().map(|model| {
            if self.ui_state.continue_watching_mode() {
                library_page_state(&model.continue_watching)
            } else {
                library_page_state(&model.library)
            }
        }) {
            if !has_next_page {
                break;
            }
            self.load_next_page();
            let grown = self.runtime.model().is_ok_and(|model| {
                let loaded_now = if self.ui_state.continue_watching_mode() {
                    model.continue_watching.catalog.len()
                } else {
                    model.library.catalog.len()
                };
                loaded_now > loaded_count
            });
            if !grown {
                break;
            }
        }
    }

    pub fn search_changed(&self, query: &str) {
        self.ui.emit(crate::ui::UiEvent::LibraryResetScroll);
        clear_sync_state();
        query.clone_into(
            &mut *get_search_query()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        self.load_all_pages_for_search(query);

        if let Ok(model) = self.runtime.model() {
            let sync_view = if self.ui_state.continue_watching_mode() {
                build_sync(
                    &model.continue_watching,
                    &self.runtime,
                    LibraryViewMode::ContinueWatching,
                )
            } else {
                build_sync(&model.library, &self.runtime, LibraryViewMode::FullLibrary)
            };
            if let Some(view) = sync_view.1 {
                self.ui.emit(crate::ui::UiEvent::LibrarySynced(view));
            }
        }
    }

    pub fn select_item(&self, id: String, media_type: String, video_id: String) {
        let video_id = (!video_id.is_empty()).then_some(video_id);
        crate::models::details::open_details_route(&self.ui, &self.runtime, &self.navigation, &id);
        crate::models::details::load_meta_details_for_video(
            &self.runtime,
            id,
            Some(media_type),
            video_id,
        );
    }

    pub fn remove_item(&self, id: String) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::RemoveFromLibrary(id)),
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the value is forwarded unchanged to stremio-core's watched-state action"
    )]
    pub fn set_watched(&self, id: String, is_watched: bool) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::LibraryItemMarkAsWatched { id, is_watched }),
        });
    }

    pub fn dismiss_item(&self, id: String) {
        if id.is_empty() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::RewindLibraryItem(id.clone())),
        });
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::DismissNotificationItem(id)),
        });
    }

    pub fn play_item(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        // Quick Play always targets the resume video while
        // `time_offset > 0`, in every library mode; prefer a verified
        // finished offline download before falling back to the saved
        // online stream.
        let play_target = self.runtime.model().ok().and_then(|model| {
            let item = model.ctx.library.items.get(id)?;
            let video_id = library_details_video_id(
                item.state.video_id.as_deref(),
                item.state.time_offset,
                item.behavior_hints.default_video_id.as_deref(),
                false,
            )?;
            let saved_stream = model
                .ctx
                .streams
                .items
                .get(&StreamsItemKey {
                    meta_id: id.to_owned(),
                    video_id: video_id.to_owned(),
                })
                .cloned();
            Some((video_id.to_owned(), saved_stream))
        });
        if let Some((video_id, saved_stream)) = play_target {
            if let Some(downloads) = &self.downloads
                && downloads.try_play_offline_for_video(id, &video_id)
            {
                return;
            }
            if let Some(saved_stream) = saved_stream {
                crate::deep_link::open_saved_stream(
                    &self.ui,
                    &self.runtime,
                    &self.navigation,
                    saved_stream,
                );
            }
        }
    }
}

#[tracing::instrument(skip_all)]
#[expect(
    clippy::too_many_lines,
    reason = "library projection combines pagination, authentication, and item state into one consistent snapshot"
)]
pub fn build_sync<F: LibraryFilter>(
    library: &LibraryWithFilters<F>,
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    view_mode: LibraryViewMode,
) -> ((bool, bool), Option<LibrarySyncView>) {
    let continue_watching_mode = matches!(view_mode, LibraryViewMode::ContinueWatching);
    let pagination_scope = match view_mode {
        LibraryViewMode::ContinueWatching => PaginationScope::ContinueWatching,
        LibraryViewMode::FullLibrary => PaginationScope::Library,
    };
    let pagination_identity = library.selectable.next_page.as_ref().and_then(|next_page| {
        PaginationIdentity::new(
            pagination_scope,
            library.selected.as_ref().map(|selected| &selected.request),
            &next_page.request,
        )
    });
    pagination_gate().observe(pagination_scope, pagination_identity);
    let has_next_page = pagination_identity.is_some();

    let query = get_search_query()
        .lock()
        .map(|q| q.clone())
        .unwrap_or_default();
    let normalized_query = query.to_lowercase();
    let (authenticated, notification_counts, saved_stream_keys, offline_keys) = runtime
        .model()
        .ok()
        .map(|model| {
            let counts = model
                .ctx
                .notifications
                .items
                .iter()
                .map(|(id, items)| (id.clone(), items.len()))
                .collect::<std::collections::HashMap<_, _>>();
            let saved_stream_keys = model
                .ctx
                .streams
                .items
                .keys()
                .cloned()
                .collect::<std::collections::HashSet<_>>();
            let uid = model.ctx.profile.uid();
            let offline_keys = model
                .ctx
                .downloads
                .visible(&uid)
                .filter(|d| d.status == stremio_core::types::downloads::DownloadStatus::Finished)
                .filter_map(|d| Some((d.meta_id()?.to_owned(), d.video_id()?.to_owned())))
                .collect::<std::collections::HashSet<_>>();
            (
                model.ctx.profile.auth.is_some(),
                counts,
                saved_stream_keys,
                offline_keys,
            )
        })
        .unwrap_or_default();

    let mut raw_items = Vec::with_capacity(library.catalog.len());
    for item in &library.catalog {
        if !normalized_query.is_empty() && !item.name.to_lowercase().contains(&normalized_query) {
            continue;
        }
        raw_items.push(item);
    }
    let mut fingerprint = Fingerprint::new();
    fingerprint.str(&normalized_query);
    fingerprint.bool(authenticated);
    fingerprint.bool(continue_watching_mode);
    if let Some(selected) = &library.selected {
        fingerprint.optional_str(selected.request.r#type.as_deref());
        fingerprint.str(sort_label(&selected.request.sort));
    }
    for item in &raw_items {
        fingerprint.str(&item.id);
        fingerprint.str(&item.r#type);
        fingerprint.optional_str(item.behavior_hints.default_video_id.as_deref());
        fingerprint.bool(item.watched());
        fingerprint.u64(item.progress().to_bits());
        // The projected video/can-play depend on the raw resume state
        // and on the streams bucket, neither of which the percentage
        // captures (a zero duration pins progress at 0 while the resume
        // video changes; saving a stream flips can-play alone).
        fingerprint.optional_str(item.state.video_id.as_deref());
        fingerprint.u64(item.state.time_offset);
        fingerprint.u64(item.state.duration);
        let effective_video_id = library_details_video_id(
            item.state.video_id.as_deref(),
            item.state.time_offset,
            item.behavior_hints.default_video_id.as_deref(),
            !continue_watching_mode,
        );
        fingerprint.optional_str(effective_video_id);
        // Quick Play resolves the resume video first, independently of
        // the details-navigation video above.
        let play_video_id = library_details_video_id(
            item.state.video_id.as_deref(),
            item.state.time_offset,
            item.behavior_hints.default_video_id.as_deref(),
            false,
        );
        fingerprint.optional_str(play_video_id);
        fingerprint.bool(play_video_id.is_some_and(|video_id| {
            saved_stream_keys.contains(&StreamsItemKey {
                meta_id: item.id.clone(),
                video_id: video_id.to_owned(),
            })
        }));
        fingerprint.bool(play_video_id.is_some_and(|video_id| {
            offline_keys.contains(&(item.id.clone(), video_id.to_owned()))
        }));
        fingerprint.str(&item.name);
        fingerprint.optional_str(item.poster.as_ref().map(url::Url::as_str));
        fingerprint.usize(
            notification_counts
                .get(&item.id)
                .copied()
                .unwrap_or_default(),
        );
    }
    if !sync_fingerprint_changed(&LAST_SYNC_STATE, fingerprint.finish()) {
        return ((has_next_page, authenticated), None);
    }

    let active_type = library.selected.as_ref().map(|selected| {
        let label = type_label(selected.request.r#type.as_deref()).to_owned();
        label.clone_into(
            &mut *active_type_slot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        label
    });
    let active_sort = library.selected.as_ref().map_or_else(
        || "Last Watched".to_owned(),
        |selected| {
            let label = sort_label(&selected.request.sort).to_owned();
            label.clone_into(
                &mut *active_sort_slot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            label
        },
    );

    let visible_items = raw_items
        .into_iter()
        .map(|item| {
            let progress = item.progress();
            let effective_video_id = library_details_video_id(
                item.state.video_id.as_deref(),
                item.state.time_offset,
                item.behavior_hints.default_video_id.as_deref(),
                !continue_watching_mode,
            );
            MediaCardView {
                id: item.id.clone(),
                media_type: item.r#type.clone(),
                video_id: effective_video_id.unwrap_or_default().to_owned(),
                title: item.name.clone(),
                poster_url: item
                    .poster
                    .as_ref()
                    .map(url::Url::to_string)
                    .unwrap_or_default(),
                description: item.r#type.clone(),
                show_checkmark: item.watched(),
                show_progress: progress > 0.0,
                progress_value: crate::models::progress_to_f32((progress / 100.0).clamp(0.0, 1.0)),
                new_videos: i32::try_from(
                    notification_counts
                        .get(&item.id)
                        .copied()
                        .unwrap_or_default()
                        .min(99),
                )
                .unwrap_or(99),
                can_play: library_details_video_id(
                    item.state.video_id.as_deref(),
                    item.state.time_offset,
                    item.behavior_hints.default_video_id.as_deref(),
                    false,
                )
                .is_some_and(|video_id| {
                    offline_keys.contains(&(item.id.clone(), video_id.to_owned()))
                        || saved_stream_keys.contains(&StreamsItemKey {
                            meta_id: item.id.clone(),
                            video_id: video_id.to_owned(),
                        })
                }),
                is_offline_available: library_details_video_id(
                    item.state.video_id.as_deref(),
                    item.state.time_offset,
                    item.behavior_hints.default_video_id.as_deref(),
                    false,
                )
                .is_some_and(|video_id| {
                    offline_keys.contains(&(item.id.clone(), video_id.to_owned()))
                }),
            }
        })
        .collect();

    (
        (has_next_page, authenticated),
        Some(LibrarySyncView {
            has_next_page,
            authenticated,
            active_type,
            active_sort,
            items: visible_items,
        }),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use core_env::DesktopEnv;

    use stremio_core::{
        models::library_with_filters::{LibraryRequest, LibraryRequestPage, Selected, Sort},
        runtime::Runtime,
        types::{
            content_settings::ContentSettingsBucket,
            library::{LibraryItem, LibraryItemState},
            profile::Profile,
            resource::{MetaItemBehaviorHints, PosterShape, Stream},
            streams::{StreamsItem, StreamsItemKey},
        },
    };

    use super::{LibraryViewMode, build_sync, clear_sync_state};

    fn library_item(time_offset: u64, video_id: &str) -> LibraryItem {
        LibraryItem {
            id: "tt1".to_owned(),
            name: "Show One".to_owned(),
            r#type: "series".to_owned(),
            poster: None,
            poster_shape: PosterShape::default(),
            removed: false,
            temp: false,
            ctime: None,
            mtime: chrono::Utc::now(),
            state: LibraryItemState {
                video_id: Some(video_id.to_owned()),
                time_offset,
                // Zero duration pins upstream progress at 0%, so only
                // the raw resume fields distinguish these fixtures.
                duration: 0,
                ..Default::default()
            },
            behavior_hints: MetaItemBehaviorHints {
                default_video_id: Some("default-ep".to_owned()),
                ..MetaItemBehaviorHints::default()
            },
        }
    }

    fn saved_stream(video_id: &str) -> StreamsItem {
        let stream: Stream = serde_json::from_value(serde_json::json!({
            "url": "https://example.com/stream.mp4",
        }))
        .expect("stream fixture");
        let transport: url::Url = "https://addon.example/manifest.json"
            .parse()
            .expect("valid url");
        StreamsItem {
            stream,
            r#type: "series".to_owned(),
            meta_id: "tt1".to_owned(),
            video_id: video_id.to_owned(),
            meta_transport_url: transport.clone(),
            stream_transport_url: transport,
            state: None,
            mtime: chrono::Utc::now(),
        }
    }

    #[test]
    fn rewound_item_plays_default_video_and_resume_changes_reemit() {
        clear_sync_state();

        let mut model =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::default());
        // Only the default episode has a saved stream; the stale resume
        // episode does not.
        model.ctx.streams.items.insert(
            StreamsItemKey {
                meta_id: "tt1".to_owned(),
                video_id: "default-ep".to_owned(),
            },
            saved_stream("default-ep"),
        );
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);

        // Rewound: offset cleared, stale resume video left behind.
        let mut library: stremio_core::models::library_with_filters::LibraryWithFilters<
            stremio_core::models::library_with_filters::NotRemovedFilter,
        > = stremio_core::models::library_with_filters::LibraryWithFilters {
            selected: Some(Selected {
                request: LibraryRequest {
                    r#type: None,
                    sort: Sort::LastWatched,
                    page: LibraryRequestPage::default(),
                },
            }),
            catalog: vec![library_item(0, "stale-ep")],
            ..Default::default()
        };

        let (_, view) = build_sync(&library, &runtime, LibraryViewMode::FullLibrary);
        let view = view.expect("first projection emits");
        assert_eq!(view.items[0].video_id, "default-ep");
        assert!(
            view.items[0].can_play,
            "saved stream for the projected default video makes the card playable"
        );

        // In-progress in Continue Watching: the resume video wins, and
        // it has no saved stream.
        library.catalog = vec![library_item(5_000, "stale-ep")];
        let (_, view) = build_sync(&library, &runtime, LibraryViewMode::ContinueWatching);
        let view = view.expect("mode/progress change re-emits");
        assert_eq!(view.items[0].video_id, "stale-ep");
        assert!(!view.items[0].can_play);

        // Identical projection deduplicates...
        let (_, duplicate) = build_sync(&library, &runtime, LibraryViewMode::ContinueWatching);
        assert!(duplicate.is_none(), "identical projection is deduplicated");

        // ...but advancing the resume pointer at the same 0% progress
        // (zero duration) must re-emit with the new video.
        library.catalog = vec![library_item(5_000, "ep2")];
        let (_, view) = build_sync(&library, &runtime, LibraryViewMode::ContinueWatching);
        let view = view.expect("resume video change re-emits despite unchanged progress");
        assert_eq!(view.items[0].video_id, "ep2");
    }

    #[test]
    fn active_search_pages_until_the_whole_library_is_loaded() {
        use std::sync::Arc;

        use stremio_core::{
            runtime::{
                RuntimeAction,
                msg::{Action, ActionLoad},
            },
            types::{
                content_settings::ContentSettingsBucket,
                library::{LibraryBucket, LibraryItem},
                profile::Profile,
            },
        };

        use crate::{
            app_model::{AppModelField, test_model},
            navigation::NavigationController,
            ui::{UiEvent, UiHandle, UiSink},
            ui_state::AppUiState,
        };

        use super::LibraryController;

        struct NullSink;
        impl UiSink for NullSink {
            fn send(&self, _event: UiEvent) {}
            fn quit(&self) {}
        }

        fn named_item(id: String, name: String) -> LibraryItem {
            let mut item = library_item(0, "ep1");
            item.id = id;
            item.name = name;
            item
        }

        // 250 items at the upstream page size of 100: the needle sorts
        // last by name, so it sits on the third page.
        let mut items: Vec<LibraryItem> = (0..249)
            .map(|index| named_item(format!("tt{index:04}"), format!("Item {index:03}")))
            .collect();
        items.push(named_item("tt9999".to_owned(), "Needle Title".to_owned()));

        let profile = Profile::default();
        let uid = profile.uid();
        let mut model = test_model(profile, ContentSettingsBucket::new(uid.clone()));
        model.ctx.library = LibraryBucket::new(uid, items);

        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Library),
            action: Action::Load(ActionLoad::LibraryWithFilters(Selected {
                request: LibraryRequest {
                    r#type: None,
                    sort: Sort::Name,
                    page: LibraryRequestPage::default(),
                },
            })),
        });

        let controller = LibraryController::new(
            Arc::clone(&runtime),
            NavigationController::new(0),
            UiHandle::new(NullSink),
            Arc::new(AppUiState::new()),
        );

        let loaded = runtime
            .model()
            .expect("model readable")
            .library
            .catalog
            .len();
        assert_eq!(loaded, 100, "only the first page loads before searching");

        // An empty query must not page anything.
        controller.load_all_pages_for_search("");
        let loaded = runtime
            .model()
            .expect("model readable")
            .library
            .catalog
            .len();
        assert_eq!(loaded, 100);

        controller.load_all_pages_for_search("needle");
        let model = runtime.model().expect("model readable");
        assert_eq!(
            model.library.catalog.len(),
            250,
            "active search must page until the library is exhausted"
        );
        assert!(
            model.library.catalog.iter().any(|item| item.id == "tt9999"),
            "the third-page needle must be among the loaded items"
        );
        assert!(
            model.library.selectable.next_page.is_none(),
            "no further page may remain after exhausting the library"
        );
    }
}
