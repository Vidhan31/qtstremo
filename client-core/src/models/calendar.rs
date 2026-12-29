use std::sync::{Arc, Mutex, OnceLock};

use core_env::DesktopEnv;
use stremio_core::{
    models::calendar::{Calendar, YearMonthDate},
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionLoad},
    },
    types::{addon::Descriptor, library::LibraryBucket},
};

use crate::{
    app_model::{AppModel, AppModelField},
    models::{Fingerprint, SyncFingerprint, sync_fingerprint_changed},
    navigation::NavigationController,
    ui::{
        CalendarCellView, CalendarMediaItemView, CalendarRowView, CalendarSyncView, UiEvent,
        UiHandle,
    },
};

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

static LAST_SYNC_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();
static LAST_SOURCE_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();

/// Calendar projections dedupe through the process-wide fingerprints
/// above, so tests touching them must hold this lock for their whole
/// sequence.
#[cfg(test)]
static CALENDAR_SYNC_TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn clear_sync_state() {
    *LAST_SYNC_STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    *LAST_SOURCE_STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

fn month_name(month: u32) -> &'static str {
    month
        .checked_sub(1)
        .and_then(|index| usize::try_from(index).ok())
        .and_then(|index| MONTH_NAMES.get(index))
        .copied()
        .unwrap_or("")
}

fn dispatch_calendar(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    selected: Option<YearMonthDate>,
) -> bool {
    let Some((source, current_selection)) = runtime.model().ok().map(|model| {
        (
            source_fingerprint(&model.ctx.library, &model.ctx.profile.addons),
            model.calendar.selected.clone(),
        )
    }) else {
        return false;
    };
    let source_changed = {
        let cache = LAST_SOURCE_STATE.get_or_init(|| Mutex::new(None));
        let mut previous = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = previous.as_ref().is_none_or(|previous| previous != &source);
        *previous = Some(source);
        changed
    };
    let selection_changed = selected
        .as_ref()
        .is_some_and(|selected| current_selection.as_ref() != Some(selected));
    if current_selection.is_some() && !source_changed && !selection_changed {
        return false;
    }

    if source_changed {
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Calendar),
            action: Action::Unload,
        });
    }
    // Every caller returning `true` here emits `CalendarLoading(true)`.
    // Clear the projection dedupe key so the subsequent `build_sync` still
    // emits `CalendarSynced` (clearing loading) even when the refreshed
    // calendar matches the previously synced fingerprint.
    crate::models::clear_sync_fingerprint(&LAST_SYNC_STATE);
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::Calendar),
        action: Action::Load(ActionLoad::Calendar(selected)),
    });
    true
}

pub fn ensure_loaded(runtime: &Arc<Runtime<DesktopEnv, AppModel>>) -> bool {
    let selected = runtime
        .model()
        .ok()
        .and_then(|model| model.calendar.selected.clone());
    dispatch_calendar(runtime, selected)
}

#[derive(Clone)]
pub struct CalendarController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
}

impl_opaque_debug!(CalendarController);

