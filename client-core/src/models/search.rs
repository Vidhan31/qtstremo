use std::{
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
};

use core_env::DesktopEnv;
use stremio_core::{
    models::{
        catalogs_with_extra::{CatalogsWithExtra, Selected},
        common::Loadable,
        local_search::LocalSearch,
    },
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCatalogsWithExtra, ActionLoad, ActionSearch},
    },
    types::{
        addon::{Descriptor, ExtraValue},
        content_settings::{ContentSettingsBucket, ContentSettingsGroup},
    },
};

use crate::{
    app_model::{AppModel, AppModelField},
    models::{
        CatalogScope, Fingerprint, SyncFingerprint, catalog_effective_titles,
        fingerprint_catalog_projection, project_catalog_section, queue_visible_catalog,
        spawn_catalog_visibility_loader, sync_fingerprint_changed,
    },
    navigation::{NavigationController, NavigationIntent},
    ui::{
        BoardSectionView, RecentSearchView, SearchResultsSyncView, SearchSuggestionView, UiEvent,
        UiHandle,
    },
    ui_state::AppUiState,
};

static LAST_LOCAL_SYNC_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();
static LAST_RESULTS_SYNC_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();
const LOCAL_SEARCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(250);

/// Suggestion count requested from upstream local search per edit.
pub(crate) const LOCAL_SEARCH_MAX_RESULTS: usize = 5;

/// Recent queries surfaced in the search box, newest first.
pub(crate) const RECENT_SEARCH_LIMIT: usize = 8;

#[derive(Clone)]
pub struct SearchController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
    catalog_loader: tokio::sync::mpsc::Sender<usize>,
    pending_local_search: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    local_search_execution: Arc<tokio::sync::Mutex<()>>,
}

impl_opaque_debug!(SearchController);

impl SearchController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
        ui_state: Arc<AppUiState>,
    ) -> Self {
        let catalog_loader = spawn_catalog_visibility_loader(&runtime, CatalogScope::Search);
        Self {
            runtime,
            navigation,
            ui,
            ui_state,
            catalog_loader,
            pending_local_search: Arc::new(Mutex::new(None)),
            local_search_execution: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn catalog_visible(&self, index: i32) {
        queue_visible_catalog(&self.catalog_loader, index);
    }

    /// Loads the next page of one search catalog. Upstream no-ops
    /// unless the catalog declares `skip` and its last page is ready,
    /// so repeated end-of-shelf triggers while a page is in flight
    /// are harmless.
    /// Retries a failed search catalog by replacing it wholesale:
    /// upstream `LoadNextPage` only accepts a ready last page, and a
    /// plain reload of the same selection reuses the existing
    /// catalog (matched by its first-page request), failed page
    /// included. Unloading first drops the failed page so the reload
    /// refetches it; the visibility loader then re-requests the
    /// retrying row's range. Loaded earlier pages are refetched as
    /// the first page; further pages re-page via end-of-shelf.
    pub fn catalog_retry(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        let selected = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.search.selected.clone());
        let Some(selected) = selected else {
            return;
        };
        invalidate_results_sync();
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Search),
            action: Action::Unload,
        });
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Search),
            action: Action::Load(ActionLoad::CatalogsWithExtra(selected)),
        });
        let _ = self.catalog_loader.try_send(index);
    }

    pub fn catalog_load_next_page(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Search),
            action: Action::CatalogsWithExtra(ActionCatalogsWithExtra::LoadNextPage(index)),
        });
    }

    pub fn query_edited(&self, query: &str, generation: u64) {
        self.ui_state
            .set_local_search_query(query.to_owned(), generation);
        let mut pending = self
            .pending_local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(task) = pending.take() {
            task.abort();
        }
        let runtime = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        let ui_state = Arc::clone(&self.ui_state);
        let local_search_execution = Arc::clone(&self.local_search_execution);
        let request_query = query.to_owned();
        let query = query.trim().to_owned();
        let query_for_device = query.clone();
        *pending = Some(tokio::spawn(async move {
            tokio::time::sleep(LOCAL_SEARCH_DEBOUNCE).await;
            let _ = run_if_local_search_current(
                &local_search_execution,
                &ui_state,
                &request_query,
                generation,
                || {
                    runtime.dispatch(RuntimeAction {
                        field: Some(AppModelField::LocalSearch),
                        action: Action::Search(ActionSearch::Search {
                            search_query: query,
                            max_results: LOCAL_SEARCH_MAX_RESULTS,
                        }),
                    });
                    let Ok(model) = runtime.model() else {
                        return;
                    };
                    if !ui_state.is_local_search_current(&request_query, generation) {
                        return;
                    }
                    if let Some(suggestions) =
                        build_local_search_sync(&model.local_search, &request_query, generation)
                    {
                        ui.emit(UiEvent::SearchLocalSynced(suggestions));
                    }
                    let on_device = crate::models::downloads::build_on_device_search_results(
                        &model,
                        &query_for_device,
                    );
                    drop(model);
                    ui.emit(UiEvent::SearchDownloadsSynced(on_device));
                },
            )
            .await;
        }));
    }

    pub fn submit_search(&self, query: &str, generation: u64) {
        self.ui_state
            .set_local_search_query(query.to_owned(), generation);
        if let Some(task) = self
            .pending_local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
        let query = query.trim().to_owned();
        if query.is_empty() {
            return;
        }

        if query.starts_with("magnet:") || query.starts_with("stremio:") {
            crate::deep_link::handle_command(
                crate::single_instance::AppCommand::Open(query),
                &self.ui,
                &self.runtime,
                &self.navigation,
                &self.ui_state,
            );
            return;
        }

        if let Some(state) = LAST_LOCAL_SYNC_STATE.get() {
            *state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        if let Some(state) = LAST_RESULTS_SYNC_STATE.get() {
            *state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        if let Ok(model) = self.runtime.model() {
            let on_device =
                crate::models::downloads::build_on_device_search_results(&model, &query);
            drop(model);
            self.ui.emit(UiEvent::SearchDownloadsSynced(on_device));
        }
        self.ui.emit(UiEvent::SearchSubmitted {
            query: query.clone(),
        });
        let transition = self.navigation.dispatch(NavigationIntent::OpenSearch {
            query: query.clone(),
        });
        self.ui.emit(UiEvent::NavigationChanged(transition.after));

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Search),
            action: Action::Load(ActionLoad::CatalogsWithExtra(Selected {
                r#type: None,
                extra: vec![ExtraValue {
                    name: "search".to_owned(),
                    value: query,
                }],
            })),
        });
    }

    pub fn open_item(&self, id: String, media_type: String, video_id: String, generation: u64) {
        self.ui_state
            .set_local_search_query(String::new(), generation);
        if let Some(task) = self
            .pending_local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
        self.ui.emit(UiEvent::SearchLocalSynced(Vec::new()));
        crate::models::details::open_details_route(&self.ui, &self.runtime, &self.navigation, &id);
        crate::models::details::load_meta_details_for_video(
            &self.runtime,
            id,
            Some(media_type),
            (!video_id.is_empty()).then_some(video_id),
        );
    }
}

async fn run_if_local_search_current<R>(
    execution_lock: &tokio::sync::Mutex<()>,
    ui_state: &AppUiState,
    query: &str,
    generation: u64,
    action: impl FnOnce() -> R,
) -> Option<R> {
    let _guard = execution_lock.lock().await;
    if !ui_state.is_local_search_current(query, generation) {
        return None;
    }
    Some(action())
}