impl CalendarController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
    ) -> Self {
        Self {
            runtime,
            navigation,
            ui,
        }
    }

    pub fn previous(&self) {
        // `selectable.prev` always exists (zero-valued before the
        // first load); navigating from that default would load a
        // nonsense month. Only a loaded calendar has neighbours.
        let selected = self.runtime.model().ok().and_then(|model| {
            model
                .calendar
                .selected
                .as_ref()
                .map(|_| model.calendar.selectable.prev.clone())
        });
        if let Some(selected) = selected {
            self.ui.emit(UiEvent::CalendarLoading(true));
            if !dispatch_calendar(&self.runtime, Some(selected)) {
                self.ui.emit(UiEvent::CalendarLoading(false));
            }
        }
    }

    pub fn next(&self) {
        let selected = self.runtime.model().ok().and_then(|model| {
            model
                .calendar
                .selected
                .as_ref()
                .map(|_| model.calendar.selectable.next.clone())
        });
        if let Some(selected) = selected {
            self.ui.emit(UiEvent::CalendarLoading(true));
            if !dispatch_calendar(&self.runtime, Some(selected)) {
                self.ui.emit(UiEvent::CalendarLoading(false));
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
}

fn blank_cell() -> CalendarCellView {
    CalendarCellView {
        blank: true,
        day: 0,
        today: false,
        items: Vec::new(),
    }
}

fn items_for_day(
    calendar: &Calendar,
    year: i32,
    month: u32,
    day_number: u32,
) -> Vec<CalendarMediaItemView> {
    calendar
        .items
        .iter()
        .find(|day| day.date.year == year && day.date.month == month && day.date.day == day_number)
        .map(|day| {
            day.items
                .iter()
                .map(|content| {
                    let (season, episode) =
                        content.video.series_info.as_ref().map_or((-1, -1), |info| {
                            (
                                i32::try_from(info.season).unwrap_or(-1),
                                i32::try_from(info.episode).unwrap_or(-1),
                            )
                        });
                    CalendarMediaItemView {
                        meta_id: content.meta_item.preview.id.clone(),
                        media_type: content.meta_item.preview.r#type.clone(),
                        video_id: content.video.id.clone(),
                        title: content.meta_item.preview.name.clone(),
                        episode_title: content.video.title.clone(),
                        season,
                        episode,
                        poster_url: content
                            .meta_item
                            .preview
                            .poster
                            .as_ref()
                            .map(url::Url::to_string)
                            .unwrap_or_default(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tracing::instrument(skip_all)]
pub fn build_sync(calendar: &Calendar) -> Option<CalendarSyncView> {
    if !sync_fingerprint_changed(&LAST_SYNC_STATE, state_fingerprint(calendar)) {
        return None;
    }

    let Some(selected) = calendar.selected.as_ref() else {
        return Some(CalendarSyncView {
            selected_year: 0,
            selected_month: String::new(),
            previous_month: String::new(),
            next_month: String::new(),
            rows: Vec::new(),
        });
    };

    // Upstream weekdays are 0..=6 and `days` is the selected month's
    // length; clamp defensively so a malformed month-info cannot
    // allocate an unbounded grid.
    let offset = usize::try_from(calendar.month_info.first_weekday)
        .unwrap_or_default()
        .min(6);
    let day_count = usize::try_from(calendar.month_info.days).unwrap_or_default();
    if day_count == 0 {
        return Some(CalendarSyncView {
            selected_year: selected.year,
            selected_month: month_name(selected.month).to_owned(),
            previous_month: month_name(calendar.selectable.prev.month).to_owned(),
            next_month: month_name(calendar.selectable.next.month).to_owned(),
            rows: Vec::new(),
        });
    }
    let cell_count = (offset + day_count).div_ceil(7) * 7;
    let mut cells = Vec::with_capacity(cell_count);

    cells.resize_with(offset, blank_cell);

    // Place each day by its actual date, not by iteration order:
    // upstream emits one entry per day of the selected month, but a
    // sparse/truncated items list must not shift mid-month releases
    // into the first cells, and entries outside the selected month
    // must never appear.
    for day_number in 1..=day_count {
        let day_number_u32 = u32::try_from(day_number).unwrap_or_default();
        cells.push(CalendarCellView {
            blank: false,
            day: i32::try_from(day_number).unwrap_or_default(),
            today: calendar.month_info.today == Some(day_number_u32),
            items: items_for_day(calendar, selected.year, selected.month, day_number_u32),
        });
    }

    cells.resize_with(cell_count, blank_cell);

    let rows = cells
        .chunks(7)
        .map(|chunk| CalendarRowView {
            cells: chunk.to_vec(),
        })
        .collect();

    Some(CalendarSyncView {
        selected_year: selected.year,
        selected_month: month_name(selected.month).to_owned(),
        previous_month: month_name(calendar.selectable.prev.month).to_owned(),
        next_month: month_name(calendar.selectable.next.month).to_owned(),
        rows,
    })
}

pub fn state_fingerprint(calendar: &Calendar) -> SyncFingerprint {
    let mut fingerprint = Fingerprint::new();
    if let Some(selected) = &calendar.selected {
        fingerprint.bool(true);
        fingerprint.i64(i64::from(selected.year));
        fingerprint.u64(u64::from(selected.month));
    } else {
        fingerprint.bool(false);
    }
    fingerprint.i64(i64::from(calendar.selectable.prev.year));
    fingerprint.u64(u64::from(calendar.selectable.prev.month));
    fingerprint.i64(i64::from(calendar.selectable.next.year));
    fingerprint.u64(u64::from(calendar.selectable.next.month));
    fingerprint.u64(u64::from(calendar.month_info.first_weekday));
    fingerprint.u64(u64::from(calendar.month_info.days));
    fingerprint.u64(u64::from(calendar.month_info.today.unwrap_or_default()));
    for day in &calendar.items {
        fingerprint.i64(i64::from(day.date.year));
        fingerprint.u64(u64::from(day.date.month));
        fingerprint.u64(u64::from(day.date.day));
        for content in &day.items {
            let preview = &content.meta_item.preview;
            fingerprint.str(&preview.id);
            fingerprint.str(&preview.r#type);
            fingerprint.str(&content.video.id);
            fingerprint.str(&preview.name);
            fingerprint.str(&content.video.title);
            if let Some(info) = &content.video.series_info {
                fingerprint.bool(true);
                fingerprint.u64(u64::from(info.season));
                fingerprint.u64(u64::from(info.episode));
            } else {
                fingerprint.bool(false);
            }
            fingerprint.optional_str(preview.poster.as_ref().map(url::Url::as_str));
        }
    }
    fingerprint.finish()
}

pub fn source_fingerprint(library: &LibraryBucket, addons: &[Descriptor]) -> SyncFingerprint {
    let mut relevant_items = library
        .items
        .values()
        .filter(|item| !item.removed && !item.temp)
        .collect::<Vec<_>>();
    relevant_items.sort_unstable_by(|left, right| {
        right
            .mtime
            .cmp(&left.mtime)
            .then_with(|| left.id.cmp(&right.id))
    });
    relevant_items.truncate(stremio_core::constants::CALENDAR_ITEMS_COUNT);
    relevant_items.sort_unstable_by(|left, right| left.id.cmp(&right.id));

    let mut fingerprint = Fingerprint::new();
    for item in relevant_items {
        fingerprint.str(&item.id);
        fingerprint.str(&item.r#type);
    }
    fingerprint.bytes(&crate::models::profile_addons_fingerprint(addons));
    for addon in addons {
        for catalog in &addon.manifest.catalogs {
            for extra in catalog.extra.iter() {
                fingerprint.str(&extra.name);
                fingerprint.bool(extra.is_required);
                for option in &extra.options {
                    fingerprint.str(option);
                }
            }
        }
    }
    fingerprint.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_cleanup_invalidates_identical_calendar_sync() {
        let _sync_guard = CALENDAR_SYNC_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let calendar_fingerprint = [1; 32];
        let source_fingerprint = [2; 32];

        clear_sync_state();
        assert!(sync_fingerprint_changed(
            &LAST_SYNC_STATE,
            calendar_fingerprint
        ));
        assert!(sync_fingerprint_changed(
            &LAST_SOURCE_STATE,
            source_fingerprint
        ));
        assert!(!sync_fingerprint_changed(
            &LAST_SYNC_STATE,
            calendar_fingerprint
        ));
        assert!(!sync_fingerprint_changed(
            &LAST_SOURCE_STATE,
            source_fingerprint
        ));

        clear_sync_state();
        assert!(sync_fingerprint_changed(
            &LAST_SYNC_STATE,
            calendar_fingerprint
        ));
        assert!(sync_fingerprint_changed(
            &LAST_SOURCE_STATE,
            source_fingerprint
        ));
    }

    #[test]
    fn sparse_and_foreign_calendar_items_land_on_their_actual_day() {
        use stremio_core::models::calendar::{ContentItem, FullDate, Item, MonthInfo, Selectable};

        let _sync_guard = CALENDAR_SYNC_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_sync_state();

        let content = |meta_id: &str, video_id: &str| ContentItem {
            meta_item: serde_json::from_value(serde_json::json!({
                "id": meta_id, "type": "series", "name": "Show", "videos": []
            }))
            .expect("meta fixture"),
            video: serde_json::from_value(serde_json::json!({
                "id": video_id, "title": "Episode Title", "season": 2, "episode": 5
            }))
            .expect("video fixture"),
        };

        let mut calendar = Calendar {
            selected: Some(YearMonthDate {
                month: 6,
                year: 2024,
            }),
            selectable: Selectable {
                prev: YearMonthDate {
                    month: 5,
                    year: 2024,
                },
                next: YearMonthDate {
                    month: 7,
                    year: 2024,
                },
            },
            month_info: MonthInfo {
                today: Some(15),
                days: 30,
                first_weekday: 3,
            },
            // Sparse: only the releases, no filler days. One is from
            // the previous month and must never render in June.
            items: vec![
                Item {
                    date: FullDate::new(2024, 6, 15),
                    items: vec![content("tt1", "ep15")],
                },
                Item {
                    date: FullDate::new(2024, 5, 2),
                    items: vec![content("tt1", "epForeign")],
                },
            ],
            ..Default::default()
        };

        let view = build_sync(&calendar).expect("calendar projection emits");
        assert_eq!(view.selected_month, "June");
        assert_eq!(view.previous_month, "May");
        assert_eq!(view.next_month, "July");
        let cells: Vec<_> = view.rows.iter().flat_map(|row| row.cells.iter()).collect();
        let day_numbers: Vec<i32> = cells
            .iter()
            .filter(|cell| !cell.blank)
            .map(|cell| cell.day)
            .collect();
        assert_eq!(
            day_numbers,
            (1..=30).collect::<Vec<_>>(),
            "every June day renders in its own cell, in order"
        );
        let day15 = cells
            .iter()
            .find(|cell| !cell.blank && cell.day == 15)
            .expect("day 15 cell");
        assert!(day15.today, "day 15 is today");
        assert_eq!(day15.items.len(), 1);
        assert_eq!(day15.items[0].video_id, "ep15");
        assert_eq!(day15.items[0].episode_title, "Episode Title");
        assert_eq!(day15.items[0].season, 2);
        assert_eq!(day15.items[0].episode, 5);
        assert!(
            cells
                .iter()
                .flat_map(|cell| cell.items.iter())
                .all(|item| item.video_id != "epForeign"),
            "previous-month release does not leak into June"
        );

        // A zero-length month-info (unloaded calendar) projects an
        // empty grid instead of shifting/panicking.
        clear_sync_state();
        calendar.month_info.days = 0;
        let view = build_sync(&calendar).expect("empty month-info still projects");
        assert!(view.rows.is_empty());
    }

    #[test]
    fn dispatching_reload_invalidates_sync_dedupe_for_identical_calendar_state() {
        use stremio_core::{
            models::{
                catalog_with_filters::CatalogWithFilters, catalogs_with_extra::CatalogsWithExtra,
                continue_watching_preview::ContinueWatchingPreview, ctx::Ctx,
                data_export::DataExport, library_with_filters::LibraryWithFilters, link::Link,
                local_search::LocalSearch, meta_details::MetaDetails, player::Player,
                profiles_manager::ProfilesManager, streaming_server::StreamingServer,
            },
            types::{
                content_settings::ContentSettingsBucket, events::DismissedEventsBucket,
                notifications::NotificationsBucket, profile::Profile,
                search_history::SearchHistoryBucket, server_urls::ServerUrlsBucket,
                stream_presets::StreamPresetsBucket, streams::StreamsBucket,
            },
        };

        let _sync_guard = CALENDAR_SYNC_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_sync_state();

        let mut profile = Profile::default();
        profile.addons.clear();
        let uid = profile.uid();
        let (streaming_server, _) = StreamingServer::new::<DesktopEnv>(&profile);
        let model = AppModel {
            ctx: Ctx::new(
                profile,
                LibraryBucket::new(uid.clone(), vec![]),
                StreamsBucket::new(uid.clone()),
                ContentSettingsBucket::new(uid.clone()),
                StreamPresetsBucket::new(uid.clone()),
                ServerUrlsBucket::new::<DesktopEnv>(uid.clone()),
                NotificationsBucket::new::<DesktopEnv>(uid.clone(), vec![]),
                SearchHistoryBucket::new(uid.clone()),
                DismissedEventsBucket::new(uid),
            ),
            auth_link: Link::default(),
            data_export: DataExport::default(),
            continue_watching_preview: ContinueWatchingPreview::default(),
            board: CatalogsWithExtra::default(),
            board_catalogs: stremio_core::models::board_catalogs::BoardCatalogs::default(),
            discover: CatalogWithFilters::default(),
            library: LibraryWithFilters::default(),
            continue_watching: LibraryWithFilters::default(),
            search: CatalogsWithExtra::default(),
            local_search: LocalSearch::default(),
            calendar: Calendar::default(),
            meta_details: MetaDetails::default(),
            player: Player::default(),
            remote_addons: CatalogWithFilters::default(),
            addon_details: stremio_core::models::addon_details::AddonDetails::default(),
            streaming_server,
            downloads: stremio_core::models::downloads::Downloads::default(),
            profiles_manager: ProfilesManager::default(),
        };
        let (runtime, _rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 8);
        let runtime = Arc::new(runtime);

        let snapshot = runtime.model().expect("model lock").calendar.clone();
        assert!(build_sync(&snapshot).is_some(), "initial sync emits");
        assert!(
            build_sync(&snapshot).is_none(),
            "unchanged snapshot is deduped before reload"
        );

        assert!(
            ensure_loaded(&runtime),
            "first source check dispatches calendar load"
        );
        assert!(
            build_sync(&snapshot).is_some(),
            "re-sync emits after reload dispatch even when calendar state matches"
        );
    }
}