/// What to do when the `LocalSearch` model changes under a query the
/// user already typed. A query edited before the Cinemeta feed landed
/// dispatches against a missing index and upstream leaves the previous
/// (empty) results untouched, so readiness must re-run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalSearchRefresh {
    /// The index just became usable: re-run the current query.
    RunCurrentQuery,
    /// The feed failed before anything was indexed: load it once more.
    RetryFeedLoad,
    /// Still loading, already ready, or the retry was already spent.
    None,
}

/// The event loop's remembered local-search index state across
/// model changes: whether the index has been seen ready, and whether
/// the one allowed feed reload retry was already spent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalSearchRefreshState {
    pub index_was_ready: bool,
    pub retry_done: bool,
}

#[must_use]
pub fn local_search_refresh(
    local_search: &LocalSearch,
    state: LocalSearchRefreshState,
) -> LocalSearchRefresh {
    if local_search.searcher.is_some() {
        return if state.index_was_ready {
            LocalSearchRefresh::None
        } else {
            LocalSearchRefresh::RunCurrentQuery
        };
    }
    let feed_failed = local_search.current_records.is_empty()
        && matches!(local_search.latest_records, Some(Loadable::Err(_)));
    if feed_failed && !state.retry_done {
        LocalSearchRefresh::RetryFeedLoad
    } else {
        LocalSearchRefresh::None
    }
}

pub fn build_local_search_sync(
    local_search: &LocalSearch,
    query: &str,
    generation: u64,
) -> Option<Vec<SearchSuggestionView>> {
    // Dedupe by identity, not by title: distinct titles sharing a
    // name (remakes, same-name episodes from different series) are
    // different suggestions, distinguished by id/type/year in the
    // view. Empty-name records are dropped upstream before indexing,
    // so they can never be real results.
    let mut seen_ids = HashSet::with_capacity(local_search.search_results.len());
    let unique_results = local_search
        .search_results
        .iter()
        .filter(|item| !item.name.is_empty())
        .filter(|item| seen_ids.insert((item.id.as_str(), item.r#type.as_str())))
        .collect::<Vec<_>>();

    let mut fingerprint = Fingerprint::new();
    fingerprint.str(query);
    fingerprint.u64(generation);
    for item in &unique_results {
        fingerprint.str(&item.id);
        fingerprint.str(&item.r#type);
        fingerprint.str(&item.name);
        fingerprint.optional_str(item.release_info.as_deref());
        fingerprint.optional_str(item.poster.as_ref().map(url::Url::as_str));
    }
    if !sync_fingerprint_changed(&LAST_LOCAL_SYNC_STATE, fingerprint.finish()) {
        return None;
    }

    Some(
        unique_results
            .iter()
            .map(|item| SearchSuggestionView {
                id: item.id.clone(),
                media_type: item.r#type.clone(),
                title: item.name.clone(),
                release_info: item.release_info.clone().unwrap_or_default(),
                poster_url: item
                    .poster
                    .as_ref()
                    .map(url::Url::to_string)
                    .unwrap_or_default(),
                query: query.to_owned(),
                generation,
            })
            .collect(),
    )
}

pub fn invalidate_results_sync() {
    if let Some(state) = LAST_RESULTS_SYNC_STATE.get() {
        *state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// Whether the addon's manifest catalog behind a section declares
/// the `skip` extra upstream paging relies on.
fn catalog_declares_skip(addons: &[Descriptor], section: &BoardSectionView) -> bool {
    addons
        .iter()
        .find(|addon| addon.transport_url.as_str() == section.addon_base)
        .and_then(|addon| {
            addon.manifest.catalogs.iter().find(|catalog| {
                catalog.id == section.catalog_id && catalog.r#type == section.r_type
            })
        })
        .is_some_and(|catalog| {
            catalog
                .extra
                .iter()
                .any(|extra| extra.name == stremio_core::constants::SKIP_EXTRA_PROP.name)
        })
}

/// Projects the upstream search-history bucket into the recent
/// queries shown in the search box: newest first (ties broken by
/// query text for determinism), blanks dropped (they can only come
/// from a hand-edited bucket; submitted queries are trimmed before
/// upstream records them).
#[must_use]
pub fn build_recent_searches(
    history: &stremio_core::types::search_history::SearchHistoryBucket,
) -> Vec<RecentSearchView> {
    let mut entries: Vec<(&String, &chrono::DateTime<chrono::Utc>)> = history
        .items
        .iter()
        .filter(|(query, _submitted_at)| !query.trim().is_empty())
        .collect();
    entries.sort_by(|left, right| right.1.cmp(left.1).then_with(|| left.0.cmp(right.0)));
    entries
        .into_iter()
        .take(RECENT_SEARCH_LIMIT)
        .map(|(query, _submitted_at)| RecentSearchView {
            query: (*query).clone(),
        })
        .collect()
}

pub fn build_results_sync(
    search: &CatalogsWithExtra,
    addons: &[Descriptor],
    content_settings: &ContentSettingsBucket,
) -> Option<SearchResultsSyncView> {
    let catalog_count = search.catalogs.len();
    let loading = search.catalogs.iter().any(|catalog| {
        catalog.first().is_none_or(|page| {
            page.content
                .as_ref()
                .is_none_or(|content| matches!(content, Loadable::Loading))
        })
    });

    // Search-group custom titles and hidden state live only in the bucket,
    // so they are fingerprinted here to re-emit on rename/hide edits.
    let effective_titles =
        catalog_effective_titles(addons, content_settings, &ContentSettingsGroup::Search);
    let mut fingerprint = Fingerprint::new();
    fingerprint.usize(catalog_count);
    fingerprint.bool(loading);
    for addon in addons {
        fingerprint.str(addon.transport_url.as_str());
        for catalog in &addon.manifest.catalogs {
            fingerprint.str(&catalog.id);
            fingerprint.str(&catalog.r#type);
            fingerprint.optional_str(catalog.name.as_deref());
            let key = (
                addon.transport_url.as_str(),
                catalog.id.as_str(),
                catalog.r#type.as_str(),
            );
            fingerprint.optional_str(effective_titles.get(&key).map(std::borrow::Cow::as_ref));
            fingerprint.bool(content_settings.catalog_hidden(
                &ContentSettingsGroup::Search,
                addon,
                catalog,
            ));
            // Whether this catalog may page is manifest-only state
            // (the `skip` extra); without it here, an addon update
            // toggling `skip` alone would hit the fingerprint dedupe
            // and keep advertising (or hiding) paging from the stale
            // manifest.
            fingerprint.bool(
                catalog
                    .extra
                    .iter()
                    .any(|extra| extra.name == stremio_core::constants::SKIP_EXTRA_PROP.name),
            );
        }
    }
    fingerprint_catalog_projection(&mut fingerprint, search, None);
    if !sync_fingerprint_changed(&LAST_RESULTS_SYNC_STATE, fingerprint.finish()) {
        return None;
    }

    let mut sections = Vec::with_capacity(search.catalogs.len());
    for (catalog_index, catalog) in search.catalogs.iter().enumerate() {
        let Some(page) = catalog.first() else {
            continue;
        };
        let catalog_name = effective_titles
            .get(&(
                page.request.base.as_str(),
                page.request.path.id.as_str(),
                page.request.path.r#type.as_str(),
            ))
            .map_or(page.request.path.id.as_str(), std::borrow::Cow::as_ref);
        if let Some(mut section) =
            project_catalog_section(catalog_index, catalog, catalog_name, None)
        {
            // The generic projection advertises a next page whenever
            // the last loaded page is non-empty; upstream can only
            // page catalogs whose manifest declares `skip`, so gate
            // the flag on that to avoid dead-end shelf triggers.
            if section.has_next_page && !catalog_declares_skip(addons, &section) {
                section.has_next_page = false;
            }
            sections.push(section);
        }
    }

    Some(SearchResultsSyncView {
        catalog_count: i32::try_from(catalog_count).unwrap_or(i32::MAX),
        loading,
        sections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one sequential fixture covers custom titles, dedupe, and skip-gated paging against the shared fingerprint state"
    )]
    fn search_projection_reflects_custom_titles_and_reemits_on_rename() {
        use stremio_core::{
            models::common::{Loadable, ResourceLoadable},
            types::{
                addon::{ExtraProp, ManifestExtra, OptionsLimit, ResourcePath, ResourceRequest},
                content_settings::{
                    ContentSettings, ContentSettingsBucket, ContentSettingsGroup,
                    ContentSettingsKey,
                },
                resource::MetaItemPreview,
            },
        };

        use crate::models::fixture_addon;

        let addon = fixture_addon(
            "https://addon-a.example/manifest.json",
            "Addon A",
            serde_json::json!([{"id": "top", "type": "movie", "name": "Top Movies"}]),
        );
        let item: MetaItemPreview = serde_json::from_value(
            serde_json::json!({"id": "m1", "type": "movie", "name": "Movie One"}),
        )
        .expect("meta fixture");
        let search = CatalogsWithExtra {
            catalogs: vec![vec![ResourceLoadable {
                request: ResourceRequest {
                    base: addon.transport_url.clone(),
                    path: ResourcePath {
                        resource: "catalog".to_owned(),
                        r#type: "movie".to_owned(),
                        id: "top".to_owned(),
                        extra: vec![],
                    },
                },
                content: Some(Loadable::Ready(vec![item])),
            }]],
            ..Default::default()
        };
        let bucket_with_title = |title: &str| {
            let mut bucket = ContentSettingsBucket::new(None);
            bucket.items.insert(
                ContentSettingsKey::from((
                    &ContentSettingsGroup::Search,
                    &addon,
                    &addon.manifest.catalogs[0],
                )),
                ContentSettings {
                    group: ContentSettingsGroup::Search,
                    position: 0,
                    hidden: false,
                    title: Some(title.to_owned()),
                },
            );
            bucket
        };

        invalidate_results_sync();
        let first = build_results_sync(
            &search,
            std::slice::from_ref(&addon),
            &bucket_with_title("Find Mine"),
        )
        .expect("first search projection emits");
        assert_eq!(first.sections.len(), 1);
        assert_eq!(first.sections[0].title, "Find Mine – Movie");
        assert!(
            !first.sections[0].has_next_page,
            "a catalog without a skip declaration must not advertise a next page"
        );

        let renamed = build_results_sync(
            &search,
            std::slice::from_ref(&addon),
            &bucket_with_title("Renamed Finds"),
        )
        .expect("rename re-emits despite an unchanged catalog model");
        assert_eq!(renamed.sections[0].title, "Renamed Finds – Movie");

        assert!(
            build_results_sync(
                &search,
                std::slice::from_ref(&addon),
                &bucket_with_title("Renamed Finds"),
            )
            .is_none(),
            "identical projection is deduplicated"
        );

        // Declaring `skip` on the same catalog advertises paging for
        // its non-empty page.
        let mut skippable = addon.clone();
        skippable.manifest.catalogs[0].extra = ManifestExtra::Full {
            props: vec![ExtraProp {
                name: "skip".to_owned(),
                is_required: false,
                options: vec![],
                options_limit: OptionsLimit::default(),
            }],
        };
        invalidate_results_sync();
        let paged = build_results_sync(
            &search,
            std::slice::from_ref(&skippable),
            &bucket_with_title("Renamed Finds"),
        )
        .expect("skip declaration re-emits the projection");
        assert!(
            paged.sections[0].has_next_page,
            "a skip-declaring catalog with a non-empty page may page"
        );

        // Losing the skip declaration alone (same URL/id/type/name,
        // same loaded items) must also re-emit: the fingerprint
        // covers manifest skip capability, not just catalog identity.
        let unpaged = build_results_sync(
            &search,
            std::slice::from_ref(&addon),
            &bucket_with_title("Renamed Finds"),
        )
        .expect("skip removal re-emits despite unchanged catalog items");
        assert!(!unpaged.sections[0].has_next_page);
    }

    #[test]
    fn stale_search_generation_is_rejected_after_query_edit() {
        let ui_state = AppUiState::new();
        ui_state.set_local_search_query("new query".to_owned(), 4);
        assert!(ui_state.is_local_search_current("new query", 4));

        ui_state.set_local_search_query("newer query".to_owned(), 5);
        assert!(!ui_state.is_local_search_current("new query", 4));
        assert!(ui_state.is_local_search_current("newer query", 5));
    }

    #[tokio::test]
    async fn stale_search_waiting_for_execution_lock_is_not_dispatched() {
        let ui_state = Arc::new(AppUiState::new());
        ui_state.set_local_search_query("first query".to_owned(), 1);
        let execution_lock = Arc::new(tokio::sync::Mutex::new(()));
        let guard = execution_lock.lock().await;

        let task = {
            let ui_state = Arc::clone(&ui_state);
            let execution_lock = Arc::clone(&execution_lock);
            tokio::spawn(async move {
                run_if_local_search_current(
                    &execution_lock,
                    &ui_state,
                    "first query",
                    1,
                    || "dispatched",
                )
                .await
            })
        };
        ui_state.set_local_search_query("second query".to_owned(), 2);
        drop(guard);

        assert_eq!(
            task.await.expect("local search task should complete"),
            None,
            "a stale query must not dispatch after waiting for the execution lock"
        );
    }

    #[test]
    fn refresh_decision_tracks_index_readiness_and_feed_failure() {
        use stremio_core::{
            models::local_search::Searchable,
            runtime::{
                EnvError, UpdateWithCtx,
                msg::{Internal, Msg},
            },
            types::{content_settings::ContentSettingsBucket, profile::Profile},
        };

        use crate::app_model::test_model;

        fn feed_result(
            result: Result<Vec<Searchable>, EnvError>,
        ) -> (LocalSearch, stremio_core::models::ctx::Ctx) {
            let mut local_search = LocalSearch::default();
            let model = test_model(Profile::default(), ContentSettingsBucket::default());
            let url = url::Url::parse("https://example.com/feed.json").expect("valid feed url");
            let _effects = <LocalSearch as UpdateWithCtx<DesktopEnv>>::update(
                &mut local_search,
                &Msg::Internal(Internal::LoadLocalSearchResult(url, result)),
                &model.ctx,
            );
            (local_search, model.ctx)
        }

        // Nothing loaded yet, and a load still in flight: no refresh.
        let mut pending = LocalSearch::default();
        assert_eq!(
            local_search_refresh(&pending, LocalSearchRefreshState::default()),
            LocalSearchRefresh::None
        );
        pending.latest_records = Some(Loadable::Loading);
        assert_eq!(
            local_search_refresh(&pending, LocalSearchRefreshState::default()),
            LocalSearchRefresh::None,
            "a query typed during the first load waits for readiness, not a retry"
        );

        // The feed lands and the index becomes usable: a query typed
        // before readiness must re-run exactly on the transition.
        let searchable = Searchable {
            id: "tt1160419".to_owned(),
            name: "Dune".to_owned(),
            r#type: "movie".to_owned(),
            poster: None,
            imdb_rating: None,
            popularity: None,
            release_info: None,
        };
        let (ready, _ctx) = feed_result(Ok(vec![searchable]));
        assert!(
            ready.searcher.is_some(),
            "upstream must build the index from a successful feed load"
        );
        assert_eq!(
            local_search_refresh(&ready, LocalSearchRefreshState::default()),
            LocalSearchRefresh::RunCurrentQuery
        );
        assert_eq!(
            local_search_refresh(
                &ready,
                LocalSearchRefreshState {
                    index_was_ready: true,
                    ..LocalSearchRefreshState::default()
                },
            ),
            LocalSearchRefresh::None,
            "later model changes must not re-run the query again"
        );

        // The feed fails before anything is indexed: one reload retry,
        // then silence.
        let (failed, _ctx) = feed_result(Err(EnvError::Fetch("offline".to_owned())));
        assert!(failed.searcher.is_none());
        assert_eq!(
            local_search_refresh(&failed, LocalSearchRefreshState::default()),
            LocalSearchRefresh::RetryFeedLoad
        );
        assert_eq!(
            local_search_refresh(
                &failed,
                LocalSearchRefreshState {
                    retry_done: true,
                    ..LocalSearchRefreshState::default()
                },
            ),
            LocalSearchRefresh::None
        );
    }

    #[test]
    fn recent_searches_are_newest_first_capped_and_blank_free() {
        use stremio_core::types::search_history::SearchHistoryBucket;

        let at = |seconds: i64| {
            chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                .expect("valid timestamp")
                .with_timezone(&chrono::Utc)
                + chrono::Duration::seconds(seconds)
        };
        let mut history = SearchHistoryBucket::new(None);
        history.items.insert("older".to_owned(), at(0));
        history.items.insert("newest".to_owned(), at(30));
        history.items.insert("middle".to_owned(), at(10));
        // Same instant: alphabetical order breaks the tie.
        history.items.insert("zeta".to_owned(), at(30));
        history.items.insert("alpha".to_owned(), at(30));
        history.items.insert("   ".to_owned(), at(99));
        history.items.insert(String::new(), at(100));

        let recents = build_recent_searches(&history);
        let queries: Vec<&str> = recents.iter().map(|entry| entry.query.as_str()).collect();
        assert_eq!(queries, vec!["alpha", "newest", "zeta", "middle", "older"]);

        // The cap keeps the newest entries only.
        let total = i64::try_from(RECENT_SEARCH_LIMIT).expect("limit fits i64") + 3;
        let mut many = SearchHistoryBucket::new(None);
        for index in 0..total {
            many.items.insert(format!("query-{index}"), at(index));
        }
        let recents = build_recent_searches(&many);
        assert_eq!(recents.len(), RECENT_SEARCH_LIMIT);
        assert_eq!(
            recents.first().expect("newest kept").query,
            format!("query-{}", total - 1)
        );
    }

    #[test]
    fn local_search_keeps_same_name_titles_and_drops_duplicate_ids() {
        use stremio_core::models::local_search::Searchable;

        let searchable = |id: &str, name: &str, r#type: &str| Searchable {
            id: id.to_owned(),
            name: name.to_owned(),
            r#type: r#type.to_owned(),
            poster: None,
            imdb_rating: None,
            popularity: None,
            release_info: None,
        };
        let local_search = LocalSearch {
            search_results: vec![
                searchable("tt1160419", "Dune", "movie"),
                searchable("tt15239678", "Dune", "movie"),
                // Exact duplicate identity (feed duplication).
                searchable("tt1160419", "Dune", "movie"),
                // Same id, different type: a distinct suggestion.
                searchable("tt1160419", "Dune", "series"),
                // Nameless records never reach the upstream index.
                searchable("tt0000000", "", "movie"),
            ],
            ..Default::default()
        };

        let suggestions = build_local_search_sync(&local_search, "dune-remakes", 4_242)
            .expect("first projection for this query emits");
        let projected: Vec<(&str, &str)> = suggestions
            .iter()
            .map(|suggestion| (suggestion.id.as_str(), suggestion.media_type.as_str()))
            .collect();
        assert_eq!(
            projected,
            [
                ("tt1160419", "movie"),
                ("tt15239678", "movie"),
                ("tt1160419", "series"),
            ],
            "same-name titles survive; duplicate (id, type) and empty-name rows drop"
        );
    }
}
