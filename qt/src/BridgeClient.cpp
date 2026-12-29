#include "BridgeClient.h"

#include "BridgeCallbacks.h"
#include "StremioImageProvider.h"
#include "ThemeHelper.h"
#include "qt_bridge_cxx/lib.h"

#include <QByteArray>
#include <QClipboard>
#include <QCoreApplication>
#include <QDebug>
#include <QGuiApplication>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QMutex>
#include <QMutexLocker>
#include <QThread>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <tuple>
#include <unordered_map>
#include <utility>

namespace stremio::qt {

namespace {

Q_LOGGING_CATEGORY(lcBridge, "stremio.bridge")

struct CallbackGate {
    explicit CallbackGate(BridgeClient* target)
        : receiver(target) { }

    QMutex receiverMutex;
    BridgeClient* receiver = nullptr;
    std::atomic<bool> alive {true};
    QMutex imageProviderMutex;
    StremioImageProvider* imageProvider = nullptr;
};

std::atomic<std::size_t> nextCallbackToken {1};
QMutex callbackGatesMutex;
std::unordered_map<std::size_t, std::weak_ptr<CallbackGate>> callbackGates;

std::size_t registerCallbackGate(const std::shared_ptr<CallbackGate>& gate) {
    const std::size_t token = nextCallbackToken.fetch_add(1, std::memory_order_relaxed);
    const QMutexLocker lock(&callbackGatesMutex);
    callbackGates.insert_or_assign(token, gate);
    return token;
}

void unregisterCallbackGate(std::size_t token) {
    const QMutexLocker lock(&callbackGatesMutex);
    callbackGates.erase(token);
}

QString toQString(rust::Str value) {
    return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}

QString toQString(const rust::String& value) {
    return QString::fromUtf8(value.data(), static_cast<qsizetype>(value.size()));
}

QStringList toStringList(const rust::Vec<rust::String>& items) {
    QStringList out;
    out.reserve(static_cast<qsizetype>(items.size()));
    for (const auto& item : items) {
        out.append(toQString(item));
    }
    return out;
}

QStringList toStringList(rust::Slice<const rust::String> items) {
    QStringList out;
    out.reserve(static_cast<qsizetype>(items.size()));
    for (const auto& item : items) {
        out.append(toQString(item));
    }
    return out;
}

QVector<MediaCardEntry> convertMediaCards(const rust::Vec<stremio::bridge::MediaCardData>& cards) {
    QVector<MediaCardEntry> out;
    out.reserve(static_cast<qsizetype>(cards.size()));
    for (const auto& card : cards) {
        out.append(MediaCardEntry {
            .mediaId = toQString(card.id),
            .mediaType = toQString(card.media_type),
            .videoId = toQString(card.video_id),
            .title = toQString(card.title),
            .posterUrl = toQString(card.poster_url),
            .description = toQString(card.description),
            .showCheckmark = card.show_checkmark,
            .showProgress = card.show_progress,
            .progressValue = card.progress_value,
            .newVideos = card.new_videos,
            .canPlay = card.can_play,
            .isOfflineAvailable = card.is_offline_available,
        });
    }
    return out;
}

QVector<BoardSectionEntry> convertBoardSections(const rust::Vec<stremio::bridge::BoardSectionData>& sections) {
    QVector<BoardSectionEntry> out;
    out.reserve(static_cast<qsizetype>(sections.size()));
    for (const auto& sec : sections) {
        out.append(BoardSectionEntry {
            .title = toQString(sec.title),
            .rType = toQString(sec.r_type),
            .catalogId = toQString(sec.catalog_id),
            .addonBase = toQString(sec.addon_base),
            .catalogIndex = sec.catalog_index,
            .loading = sec.loading,
            .errorMessage = toQString(sec.error_message),
            .items = convertMediaCards(sec.items),
            .isContinueWatching = sec.is_continue_watching,
            .posterShape = toQString(sec.poster_shape),
            .hasNextPage = sec.has_next_page,
            .loadingNextPage = sec.loading_next_page,
        });
    }
    return out;
}

AddonItemEntry convertAddonItem(const stremio::bridge::AddonItemData& item) {
    return AddonItemEntry {
        .id = toQString(item.id),
        .name = toQString(item.name),
        .version = toQString(item.version),
        .description = toQString(item.description),
        .logoUrl = toQString(item.logo_url),
        .isInstalled = item.is_installed,
        .transportUrl = toQString(item.transport_url),
        .configurationUrl = toQString(item.configuration_url),
        .typesLabel = toQString(item.types_label),
        .configurable = item.configurable,
        .configurationRequired = item.configuration_required,
        .supportsMovie = item.supports_movie,
        .supportsSeries = item.supports_series,
        .supportsAnime = item.supports_anime,
        .supportsTv = item.supports_tv,
        .adult = item.adult,
        .p2p = item.p2p,
        .official = item.official,
        .protectedAddon = item.protected_addon,
    };
}

QVector<AddonItemEntry> convertAddonItems(rust::Slice<const stremio::bridge::AddonItemData> items) {
    QVector<AddonItemEntry> out;
    out.reserve(static_cast<qsizetype>(items.size()));
    for (const auto& item : items) {
        out.append(convertAddonItem(item));
    }
    return out;
}

std::shared_ptr<CallbackGate> fromReceiverToken(std::size_t token) {
    const QMutexLocker lock(&callbackGatesMutex);
    const auto it = callbackGates.find(token);
    if (it == callbackGates.end()) {
        return {};
    }
    auto gate = it->second.lock();
    if (!gate) {
        callbackGates.erase(it);
    }
    return gate;
}

template <typename Callback> void postToReceiver(std::size_t receiverToken, Callback&& callback) {
    const auto gate = fromReceiverToken(receiverToken);
    if (!gate) {
        return;
    }

    BridgeClient* client = nullptr;
    {
        const QMutexLocker lock(&gate->receiverMutex);
        if (!gate->alive.load(std::memory_order_acquire)) {
            return;
        }
        client = gate->receiver;
        if (client == nullptr) {
            return;
        }
        const bool posted = QMetaObject::invokeMethod(
            client,
            [gate, client, fn = std::forward<Callback>(callback)]() mutable {
                if (!gate->alive.load(std::memory_order_acquire)) {
                    return;
                }
                fn(client);
            },
            Qt::QueuedConnection);
        if (!posted) {
            qCDebug(lcBridge) << "failed to post callback to BridgeClient (receiver event loop gone)";
        }
    }
}

} // namespace

struct CallbackAccess {
    static void onLoading(std::size_t receiver, bool loading) {
        postToReceiver(receiver, [loading](BridgeClient* client) { client->handleRustLoading(loading); });
    }

    static void onSessionStarted(std::size_t receiver, bool ok, const QString& error) {
        postToReceiver(receiver, [ok, error](BridgeClient* client) { client->handleRustSessionStarted(ok, error); });
    }

    static void onQuit(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustQuit(); });
    }

    static void onShowWindow(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustShowWindow(); });
    }

    static void onErrorMessage(std::size_t receiver, const QString& message, bool isCoreError) {
        postToReceiver(receiver, [message, isCoreError](BridgeClient* client) {
            client->handleRustErrorMessage(message, isCoreError);
        });
    }

    static void onServerStatus(std::size_t receiver, const QString& url, const QString& status) {
        postToReceiver(receiver, [url, status](BridgeClient* client) { client->handleRustServerStatus(url, status); });
    }

    static void onProfileSwitchedCleanup(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustProfileSwitchedCleanup(); });
    }

    static void onSelectTab(std::size_t receiver, int tab) {
        postToReceiver(receiver, [tab](BridgeClient* client) { client->handleRustSelectTab(tab); });
    }

    static void onCloudProfiles(std::size_t receiver, const CloudProfilesState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustCloudProfilesUpdated(state); });
    }

    static void onAddonPermissions(std::size_t receiver, bool addonsLocked, bool canManageAddons) {
        postToReceiver(receiver, [addonsLocked, canManageAddons](BridgeClient* client) {
            client->handleRustAddonPermissionsUpdated(addonsLocked, canManageAddons);
        });
    }

    static void onProfilePickerState(std::size_t receiver, bool open, bool locked, const QString& error) {
        postToReceiver(receiver, [open, locked, error](BridgeClient* client) {
            client->handleRustProfilePickerState(open, locked, error);
        });
    }

    static void onProfileManagerMessage(std::size_t receiver, const QString& message) {
        postToReceiver(receiver, [message](BridgeClient* client) { client->handleRustProfileManagerMessage(message); });
    }

    static void onProfileManagerCompleted(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustProfileManagerCompleted(); });
    }

    static void onAccountImported(std::size_t receiver, std::uint64_t libraryItemsImported,
                                  std::uint64_t addonsImported, std::uint64_t libraryItemsSkipped,
                                  std::uint64_t addonsSkipped) {
        postToReceiver(receiver, [libraryItemsImported, addonsImported, libraryItemsSkipped,
                                  addonsSkipped](BridgeClient* client) {
            client->handleRustAccountImported(libraryItemsImported, addonsImported, libraryItemsSkipped, addonsSkipped);
        });
    }

    static void onAuthUpdated(std::size_t receiver, const AuthState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustAuthUpdated(state); });
    }

    static void onAuthLoading(std::size_t receiver, bool loading) {
        postToReceiver(receiver, [loading](BridgeClient* client) { client->handleRustAuthLoading(loading); });
    }

    static void onAuthError(std::size_t receiver, const QString& error) {
        postToReceiver(receiver, [error](BridgeClient* client) { client->handleRustAuthError(error); });
    }

    static void onGuestLogin(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustGuestLogin(); });
    }

    static void onLoggedOut(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustLoggedOut(); });
    }

    static void onDataExportSynced(std::size_t receiver, bool loading, int state, const QString& detail) {
        postToReceiver(receiver, [loading, state, detail](BridgeClient* client) {
            client->handleRustDataExportSynced(loading, state, detail);
        });
    }

    static void onNavigationChanged(std::size_t receiver, const NavigationSnapshotState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustNavigationChanged(state); });
    }

    static void onBoardSynced(std::size_t receiver, const BoardSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustBoardSynced(state); });
    }

    static void onDiscoverSynced(std::size_t receiver, const DiscoverSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustDiscoverSynced(state); });
    }

    static void onDiscoverHasNextPage(std::size_t receiver, bool hasNextPage) {
        postToReceiver(receiver,
                       [hasNextPage](BridgeClient* client) { client->handleRustDiscoverHasNextPage(hasNextPage); });
    }

    static void onDiscoverResetScroll(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustDiscoverResetScroll(); });
    }

    static void onLibrarySynced(std::size_t receiver, const LibrarySyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustLibrarySynced(state); });
    }

    static void onLibraryMeta(std::size_t receiver, bool hasNextPage, bool authenticated) {
        postToReceiver(receiver, [hasNextPage, authenticated](BridgeClient* client) {
            client->handleRustLibraryMeta(hasNextPage, authenticated);
        });
    }

    static void onLibraryContinueWatchingMode(std::size_t receiver, bool enabled) {
        postToReceiver(receiver,
                       [enabled](BridgeClient* client) { client->handleRustLibraryContinueWatchingMode(enabled); });
    }

    static void onLibraryResetScroll(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustLibraryResetScroll(); });
    }

    static void onSelectLibraryContinueWatching(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustSelectLibraryContinueWatching(); });
    }

    static void onCalendarLoading(std::size_t receiver, bool loading) {
        postToReceiver(receiver, [loading](BridgeClient* client) { client->handleRustCalendarLoading(loading); });
    }

    static void onCalendarSynced(std::size_t receiver, const CalendarSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustCalendarSynced(state); });
    }

    static void onDetailsLoading(std::size_t receiver, bool loading) {
        postToReceiver(receiver, [loading](BridgeClient* client) { client->handleRustDetailsLoading(loading); });
    }

    static void onDetailsSynced(std::size_t receiver, const DetailsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustDetailsSynced(state); });
    }

    static void onDetailsUserRating(std::size_t receiver, const DetailsUserRatingState& rating) {
        postToReceiver(receiver, [rating](BridgeClient* client) { client->handleRustDetailsUserRating(rating); });
    }

    static void onDetailsLibraryFlags(std::size_t receiver, bool isInLibrary, bool isWatched,
                                      bool notificationsEnabled) {
        postToReceiver(receiver, [isInLibrary, isWatched, notificationsEnabled](BridgeClient* client) {
            client->handleRustDetailsLibraryFlags(isInLibrary, isWatched, notificationsEnabled);
        });
    }

    static void onDetailsActiveSeason(std::size_t receiver, int season) {
        postToReceiver(receiver, [season](BridgeClient* client) { client->handleRustDetailsActiveSeason(season); });
    }

    static void onDetailsTrailerId(std::size_t receiver, const QString& id) {
        postToReceiver(receiver, [id](BridgeClient* client) { client->handleRustDetailsTrailerId(id); });
    }

    static void onStreamsSynced(std::size_t receiver, const QVector<StreamEntry>& streams,
                                const QStringList& providers) {
        postToReceiver(receiver, [streams, providers](BridgeClient* client) {
            client->handleRustStreamsSynced(streams, providers);
        });
    }

    static void onDetailsStreamLoadingCount(std::size_t receiver, int count) {
        postToReceiver(receiver, [count](BridgeClient* client) { client->handleRustDetailsStreamLoadingCount(count); });
    }

    static void onRankingSettings(std::size_t receiver, const QString& mode, bool showFiltered) {
        postToReceiver(receiver, [mode, showFiltered](BridgeClient* client) {
            client->handleRustRankingSettings(mode, showFiltered);
        });
    }

    static void onPlayerOpening(std::size_t receiver, const PlayerOpeningEntry& data) {
        postToReceiver(receiver, [data](BridgeClient* client) { client->handleRustPlayerOpening(data); });
    }

    static void onPlayerLoadMedia(std::size_t receiver, const PlayerLoadMediaEntry& data) {
        postToReceiver(receiver, [data](BridgeClient* client) { client->handleRustPlayerLoadMedia(data); });
    }

    static void onPlayerSubtitlesUpdated(std::size_t receiver, const QVector<PlayerSubtitleEntry>& subtitles) {
        postToReceiver(receiver,
                       [subtitles](BridgeClient* client) { client->handleRustPlayerSubtitlesUpdated(subtitles); });
    }

    static void onPlayerSubtitleStyleSynced(std::size_t receiver, const PlayerSubtitleStyleEntry& data) {
        postToReceiver(receiver, [data](BridgeClient* client) { client->handleRustPlayerSubtitleStyleSynced(data); });
    }

    static void onPlayerEpisodeSummaryUpdated(std::size_t receiver, const PlayerEpisodeSummaryEntry& data) {
        postToReceiver(receiver, [data](BridgeClient* client) { client->handleRustPlayerEpisodeSummaryUpdated(data); });
    }

    static void onPlayerSkipSegment(std::size_t receiver, bool visible, const QString& label) {
        postToReceiver(receiver,
                       [visible, label](BridgeClient* client) { client->handleRustPlayerSkipSegment(visible, label); });
    }

    static void onPlayerSkipSegmentsUpdated(std::size_t receiver, const QVector<PlayerSkipSegmentEntry>& segments) {
        postToReceiver(receiver,
                       [segments](BridgeClient* client) { client->handleRustPlayerSkipSegmentsUpdated(segments); });
    }

    static void onPlayerSleepTimerLabel(std::size_t receiver, const QString& label) {
        postToReceiver(receiver, [label](BridgeClient* client) { client->handleRustPlayerSleepTimerLabel(label); });
    }

    static void onPlayerMediaCommand(std::size_t receiver, const QString& command, double value) {
        postToReceiver(
            receiver, [command, value](BridgeClient* client) { client->handleRustPlayerMediaCommand(command, value); });
    }

    static void onPlayerError(std::size_t receiver, const QString& message) {
        postToReceiver(receiver, [message](BridgeClient* client) { client->handleRustPlayerError(message); });
    }

    static void onPlayerCloseRequested(std::size_t receiver, bool clearDetailsStreamView) {
        postToReceiver(receiver, [clearDetailsStreamView](BridgeClient* client) {
            client->handleRustPlayerCloseRequested(clearDetailsStreamView);
        });
    }

    static void onPlayerEpisodeFallbackToDetails(std::size_t receiver, int episodeIdx, bool clearEpisodeSelector) {
        postToReceiver(receiver, [episodeIdx, clearEpisodeSelector](BridgeClient* client) {
            client->handleRustPlayerEpisodeFallbackToDetails(episodeIdx, clearEpisodeSelector);
        });
    }

    static void onStreamingStatsUpdated(std::size_t receiver, bool available, const QString& downloadSpeed,
                                        const QString& uploadSpeed, int peerCount, double streamProgress) {
        postToReceiver(receiver, [available, downloadSpeed, uploadSpeed, peerCount,
                                  streamProgress](BridgeClient* client) {
            client->handleRustStreamingStatsUpdated(available, downloadSpeed, uploadSpeed, peerCount, streamProgress);
        });
    }

    static void onSearchLocalSynced(std::size_t receiver, const QVector<SearchSuggestionEntry>& suggestions) {
        postToReceiver(receiver,
                       [suggestions](BridgeClient* client) { client->handleRustSearchLocalSynced(suggestions); });
    }

    static void onSearchSubmitted(std::size_t receiver, const QString& query) {
        postToReceiver(receiver, [query](BridgeClient* client) { client->handleRustSearchSubmitted(query); });
    }

    static void onSearchResultsSynced(std::size_t receiver, const SearchResultsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustSearchResultsSynced(state); });
    }

    static void onSearchHistorySynced(std::size_t receiver, const QStringList& queries) {
        postToReceiver(receiver, [queries](BridgeClient* client) { client->handleRustSearchHistorySynced(queries); });
    }

    static void onContentSettingsSynced(std::size_t receiver, const ContentSettingsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustContentSettingsSynced(state); });
    }

    static void onContentSettingsSyncError(std::size_t receiver, const QString& message) {
        postToReceiver(receiver,
                       [message](BridgeClient* client) { client->handleRustContentSettingsSyncError(message); });
    }

    static void onSettingsSynced(std::size_t receiver, const SettingsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustSettingsSynced(state); });
    }

    static void onBoardCatalogsSynced(std::size_t receiver, const BoardCatalogsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustBoardCatalogsSynced(state); });
    }

    static void onSettingsBootstrapped(std::size_t receiver, const SettingsBootstrapState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustSettingsBootstrapped(state); });
    }

    static void onStreamingServerConfigUpdated(std::size_t receiver, const StreamingServerConfigState& state) {
        postToReceiver(receiver,
                       [state](BridgeClient* client) { client->handleRustStreamingServerConfigUpdated(state); });
    }

    static void onTidbSettingsUpdated(std::size_t receiver, const TidbSettingsState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustTidbSettingsUpdated(state); });
    }

    static void onVideoEngineSettingsUpdated(std::size_t receiver, const VideoEngineSettingsState& state) {
        postToReceiver(receiver,
                       [state](BridgeClient* client) { client->handleRustVideoEngineSettingsUpdated(state); });
    }

    static void onTorrentCacheSize(std::size_t receiver, const QString& cacheSize) {
        postToReceiver(receiver, [cacheSize](BridgeClient* client) { client->handleRustTorrentCacheSize(cacheSize); });
    }

    static void onStreamingLogsText(std::size_t receiver, const QString& logsText) {
        postToReceiver(receiver, [logsText](BridgeClient* client) { client->handleRustStreamingLogsText(logsText); });
    }

    static void onAddonsSynced(std::size_t receiver, const AddonsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustAddonsSynced(state); });
    }

    static void onAddonDetailsSynced(std::size_t receiver, const AddonDetailsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustAddonDetailsSynced(state); });
    }

    static void onOpenAddonDetails(std::size_t receiver, const QString& transportUrl) {
        postToReceiver(receiver,
                       [transportUrl](BridgeClient* client) { client->handleRustOpenAddonDetails(transportUrl); });
    }

    static void onCommunityAddonsLoading(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustCommunityAddonsLoading(); });
    }

    static void onCommunityAddonsLoaded(std::size_t receiver, const QVector<AddonItemEntry>& items, bool hasNextPage,
                                        bool append, std::uint64_t revision) {
        postToReceiver(receiver, [items, hasNextPage, append, revision](BridgeClient* client) {
            client->handleRustCommunityAddonsLoaded(items, hasNextPage, append, revision);
        });
    }

    static void onCommunityAddonsUnavailable(std::size_t receiver, const QString& message, std::uint64_t revision) {
        postToReceiver(receiver, [message, revision](BridgeClient* client) {
            client->handleRustCommunityAddonsUnavailable(message, revision);
        });
    }

    static void onCommunityAdultUnlocked(std::size_t receiver) {
        postToReceiver(receiver, [](BridgeClient* client) { client->handleRustCommunityAdultUnlocked(); });
    }

    static void onDownloadsSynced(std::size_t receiver, const DownloadsSyncState& state) {
        postToReceiver(receiver, [state](BridgeClient* client) { client->handleRustDownloadsSynced(state); });
    }

    static void onDownloadProgressUpdated(std::size_t receiver, const DownloadProgressPatchEntry& patch) {
        postToReceiver(receiver, [patch](BridgeClient* client) { client->handleRustDownloadProgressUpdated(patch); });
    }

    static void onDownloadEstimateUpdated(std::size_t receiver, const DownloadEstimateEntry& estimate) {
        postToReceiver(receiver,
                       [estimate](BridgeClient* client) { client->handleRustDownloadEstimateUpdated(estimate); });
    }

    static void onDownloadToast(std::size_t receiver, const DownloadToastEntry& toast) {
        postToReceiver(receiver, [toast](BridgeClient* client) { client->handleRustDownloadToast(toast); });
    }

    static void onSearchDownloadsSynced(std::size_t receiver, const QVector<SearchDownloadEntry>& items) {
        postToReceiver(receiver, [items](BridgeClient* client) { client->handleRustSearchDownloadsSynced(items); });
    }

    static void onPlayerDownloadStateUpdated(std::size_t receiver, const QString& downloadId, const QString& status,
                                             double progress, bool canDownload, bool isLocalPlayback) {
        postToReceiver(receiver, [downloadId, status, progress, canDownload, isLocalPlayback](BridgeClient* client) {
            client->handleRustPlayerDownloadStateUpdated(downloadId, status, progress, canDownload, isLocalPlayback);
        });
    }

    static void onDownloadsActiveCountChanged(std::size_t receiver, int count) {
        postToReceiver(receiver,
                       [count](BridgeClient* client) { client->handleRustDownloadsActiveCountChanged(count); });
    }

    static void onImageFetched(std::size_t receiver, std::uint64_t requestId, bool ok, bool encoded,
                               std::uint32_t width, std::uint32_t height, const QByteArray& data,
                               const QString& error) {
        // Always dispatch through postToReceiver: handleRustImageFetched
        // then runs on the Qt GUI thread (serialised with the provider
        // lifetime), copies the provider pointer under the gate mutex,
        // releases it, and only then enqueues decode work on the pool.
        postToReceiver(receiver, [requestId, ok, encoded, width, height, data, error](BridgeClient* client) {
            client->handleRustImageFetched(requestId, ok, encoded, width, height, data, error);
        });
    }
};

struct BridgeClient::Impl {
    explicit Impl(BridgeClient* owner)
        : callbackGate(std::make_shared<CallbackGate>(owner))
        , callbackToken(registerCallbackGate(callbackGate)) { }

    ~Impl() { unregisterCallbackGate(callbackToken); }

    std::shared_ptr<CallbackGate> callbackGate;
    std::size_t callbackToken = 0;
    mutable QMutex sessionMutex;
    std::optional<rust::Box<stremio::bridge::SessionHandle>> session;

    std::optional<CloudProfilesState> lastProfiles;
    std::optional<std::tuple<bool, bool, QString>> lastPickerState;
    std::optional<AuthState> lastAuth;
    std::optional<NavigationSnapshotState> lastNav;
    std::optional<BoardSyncState> lastBoard;
    std::optional<DiscoverSyncState> lastDiscover;
    std::optional<LibrarySyncState> lastLibrary;
    std::optional<bool> lastLibraryContinueWatchingMode;
    std::optional<CalendarSyncState> lastCalendar;
    std::optional<bool> lastCalendarLoading;
    std::optional<DetailsSyncState> lastDetails;
    std::optional<DetailsUserRatingState> lastDetailsUserRating;
    std::optional<QVector<StreamEntry>> lastStreams;
    QStringList lastProviders;
    std::optional<std::pair<QString, bool>> lastRankingSettings;
    std::optional<SearchResultsSyncState> lastSearchResults;
    std::optional<QStringList> lastSearchHistory;
    std::optional<AddonsSyncState> lastAddons;
    std::optional<AddonDetailsSyncState> lastAddonDetails;
    std::optional<ContentSettingsSyncState> lastContentSettings;
    QString lastContentSettingsError;
    std::optional<SettingsSyncState> lastSettings;
    std::optional<BoardCatalogsSyncState> lastBoardCatalogs;
    std::optional<SettingsBootstrapState> lastSettingsBootstrap;
    std::optional<StreamingServerConfigState> lastStreamingServerConfig;
    std::optional<TidbSettingsState> lastTidbSettings;
    std::optional<VideoEngineSettingsState> lastVideoEngineSettings;
    std::optional<DownloadsSyncState> lastDownloads;
    std::optional<QVector<SearchDownloadEntry>> lastSearchDownloads;
    std::optional<int> lastDownloadsActiveCount;
};

BridgeClient::BridgeClient(QObject* parent)
    : QObject(parent)
    , m_impl(std::make_unique<Impl>(this))
    , m_sessionStatus(QStringLiteral("Idle")) {
    const auto info = stremio::bridge::bridge_info();
    m_bridgeVersion = toQString(info.version);
    m_rustTarget = toQString(info.target);
    m_greeting = toQString(info.greeting);
    m_lastPong = ping(QStringLiteral("Qt 6.12"));
}

BridgeClient::~BridgeClient() {
    m_sessionReady = false;
    {
        const QMutexLocker lock(&m_impl->callbackGate->receiverMutex);
        m_impl->callbackGate->alive.store(false, std::memory_order_release);
        m_impl->callbackGate->receiver = nullptr;
    }
    {
        const QMutexLocker lock(&m_impl->callbackGate->imageProviderMutex);
        m_impl->callbackGate->imageProvider = nullptr;
    }
    shutdownSession();
}

QString BridgeClient::bridgeVersion() const {
    return m_bridgeVersion;
}

QString BridgeClient::rustTarget() const {
    return m_rustTarget;
}

QString BridgeClient::greeting() const {
    return m_greeting;
}

QString BridgeClient::lastPong() const {
    return m_lastPong;
}

bool BridgeClient::loading() const {
    return m_loading;
}

bool BridgeClient::loadingUiThreadVerified() const {
    return m_loadingUiThreadVerified;
}

bool BridgeClient::sessionReady() const {
    return m_sessionReady;
}

bool BridgeClient::sessionShutDown() const {
    return m_sessionShutDown;
}

QString BridgeClient::sessionStatus() const {
    return m_sessionStatus;
}

QString BridgeClient::sessionError() const {
    return m_sessionError;
}

bool BridgeClient::sessionErrorIsDataFolderFailure() const {
    // paths::initialize() runs in qt-bridge before the logger is set up,
    // so these failures have no log record; the splash screen shows a
    // cause-specific recovery message for them instead of the raw error
    // (which contains the full local path). The qt-bridge wrapper
    // prefixes initialize() failures with "failed to initialize paths:";
    // create_directories() itself reports "failed to create <path>".
    return m_sessionError.contains(QStringLiteral("failed to initialize paths:")) ||
           m_sessionError.contains(QStringLiteral("failed to create"));
}

bool BridgeClient::sessionErrorIsStreamingServerBindFailure() const {
    // The server crate prefixes listener failures with "failed to bind
    // HTTP listener on <addr>", followed by the OS cause. The splash
    // screen turns this into recovery advice (another Stremio instance
    // — e.g. the official desktop app — holding the port) instead of
    // showing the raw error.
    return m_sessionError.contains(QStringLiteral("failed to bind HTTP listener"));
}

QString BridgeClient::globalError() const {
    return m_globalError;
}

QString BridgeClient::serverUrl() const {
    return m_serverUrl;
}

QString BridgeClient::serverStatus() const {
    return m_serverStatus;
}

QString BridgeClient::ping(const QString& message) {
    const std::string utf8 = message.toStdString();
    const rust::String reply = stremio::bridge::ping(utf8);
    m_lastPong = toQString(reply);
    emit lastPongChanged();
    return m_lastPong;
}

void BridgeClient::startSession() {
    {
        const QMutexLocker lock(&m_impl->sessionMutex);
        if (m_impl->session.has_value() || m_sessionStarting) {
            return;
        }
        // Marked before any signal is emitted below: a direct-connected
        // observer reentering startSession() from loadingChanged() or
        // sessionStateChanged() must see the start already in progress.
        m_sessionStarting = true;
        m_startCancelled = false;
    }

    m_impl->lastNav.reset();
    // Session-scoped: a replay must never hand the previous session's
    // board-catalog or downloads snapshots to a controller of the new session.
    m_impl->lastBoardCatalogs.reset();
    m_impl->lastDownloads.reset();
    m_impl->lastSearchDownloads.reset();
    m_impl->lastDownloadsActiveCount.reset();
    m_loading = true;
    m_loadingUiThreadVerified = false;
    m_sessionReady = false;
    m_sessionShutDown = false;
    m_sessionStatus = QStringLiteral("Starting AppSession...");
    m_sessionError.clear();
    // Fresh gate for this session: the previous session's gate stays
    // dead, so its still-queued callbacks (which capture that gate)
    // are rejected instead of being revived by flipping `alive` back
    // to true on a gate shared with the previous session.
    {
        const auto previousToken = m_impl->callbackToken;
        auto freshGate = std::make_shared<CallbackGate>(this);
        {
            // Preserve the registered image provider across the gate
            // replacement: it lives on BridgeClient, not on the gate
            // of the previous session.
            const QMutexLocker gateLock(&freshGate->imageProviderMutex);
            freshGate->imageProvider = m_imageProvider;
        }
        const auto freshToken = registerCallbackGate(freshGate);
        unregisterCallbackGate(previousToken);
        m_impl->callbackGate = std::move(freshGate);
        m_impl->callbackToken = freshToken;
    }
    emit loadingChanged();
    emit sessionStateChanged();

    try {
        const auto receiverToken = m_impl->callbackToken;
        auto started = stremio::bridge::start_session(receiverToken);
        std::optional<rust::Box<stremio::bridge::SessionHandle>> cancelledSession;
        bool startCancelled = false;
        {
            const QMutexLocker lock(&m_impl->sessionMutex);
            startCancelled = m_startCancelled;
            if (!startCancelled) {
                m_impl->session.emplace(std::move(started));
            } else {
                cancelledSession.emplace(std::move(started));
            }
            m_sessionStarting = false;
            m_startCancelled = false;
        }
        if (startCancelled) {
            // shutdownSession() ran reentrantly while startup was in
            // flight (before any handle existed to shut down): tear
            // down the just-started session instead of publishing it.
            m_impl->callbackGate->alive.store(false, std::memory_order_release);
            try {
                stremio::bridge::shutdown_session(std::move(*cancelledSession));
            } catch (const std::exception& error) {
                qCWarning(lcBridge) << "shutdown of cancelled-start session failed:" << error.what();
            }
            m_loading = false;
            m_sessionReady = false;
            m_sessionShutDown = true;
            m_sessionStatus = QStringLiteral("Session stopped");
            emit loadingChanged();
            emit sessionStateChanged();
            return;
        }
    } catch (const std::exception& error) {
        qCWarning(lcBridge) << "session startup failed:" << error.what();
        {
            const QMutexLocker lock(&m_impl->sessionMutex);
            m_sessionStarting = false;
            m_startCancelled = false;
        }
        m_loading = false;
        m_sessionReady = false;
        m_sessionShutDown = true;
        m_sessionStatus = QStringLiteral("Session startup failed");
        m_sessionError = QString::fromUtf8(error.what());
        emit loadingChanged();
        emit sessionStateChanged();
    }
}

void BridgeClient::shutdownSession() {
    std::optional<rust::Box<stremio::bridge::SessionHandle>> handleToShutdown;
    bool notifySessionShutDown = false;
    {
        const QMutexLocker lock(&m_impl->sessionMutex);
        if (!m_impl->session.has_value()) {
            if (m_sessionStarting) {
                // No handle exists yet; the in-flight startSession()
                // checks this flag before publishing its handle.
                m_startCancelled = true;
            }
            if (!m_sessionShutDown) {
                m_sessionReady = false;
                m_sessionShutDown = true;
                notifySessionShutDown = true;
            }
        } else {
            handleToShutdown = std::move(m_impl->session);
            m_impl->session.reset();
        }
    }

    if (notifySessionShutDown) {
        // Emit only after releasing sessionMutex: a direct-connected
        // same-thread handler may call startSession(), which locks it.
        emit sessionStateChanged();
    }
    if (!handleToShutdown.has_value()) {
        return;
    }

    m_sessionReady = false;
    m_impl->callbackGate->alive.store(false, std::memory_order_release);

    QString shutdownError;
    try {
        stremio::bridge::shutdown_session(std::move(*handleToShutdown));
    } catch (const std::exception& error) {
        qCWarning(lcBridge) << "session shutdown failed:" << error.what();
        shutdownError = QString::fromUtf8(error.what());
    }

    m_loading = false;
    m_sessionReady = false;
    m_sessionShutDown = true;
    m_sessionStatus = shutdownError.isEmpty() ? QStringLiteral("Session stopped") : QStringLiteral("Shutdown failed");
    if (!shutdownError.isEmpty()) {
        m_sessionError = std::move(shutdownError);
    }
    emit loadingChanged();
    emit sessionStateChanged();
}

void BridgeClient::clearGlobalError() {
    if (!m_globalError.isEmpty()) {
        m_globalError.clear();
        emit globalErrorChanged();
    }
}

bool BridgeClient::setLogLevel(const QString& spec) {
    try {
        const QByteArray utf8 = spec.toUtf8();
        stremio::bridge::set_log_level(rust::Str(utf8.constData(), static_cast<std::size_t>(utf8.size())));
        qCInfo(lcBridge) << "log level set to" << spec;
        return true;
    } catch (const std::exception& error) {
        qCWarning(lcBridge) << "failed to set log level:" << error.what();
        return false;
    }
}

QString BridgeClient::logLevelSpec() const {
    return toQString(stremio::bridge::log_level());
}

void BridgeClient::openExternalUrl(const QString& url) {
    const QByteArray utf8 = url.toUtf8();
    withActiveSession([&utf8](const auto& session) {
        session.open_external_url(rust::Str(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    });
}

void BridgeClient::playClipboardUrl() {
    withActiveSession([](const auto& session) { session.play_clipboard_url(); });
}

void BridgeClient::dispatchFocusSync() {
    withActiveSession([](const auto& session) { session.dispatch_focus_sync(); });
}

void BridgeClient::syncNow() {
    withActiveSession([](const auto& session) { session.sync_now(); });
}

void BridgeClient::setImageProvider(StremioImageProvider* provider) {
    // Retained on BridgeClient so startSession() can initialize each
    // fresh callback gate with it.
    m_imageProvider = provider;
    {
        const QMutexLocker lock(&m_impl->callbackGate->imageProviderMutex);
        m_impl->callbackGate->imageProvider = provider;
    }
}

bool BridgeClient::requestImageAsync(std::uint64_t requestId, const QString& url, int maxWidth, int maxHeight,
                                     bool qtSupportsWebp) {
    const QMutexLocker lock(&m_impl->sessionMutex);
    if (!m_impl->session.has_value()) {
        return false;
    }
    try {
        const auto receiverToken = m_impl->callbackToken;
        const QByteArray utf8 = url.toUtf8();
        (*m_impl->session)
            ->fetch_image(receiverToken, requestId, rust::Str(utf8.constData(), static_cast<std::size_t>(utf8.size())),
                          maxWidth > 0 ? static_cast<std::uint32_t>(maxWidth) : 0U,
                          maxHeight > 0 ? static_cast<std::uint32_t>(maxHeight) : 0U, qtSupportsWebp);
        return true;
    } catch (const std::exception&) {
        // Request id only: the URL can carry credentials in its query.
        qCWarning(lcBridge) << "image fetch rejected requestId=" << requestId;
        return false;
    }
}

void BridgeClient::cancelImageAsync(std::uint64_t requestId) {
    const QMutexLocker lock(&m_impl->sessionMutex);
    if (!m_impl->session.has_value()) {
        return;
    }
    try {
        (*m_impl->session)->cancel_image(requestId);
    } catch (const std::exception& error) {
        // Cancellation is best-effort: the provider-side cancelled set
        // already suppresses the pending decode/delivery.
        qCDebug(lcBridge) << "image cancellation failed:" << error.what();
    }
}

bool BridgeClient::withSession(const std::function<void(const stremio::bridge::SessionHandle&)>& action) const {
    const QMutexLocker lock(&m_impl->sessionMutex);
    if (!m_impl->session.has_value()) {
        return false;
    }
    try {
        action(**m_impl->session);
        return true;
    } catch (const std::exception& error) {
        const QString err = QString::fromUtf8(error.what());
        // The one funnel every controller action passes through: without
        // this line the failure existed only in a dismissible banner.
        qCWarning(lcBridge) << "session action failed:" << err;
        auto* mutableThis = const_cast<BridgeClient*>(this);
        QMetaObject::invokeMethod(
            mutableThis,
            [mutableThis, err]() {
                mutableThis->m_globalError = err;
                emit mutableThis->globalErrorChanged();
            },
            Qt::QueuedConnection);
        return false;
    }
}

bool BridgeClient::withActiveSession(const std::function<void(const stremio::bridge::SessionHandle&)>& action) const {
    if (m_forcedDispatchResultForTest) {
        return true;
    }
    if (!m_sessionReady) {
        qCDebug(lcBridge) << "dropping session action: session not ready";
        return false;
    }
    return withSession(action);
}

void BridgeClient::setForcedDispatchResultForTest(bool result) {
    m_forcedDispatchResultForTest = result;
}

std::size_t BridgeClient::callbackTokenForTest() const {
    return m_impl->callbackToken;
}

bool BridgeClient::copyTextToClipboard(const QString& text) const {
    auto* clipboard = QGuiApplication::clipboard();
    if (clipboard == nullptr || text.isEmpty()) {
        return false;
    }
    clipboard->setText(text, QClipboard::Clipboard);
    return clipboard->text(QClipboard::Clipboard) == text;
}

void BridgeClient::replayProfilesState() const {
    if (m_impl->lastProfiles.has_value()) {
        emit const_cast<BridgeClient*>(this)->cloudProfilesUpdated(*m_impl->lastProfiles);
    }
    if (m_impl->lastPickerState.has_value()) {
        emit const_cast<BridgeClient*>(this)->profilePickerStateUpdated(std::get<0>(*m_impl->lastPickerState),
                                                                        std::get<1>(*m_impl->lastPickerState),
                                                                        std::get<2>(*m_impl->lastPickerState));
    }
}

void BridgeClient::replayAuthState() const {
    if (m_impl->lastAuth.has_value()) {
        emit const_cast<BridgeClient*>(this)->authUpdated(*m_impl->lastAuth);
    }
}

void BridgeClient::replayNavigationState() const {
    if (m_impl->lastNav.has_value()) {
        emit const_cast<BridgeClient*>(this)->navigationChanged(*m_impl->lastNav);
    }
}

std::optional<NavigationSnapshotState> BridgeClient::lastNavigation() const {
    return m_impl->lastNav;
}

void BridgeClient::replayBoardState() const {
    if (m_impl->lastBoard.has_value()) {
        emit const_cast<BridgeClient*>(this)->boardSynced(*m_impl->lastBoard);
    }
}

void BridgeClient::replayDiscoverState() const {
    if (m_impl->lastDiscover.has_value()) {
        emit const_cast<BridgeClient*>(this)->discoverSynced(*m_impl->lastDiscover);
    }
}

void BridgeClient::replayLibraryState() const {
    if (m_impl->lastLibrary.has_value()) {
        emit const_cast<BridgeClient*>(this)->librarySynced(*m_impl->lastLibrary);
    }
    if (m_impl->lastLibraryContinueWatchingMode.has_value()) {
        emit const_cast<BridgeClient*>(this)->libraryContinueWatchingModeChanged(
            *m_impl->lastLibraryContinueWatchingMode);
    }
}

void BridgeClient::replayCalendarState() const {
    if (m_impl->lastCalendarLoading.has_value()) {
        emit const_cast<BridgeClient*>(this)->calendarLoadingChanged(*m_impl->lastCalendarLoading);
    }
    if (m_impl->lastCalendar.has_value()) {
        emit const_cast<BridgeClient*>(this)->calendarSynced(*m_impl->lastCalendar);
    }
}

void BridgeClient::replayDetailsState() const {
    if (m_impl->lastDetails.has_value()) {
        emit const_cast<BridgeClient*>(this)->detailsSynced(*m_impl->lastDetails);
    }
    if (m_impl->lastDetailsUserRating.has_value()) {
        emit const_cast<BridgeClient*>(this)->detailsUserRatingUpdated(*m_impl->lastDetailsUserRating);
    }
    if (m_impl->lastStreams.has_value()) {
        emit const_cast<BridgeClient*>(this)->streamsSynced(*m_impl->lastStreams, m_impl->lastProviders);
    }
    if (m_impl->lastRankingSettings.has_value()) {
        emit const_cast<BridgeClient*>(this)->rankingSettingsUpdated(m_impl->lastRankingSettings->first,
                                                                     m_impl->lastRankingSettings->second);
    }
}

void BridgeClient::replaySearchState() const {
    if (m_impl->lastSearchResults.has_value()) {
        emit const_cast<BridgeClient*>(this)->searchResultsSynced(*m_impl->lastSearchResults);
    }
    if (m_impl->lastSearchHistory.has_value()) {
        emit const_cast<BridgeClient*>(this)->searchHistorySynced(*m_impl->lastSearchHistory);
    }
    if (m_impl->lastSearchDownloads.has_value()) {
        emit const_cast<BridgeClient*>(this)->searchDownloadsSynced(*m_impl->lastSearchDownloads);
    }
}

void BridgeClient::replayDownloadsState() const {
    if (m_impl->lastDownloads.has_value()) {
        emit const_cast<BridgeClient*>(this)->downloadsSynced(*m_impl->lastDownloads);
    }
    if (m_impl->lastDownloadsActiveCount.has_value()) {
        emit const_cast<BridgeClient*>(this)->downloadsActiveCountChanged(*m_impl->lastDownloadsActiveCount);
    }
}

void BridgeClient::replayAddonsState() const {
    if (m_impl->lastAddons.has_value()) {
        emit const_cast<BridgeClient*>(this)->addonsSynced(*m_impl->lastAddons);
    }
    if (m_impl->lastAddonDetails.has_value()) {
        emit const_cast<BridgeClient*>(this)->addonDetailsSynced(*m_impl->lastAddonDetails);
    }
}

void BridgeClient::replayContentSettingsState() const {
    if (m_impl->lastContentSettings.has_value()) {
        emit const_cast<BridgeClient*>(this)->contentSettingsSynced(*m_impl->lastContentSettings);
    }
    if (!m_impl->lastContentSettingsError.isEmpty()) {
        emit const_cast<BridgeClient*>(this)->contentSettingsSyncError(m_impl->lastContentSettingsError);
    }
}

void BridgeClient::replaySettingsState() const {
    if (m_impl->lastSettingsBootstrap.has_value()) {
        emit const_cast<BridgeClient*>(this)->settingsBootstrapped(*m_impl->lastSettingsBootstrap);
    }
    if (m_impl->lastSettings.has_value()) {
        emit const_cast<BridgeClient*>(this)->settingsSynced(*m_impl->lastSettings);
    }
    if (m_impl->lastStreamingServerConfig.has_value()) {
        emit const_cast<BridgeClient*>(this)->streamingServerConfigUpdated(*m_impl->lastStreamingServerConfig);
    }
    if (m_impl->lastTidbSettings.has_value()) {
        emit const_cast<BridgeClient*>(this)->tidbSettingsUpdated(*m_impl->lastTidbSettings);
    }
    if (m_impl->lastVideoEngineSettings.has_value()) {
        emit const_cast<BridgeClient*>(this)->videoEngineSettingsUpdated(*m_impl->lastVideoEngineSettings);
    }
}

void BridgeClient::replayBoardCatalogsState() const {
    if (m_impl->lastBoardCatalogs.has_value()) {
        emit const_cast<BridgeClient*>(this)->boardCatalogsSynced(*m_impl->lastBoardCatalogs);
    }
}

void BridgeClient::handleRustLoading(bool loading) {
    m_loading = loading;
    if (auto* app = QCoreApplication::instance()) {
        m_loadingUiThreadVerified = QThread::currentThread() == app->thread();
    } else {
        m_loadingUiThreadVerified = QThread::currentThread() == thread();
    }
    emit loadingChanged();
}

void BridgeClient::handleRustSessionStarted(bool ok, const QString& error) {
    if (!ok) {
        qCWarning(lcBridge) << "AppSession failed to start:" << error;
        shutdownSession();
    }
    m_loading = false;
    m_sessionReady = ok;
    m_sessionShutDown = !ok;
    m_sessionStatus = ok ? QStringLiteral("AppSession ready") : QStringLiteral("AppSession failed");
    m_sessionError = error;
    emit loadingChanged();
    emit sessionStateChanged();
}

void BridgeClient::handleRustQuit() {
    QCoreApplication::quit();
}

void BridgeClient::handleRustShowWindow() {
    emit showWindowRequested();
}

void BridgeClient::handleRustErrorMessage(const QString& message, bool isCoreError) {
    qCWarning(lcBridge) << "core error:" << message;
    if (isCoreError) {
        if (m_loading) {
            m_loading = false;
            emit loadingChanged();
        }
        emit detailsLoadingChanged(false);
    }
    m_globalError = message;
    emit globalErrorChanged();
}

void BridgeClient::handleRustServerStatus(const QString& url, const QString& status) {
    m_serverUrl = url;
    m_serverStatus = status;
    emit serverStatusChanged();
}

void BridgeClient::handleRustProfileSwitchedCleanup() {
    m_impl->lastBoard.reset();
    m_impl->lastDiscover.reset();
    m_impl->lastLibrary.reset();
    m_impl->lastLibraryContinueWatchingMode.reset();
    m_impl->lastCalendar.reset();
    m_impl->lastCalendarLoading.reset();
    m_impl->lastDetails.reset();
    m_impl->lastDetailsUserRating.reset();
    m_impl->lastStreams.reset();
    m_impl->lastProviders.clear();
    m_impl->lastSearchResults.reset();
    m_impl->lastSearchHistory.reset();
    m_impl->lastSearchDownloads.reset();
    m_impl->lastDownloads.reset();
    m_impl->lastDownloadsActiveCount.reset();
    m_impl->lastContentSettings.reset();
    m_impl->lastContentSettingsError.clear();
    m_impl->lastSettings.reset();
    m_impl->lastBoardCatalogs.reset();
    // lastSettingsBootstrap and lastStreamingServerConfig are
    // startup/server-global snapshots that Rust does not re-send on
    // a profile switch; keep their caches so later-created
    // controllers can still replay them.
    emit profileSwitchedCleanup();
}

void BridgeClient::handleRustSelectTab(int tab) {
    emit selectTabRequested(tab);
}

void BridgeClient::handleRustCloudProfilesUpdated(const CloudProfilesState& state) {
    m_impl->lastProfiles = state;
    emit cloudProfilesUpdated(state);
}

void BridgeClient::handleRustAddonPermissionsUpdated(bool addonsLocked, bool canManageAddons) {
    emit addonPermissionsUpdated(addonsLocked, canManageAddons);
}

void BridgeClient::handleRustProfilePickerState(bool open, bool locked, const QString& error) {
    m_impl->lastPickerState = std::make_tuple(open, locked, error);
    emit profilePickerStateUpdated(open, locked, error);
}

void BridgeClient::handleRustProfileManagerMessage(const QString& message) {
    emit profileManagerMessageReceived(message);
}

void BridgeClient::handleRustProfileManagerCompleted() {
    emit profileManagerOperationCompleted();
}

void BridgeClient::handleRustAccountImported(std::uint64_t libraryItemsImported, std::uint64_t addonsImported,
                                             std::uint64_t libraryItemsSkipped, std::uint64_t addonsSkipped) {
    emit accountImported(libraryItemsImported, addonsImported, libraryItemsSkipped, addonsSkipped);
}

void BridgeClient::handleRustAuthUpdated(const AuthState& state) {
    m_impl->lastAuth = state;
    emit authUpdated(state);
}

void BridgeClient::handleRustAuthLoading(bool loading) {
    emit authLoadingChanged(loading);
}

void BridgeClient::handleRustAuthError(const QString& error) {
    emit authErrorReceived(error);
}

void BridgeClient::handleRustGuestLogin() {
    if (m_impl->lastAuth.has_value()) {
        m_impl->lastAuth->guest = true;
        m_impl->lastAuth->authenticated = false;
    }
    emit guestLoginActivated();
}

void BridgeClient::handleRustLoggedOut() {
    m_impl->lastDetailsUserRating.reset();
    m_impl->lastContentSettings.reset();
    m_impl->lastContentSettingsError.clear();
    m_impl->lastSettings.reset();
    m_impl->lastBoardCatalogs.reset();
    // Mirror the profile-switch cleanup: identity-bound replay caches
    // must not resurrect the signed-out account's board/library/
    // streams/ranking state for a controller created later. Rust
    // re-sends each of these for the guest identity (including the
    // ranking reload on logout), repopulating the caches.
    m_impl->lastProfiles.reset();
    m_impl->lastBoard.reset();
    m_impl->lastDiscover.reset();
    m_impl->lastLibrary.reset();
    m_impl->lastLibraryContinueWatchingMode.reset();
    m_impl->lastCalendar.reset();
    m_impl->lastCalendarLoading.reset();
    m_impl->lastDetails.reset();
    m_impl->lastStreams.reset();
    m_impl->lastProviders.clear();
    m_impl->lastRankingSettings.reset();
    m_impl->lastSearchResults.reset();
    m_impl->lastSearchHistory.reset();
    m_impl->lastSearchDownloads.reset();
    m_impl->lastDownloads.reset();
    m_impl->lastDownloadsActiveCount.reset();
    m_impl->lastAddons.reset();
    m_impl->lastAddonDetails.reset();
    // Startup snapshots (bootstrap options, streaming-server config)
    // are account-independent and are not re-sent after logout, so
    // keep their caches like the profile-switch cleanup does.
    m_impl->lastAuth = AuthState {};
    // A cloud picker left open across logout must not replay as open
    // for a later-created controller; the picker also closes itself
    // on the loggedOut signal below.
    m_impl->lastPickerState = std::make_tuple(false, false, QString {});
    emit loggedOut();
}

void BridgeClient::handleRustDataExportSynced(bool loading, int state, const QString& detail) {
    emit dataExportSynced(loading, state, detail);
}

void BridgeClient::handleRustNavigationChanged(const NavigationSnapshotState& state) {
    if (m_impl->lastNav.has_value() && state.revision < m_impl->lastNav->revision) {
        return;
    }
    m_impl->lastNav = state;
    emit navigationChanged(state);
}

void BridgeClient::handleRustBoardSynced(const BoardSyncState& state) {
    m_impl->lastBoard = state;
    emit boardSynced(state);
}

void BridgeClient::handleRustDiscoverSynced(const DiscoverSyncState& state) {
    m_impl->lastDiscover = state;
    emit discoverSynced(state);
}

void BridgeClient::handleRustDiscoverHasNextPage(bool hasNextPage) {
    if (m_impl->lastDiscover.has_value()) {
        m_impl->lastDiscover->hasNextPage = hasNextPage;
    }
    emit discoverHasNextPageChanged(hasNextPage);
}

void BridgeClient::handleRustDiscoverResetScroll() {
    emit discoverResetScroll();
}

void BridgeClient::handleRustLibrarySynced(const LibrarySyncState& state) {
    m_impl->lastLibrary = state;
    emit librarySynced(state);
}

void BridgeClient::handleRustLibraryMeta(bool hasNextPage, bool authenticated) {
    if (m_impl->lastLibrary.has_value()) {
        m_impl->lastLibrary->hasNextPage = hasNextPage;
        m_impl->lastLibrary->authenticated = authenticated;
    }
    emit libraryMetaUpdated(hasNextPage, authenticated);
}

void BridgeClient::handleRustLibraryContinueWatchingMode(bool enabled) {
    m_impl->lastLibraryContinueWatchingMode = enabled;
    emit libraryContinueWatchingModeChanged(enabled);
}

void BridgeClient::handleRustLibraryResetScroll() {
    emit libraryResetScroll();
}

void BridgeClient::handleRustSelectLibraryContinueWatching() {
    emit selectLibraryContinueWatchingRequested();
}

void BridgeClient::handleRustCalendarLoading(bool loading) {
    m_impl->lastCalendarLoading = loading;
    emit calendarLoadingChanged(loading);
}

void BridgeClient::handleRustCalendarSynced(const CalendarSyncState& state) {
    m_impl->lastCalendarLoading = false;
    m_impl->lastCalendar = state;
    emit calendarSynced(state);
}

void BridgeClient::handleRustDetailsLoading(bool loading) {
    emit detailsLoadingChanged(loading);
}

void BridgeClient::handleRustDetailsSynced(const DetailsSyncState& state) {
    m_impl->lastDetails = state;
    emit detailsSynced(state);
}

void BridgeClient::handleRustDetailsUserRating(const DetailsUserRatingState& rating) {
    m_impl->lastDetailsUserRating = rating;
    if (m_impl->lastDetails.has_value() && m_impl->lastDetails->mediaId == rating.mediaId) {
        m_impl->lastDetails->userRating = rating;
    }
    emit detailsUserRatingUpdated(rating);
}

void BridgeClient::handleRustDetailsLibraryFlags(bool isInLibrary, bool isWatched, bool notificationsEnabled) {
    if (m_impl->lastDetails.has_value()) {
        m_impl->lastDetails->isInLibrary = isInLibrary;
        m_impl->lastDetails->isWatched = isWatched;
        m_impl->lastDetails->notificationsEnabled = notificationsEnabled;
    }
    emit detailsLibraryFlagsUpdated(isInLibrary, isWatched, notificationsEnabled);
}

void BridgeClient::handleRustDetailsActiveSeason(int season) {
    if (m_impl->lastDetails.has_value()) {
        m_impl->lastDetails->activeSeason = season;
    }
    emit detailsActiveSeasonChanged(season);
}

void BridgeClient::handleRustDetailsTrailerId(const QString& selectionId) {
    emit detailsTrailerIdUpdated(selectionId);
}

void BridgeClient::handleRustStreamsSynced(const QVector<StreamEntry>& streams, const QStringList& providers) {
    m_impl->lastStreams = streams;
    m_impl->lastProviders = providers;
    emit streamsSynced(streams, providers);
}

void BridgeClient::handleRustDetailsStreamLoadingCount(int count) {
    emit detailsStreamLoadingCountChanged(count);
}

void BridgeClient::handleRustRankingSettings(const QString& mode, bool showFiltered) {
    m_impl->lastRankingSettings = std::make_pair(mode, showFiltered);
    emit rankingSettingsUpdated(mode, showFiltered);
}

void BridgeClient::handleRustPlayerOpening(const PlayerOpeningEntry& data) {
    emit playerOpening(data);
}

void BridgeClient::handleRustPlayerLoadMedia(const PlayerLoadMediaEntry& data) {
    emit playerLoadMedia(data);
}

void BridgeClient::handleRustPlayerSubtitlesUpdated(const QVector<PlayerSubtitleEntry>& subtitles) {
    emit playerSubtitlesUpdated(subtitles);
}

void BridgeClient::handleRustPlayerSubtitleStyleSynced(const PlayerSubtitleStyleEntry& data) {
    emit playerSubtitleStyleSynced(data);
}

void BridgeClient::handleRustPlayerEpisodeSummaryUpdated(const PlayerEpisodeSummaryEntry& data) {
    emit playerEpisodeSummaryUpdated(data);
}

void BridgeClient::handleRustPlayerSkipSegment(bool visible, const QString& label) {
    emit playerSkipSegmentUpdated(visible, label);
}

void BridgeClient::handleRustPlayerSkipSegmentsUpdated(const QVector<PlayerSkipSegmentEntry>& segments) {
    emit playerSkipSegmentsUpdated(segments);
}

void BridgeClient::handleRustPlayerSleepTimerLabel(const QString& label) {
    emit playerSleepTimerLabelUpdated(label);
}

void BridgeClient::handleRustPlayerMediaCommand(const QString& command, double value) {
    emit playerMediaCommandReceived(command, value);
}

void BridgeClient::handleRustPlayerError(const QString& message) {
    emit playerErrorReceived(message);
}

void BridgeClient::handleRustPlayerCloseRequested(bool clearDetailsStreamView) {
    emit playerCloseRequested(clearDetailsStreamView);
}

void BridgeClient::handleRustPlayerEpisodeFallbackToDetails(int episodeIdx, bool clearEpisodeSelector) {
    emit playerEpisodeFallbackToDetails(episodeIdx, clearEpisodeSelector);
}

void BridgeClient::handleRustStreamingStatsUpdated(bool available, const QString& downloadSpeed,
                                                   const QString& uploadSpeed, int peerCount, double streamProgress) {
    emit streamingStatsUpdated(available, downloadSpeed, uploadSpeed, peerCount, streamProgress);
}

void BridgeClient::handleRustSearchLocalSynced(const QVector<SearchSuggestionEntry>& suggestions) {
    emit searchLocalSynced(suggestions);
}

void BridgeClient::handleRustSearchSubmitted(const QString& query) {
    emit searchSubmitted(query);
}

void BridgeClient::handleRustSearchResultsSynced(const SearchResultsSyncState& state) {
    m_impl->lastSearchResults = state;
    emit searchResultsSynced(state);
}

void BridgeClient::handleRustSearchHistorySynced(const QStringList& queries) {
    m_impl->lastSearchHistory = queries;
    emit searchHistorySynced(queries);
}

void BridgeClient::handleRustContentSettingsSynced(const ContentSettingsSyncState& state) {
    m_impl->lastContentSettings = state;
    emit contentSettingsSynced(state);
}

void BridgeClient::handleRustContentSettingsSyncError(const QString& message) {
    m_impl->lastContentSettingsError = message;
    emit contentSettingsSyncError(message);
}

void BridgeClient::handleRustSettingsSynced(const SettingsSyncState& state) {
    m_impl->lastSettings = state;
    emit settingsSynced(state);
}

void BridgeClient::handleRustBoardCatalogsSynced(const BoardCatalogsSyncState& state) {
    m_impl->lastBoardCatalogs = state;
    emit boardCatalogsSynced(state);
}

void BridgeClient::handleRustSettingsBootstrapped(const SettingsBootstrapState& state) {
    m_impl->lastSettingsBootstrap = state;
    emit settingsBootstrapped(state);
}

void BridgeClient::handleRustStreamingServerConfigUpdated(const StreamingServerConfigState& state) {
    m_impl->lastStreamingServerConfig = state;
    emit streamingServerConfigUpdated(state);
}

void BridgeClient::handleRustTidbSettingsUpdated(const TidbSettingsState& state) {
    m_impl->lastTidbSettings = state;
    emit tidbSettingsUpdated(state);
}

void BridgeClient::handleRustVideoEngineSettingsUpdated(const VideoEngineSettingsState& state) {
    m_impl->lastVideoEngineSettings = state;
    emit videoEngineSettingsUpdated(state);
}

void BridgeClient::handleRustTorrentCacheSize(const QString& cacheSize) {
    if (m_impl->lastStreamingServerConfig.has_value()) {
        m_impl->lastStreamingServerConfig->cacheSize = cacheSize;
    }
    emit torrentCacheSizeUpdated(cacheSize);
}

void BridgeClient::handleRustStreamingLogsText(const QString& logsText) {
    emit streamingLogsTextUpdated(logsText);
}

void BridgeClient::handleRustAddonsSynced(const AddonsSyncState& state) {
    m_impl->lastAddons = state;
    emit addonsSynced(state);
}

void BridgeClient::handleRustAddonDetailsSynced(const AddonDetailsSyncState& state) {
    m_impl->lastAddonDetails = state;
    emit addonDetailsSynced(state);
}

void BridgeClient::handleRustOpenAddonDetails(const QString& transportUrl) {
    emit openAddonDetailsRequested(transportUrl);
}

void BridgeClient::handleRustCommunityAddonsLoading() {
    emit communityAddonsLoading();
}

void BridgeClient::handleRustCommunityAddonsLoaded(const QVector<AddonItemEntry>& items, bool hasNextPage, bool append,
                                                   std::uint64_t revision) {
    emit communityAddonsLoaded(items, hasNextPage, append, revision);
}

void BridgeClient::handleRustCommunityAddonsUnavailable(const QString& message, std::uint64_t revision) {
    emit communityAddonsUnavailable(message, revision);
}

void BridgeClient::handleRustCommunityAdultUnlocked() {
    emit communityAdultUnlocked();
}

void BridgeClient::handleRustDownloadsSynced(const DownloadsSyncState& state) {
    m_impl->lastDownloads = state;
    m_impl->lastDownloadsActiveCount = state.activeCount;
    emit downloadsSynced(state);
    emit downloadsActiveCountChanged(state.activeCount);
}

void BridgeClient::handleRustDownloadProgressUpdated(const DownloadProgressPatchEntry& patch) {
    emit downloadProgressUpdated(patch);
}

void BridgeClient::handleRustDownloadEstimateUpdated(const DownloadEstimateEntry& estimate) {
    emit downloadEstimateUpdated(estimate);
}

void BridgeClient::handleRustDownloadToast(const DownloadToastEntry& toast) {
    emit downloadToastReceived(toast);
}

void BridgeClient::handleRustSearchDownloadsSynced(const QVector<SearchDownloadEntry>& items) {
    m_impl->lastSearchDownloads = items;
    emit searchDownloadsSynced(items);
}

void BridgeClient::handleRustPlayerDownloadStateUpdated(const QString& downloadId, const QString& status,
                                                        double progress, bool canDownload, bool isLocalPlayback) {
    emit playerDownloadStateUpdated(downloadId, status, progress, canDownload, isLocalPlayback);
}

void BridgeClient::handleRustDownloadsActiveCountChanged(int count) {
    m_impl->lastDownloadsActiveCount = count;
    emit downloadsActiveCountChanged(count);
}

void BridgeClient::handleRustImageFetched(std::uint64_t requestId, bool ok, bool encoded, std::uint32_t width,
                                          std::uint32_t height, const QByteArray& data, const QString& error) {
    StremioImageProvider* provider = nullptr;
    {
        const QMutexLocker lock(&m_impl->callbackGate->imageProviderMutex);
        // Fall back to the provider retained on BridgeClient: dropping a
        // result here leaves the QML Image in Loading forever with no
        // error anywhere, which is exactly how a gate that lost its
        // provider presented as "images are not loading".
        provider =
            m_impl->callbackGate->imageProvider != nullptr ? m_impl->callbackGate->imageProvider : m_imageProvider;
    }
    // Deliver after releasing the gate mutex (see onImageFetched).
    if (provider != nullptr) {
        provider->deliverResult(requestId, ok, encoded, width, height, data, error);
    } else {
        qCWarning(lcBridge) << "Dropping image result requestId=" << requestId << "ok=" << ok
                            << ": no image provider registered";
    }
}

} // namespace stremio::qt

namespace stremio::bridge {

void on_ui_loading(std::size_t receiver, bool loading) {
    stremio::qt::CallbackAccess::onLoading(receiver, loading);
}

void on_session_started(std::size_t receiver, bool ok, rust::Str error) {
    stremio::qt::CallbackAccess::onSessionStarted(receiver, ok, stremio::qt::toQString(error));
}

void on_ui_quit(std::size_t receiver) {
    stremio::qt::CallbackAccess::onQuit(receiver);
}

void on_show_window(std::size_t receiver) {
    stremio::qt::CallbackAccess::onShowWindow(receiver);
}

void on_error_message(std::size_t receiver, rust::Str message, bool is_core_error) {
    stremio::qt::CallbackAccess::onErrorMessage(receiver, stremio::qt::toQString(message), is_core_error);
}

void on_server_status(std::size_t receiver, rust::Str url, rust::Str status) {
    stremio::qt::CallbackAccess::onServerStatus(receiver, stremio::qt::toQString(url), stremio::qt::toQString(status));
}

void on_profile_switched_cleanup(std::size_t receiver) {
    stremio::qt::CallbackAccess::onProfileSwitchedCleanup(receiver);
}

void on_select_tab(std::size_t receiver, std::int32_t tab) {
    stremio::qt::CallbackAccess::onSelectTab(receiver, tab);
}

void on_cloud_profiles_updated(std::size_t receiver, const CloudProfilesData& data) {
    stremio::qt::CloudProfilesState state;
    state.profiles.reserve(static_cast<qsizetype>(data.profiles.size()));
    for (const auto& item : data.profiles) {
        stremio::qt::ProfileEntry entry {
            .id = stremio::qt::toQString(item.id),
            .name = stremio::qt::toQString(item.name),
            .hasPin = item.has_pin,
            .canManageAddons = item.can_manage_addons,
            .locked = item.locked,
            .avatar = item.avatar,
            .gravatar = stremio::qt::toQString(item.gravatar),
            .isMaster = item.is_master,
            .selected = item.selected,
            .avatarSource = {},
            .addons = {},
        };
        entry.addons.reserve(static_cast<qsizetype>(item.addons.size()));
        for (const auto& addon : item.addons) {
            entry.addons.append(stremio::qt::ProfileAddonEntry {
                .id = stremio::qt::toQString(addon.id),
                .name = stremio::qt::toQString(addon.name),
                .version = stremio::qt::toQString(addon.version),
                .transportUrl = stremio::qt::toQString(addon.transport_url),
                .logoUrl = stremio::qt::toQString(addon.logo_url),
            });
        }
        state.profiles.append(entry);
    }
    state.isMasterAccount = data.is_master_account;
    state.canManageProfiles = data.can_manage_profiles;
    state.maxProfiles = data.max_profiles;
    state.activeProfileId = stremio::qt::toQString(data.active_profile_id);
    state.addonsLocked = data.addons_locked;
    state.canManageAddons = data.can_manage_addons;
    state.profileLockTimeoutMs = data.profile_lock_timeout_ms;
    state.canEditProfileLockTimeout = data.can_edit_profile_lock_timeout;
    state.idleLockEligible = data.idle_lock_eligible;
    state.profileLockLastActivityMs = data.profile_lock_last_activity_ms;
    stremio::qt::CallbackAccess::onCloudProfiles(receiver, state);
}

void on_addon_permissions_changed(std::size_t receiver, bool addons_locked, bool can_manage_addons) {
    stremio::qt::CallbackAccess::onAddonPermissions(receiver, addons_locked, can_manage_addons);
}

void on_profile_picker_state(std::size_t receiver, bool open, bool locked, rust::Str error) {
    stremio::qt::CallbackAccess::onProfilePickerState(receiver, open, locked, stremio::qt::toQString(error));
}

void on_profile_manager_message(std::size_t receiver, rust::Str message) {
    stremio::qt::CallbackAccess::onProfileManagerMessage(receiver, stremio::qt::toQString(message));
}

void on_profile_manager_completed(std::size_t receiver) {
    stremio::qt::CallbackAccess::onProfileManagerCompleted(receiver);
}

void on_account_imported(std::size_t receiver, std::uint64_t library_items_imported, std::uint64_t addons_imported,
                         std::uint64_t library_items_skipped, std::uint64_t addons_skipped) {
    stremio::qt::CallbackAccess::onAccountImported(receiver, library_items_imported, addons_imported,
                                                   library_items_skipped, addons_skipped);
}

void on_auth_updated(std::size_t receiver, const AuthStateData& state) {
    stremio::qt::CallbackAccess::onAuthUpdated(receiver,
                                               stremio::qt::AuthState {
                                                   .authenticated = state.authenticated,
                                                   .guest = state.guest,
                                                   .email = stremio::qt::toQString(state.email),
                                                   .avatarLetter = stremio::qt::toQString(state.avatar_letter),
                                                   .avatarUrl = stremio::qt::toQString(state.avatar_url),
                                               });
}

void on_auth_loading(std::size_t receiver, bool loading) {
    stremio::qt::CallbackAccess::onAuthLoading(receiver, loading);
}

void on_auth_error(std::size_t receiver, rust::Str error) {
    stremio::qt::CallbackAccess::onAuthError(receiver, stremio::qt::toQString(error));
}

void on_guest_login(std::size_t receiver) {
    stremio::qt::CallbackAccess::onGuestLogin(receiver);
}

void on_logged_out(std::size_t receiver) {
    stremio::qt::CallbackAccess::onLoggedOut(receiver);
}

void on_data_export_synced(std::size_t receiver, bool loading, std::int32_t state, rust::Str detail) {
    stremio::qt::CallbackAccess::onDataExportSynced(receiver, loading, static_cast<int>(state),
                                                    stremio::qt::toQString(detail));
}

void on_navigation_changed(std::size_t receiver, const NavigationStateData& state) {
    stremio::qt::CallbackAccess::onNavigationChanged(
        receiver, stremio::qt::NavigationSnapshotState {
                      .activeTab = state.active_tab,
                      .showDetails = state.show_details,
                      .showPlayer = state.show_player,
                      .showAddonDetails = state.show_addon_details,
                      .canGoBack = state.can_go_back,
                      .canGoForward = state.can_go_forward,
                      .searchQuery = stremio::qt::toQString(state.search_query),
                      .discoverPreviewId = stremio::qt::toQString(state.discover_preview_id),
                      .detailsMediaId = stremio::qt::toQString(state.details_media_id),
                      .revision = state.revision,
                  });
}

void on_board_synced(std::size_t receiver, const BoardSyncData& data) {
    QVector<stremio::qt::SpotlightItemEntry> spotlight;
    spotlight.reserve(static_cast<qsizetype>(data.spotlight.size()));
    for (const auto& item : data.spotlight) {
        spotlight.append(stremio::qt::SpotlightItemEntry {
            .mediaId = stremio::qt::toQString(item.id),
            .mediaType = stremio::qt::toQString(item.media_type),
            .videoId = stremio::qt::toQString(item.video_id),
            .title = stremio::qt::toQString(item.title),
            .logoUrl = stremio::qt::toQString(item.logo_url),
            .backgroundUrl = stremio::qt::toQString(item.background_url),
            .posterUrl = stremio::qt::toQString(item.poster_url),
            .description = stremio::qt::toQString(item.description),
            .releaseInfo = stremio::qt::toQString(item.release_info),
            .runtime = stremio::qt::toQString(item.runtime),
            .imdbRating = stremio::qt::toQString(item.imdb_rating),
            .genres = stremio::qt::toStringList(item.genres),
            .inLibrary = item.in_library,
            .watched = item.watched,
            .hasTrailer = item.has_trailer,
        });
    }

    stremio::qt::CallbackAccess::onBoardSynced(
        receiver, stremio::qt::BoardSyncState {
                      .firstSyncComplete = data.first_sync_complete,
                      .showServerWarning = data.show_server_warning,
                      .spotlightEnabled = data.spotlight_enabled,
                      .spotlightLoading = data.spotlight_loading,
                      .spotlight = std::move(spotlight),
                      .continueWatching = stremio::qt::convertMediaCards(data.continue_watching),
                      .sections = stremio::qt::convertBoardSections(data.sections),
                  });
}

void on_discover_synced(std::size_t receiver, const DiscoverSyncData& data) {
    QVector<stremio::qt::DiscoverExtraOptionEntry> extra;
    extra.reserve(static_cast<qsizetype>(data.extra_options.size()));
    for (const auto& opt : data.extra_options) {
        extra.append(stremio::qt::DiscoverExtraOptionEntry {
            .extraName = stremio::qt::toQString(opt.extra_name),
            .extraLabel = stremio::qt::toQString(opt.extra_label),
            .value = stremio::qt::toQString(opt.value),
            .label = stremio::qt::toQString(opt.label),
            .selected = opt.selected,
        });
    }

    stremio::qt::CallbackAccess::onDiscoverSynced(
        receiver, stremio::qt::DiscoverSyncState {
                      .loading = data.loading,
                      .loadingNextPage = data.loading_next_page,
                      .errorMessage = stremio::qt::toQString(data.error_message),
                      .hasNextPage = data.has_next_page,
                      .supportsSearch = data.supports_search,
                      .activeSearch = stremio::qt::toQString(data.active_search),
                      .types = stremio::qt::toStringList(data.types),
                      .activeType = stremio::qt::toQString(data.active_type),
                      .catalogs = stremio::qt::toStringList(data.catalogs),
                      .activeCatalog = stremio::qt::toQString(data.active_catalog),
                      .activeCatalogIndex = data.active_catalog_index,
                      .genres = stremio::qt::toStringList(data.genres),
                      .activeGenre = stremio::qt::toQString(data.active_genre),
                      .extraOptions = std::move(extra),
                      .selectedAddonInstalled = data.selected_addon_installed,
                      .selectedAddonName = stremio::qt::toQString(data.selected_addon_name),
                      .posterShape = stremio::qt::toQString(data.poster_shape),
                      .items = stremio::qt::convertMediaCards(data.items),
                  });
}

void on_discover_has_next_page(std::size_t receiver, bool has_next_page) {
    stremio::qt::CallbackAccess::onDiscoverHasNextPage(receiver, has_next_page);
}

void on_discover_reset_scroll(std::size_t receiver) {
    stremio::qt::CallbackAccess::onDiscoverResetScroll(receiver);
}

void on_library_synced(std::size_t receiver, const LibrarySyncData& data) {
    stremio::qt::CallbackAccess::onLibrarySynced(receiver, stremio::qt::LibrarySyncState {
                                                               .hasNextPage = data.has_next_page,
                                                               .authenticated = data.authenticated,
                                                               .hasActiveType = data.has_active_type,
                                                               .activeType = stremio::qt::toQString(data.active_type),
                                                               .activeSort = stremio::qt::toQString(data.active_sort),
                                                               .items = stremio::qt::convertMediaCards(data.items),
                                                           });
}

void on_library_meta(std::size_t receiver, bool has_next_page, bool authenticated) {
    stremio::qt::CallbackAccess::onLibraryMeta(receiver, has_next_page, authenticated);
}

void on_library_continue_watching_mode(std::size_t receiver, bool enabled) {
    stremio::qt::CallbackAccess::onLibraryContinueWatchingMode(receiver, enabled);
}

void on_library_reset_scroll(std::size_t receiver) {
    stremio::qt::CallbackAccess::onLibraryResetScroll(receiver);
}

void on_select_library_continue_watching(std::size_t receiver) {
    stremio::qt::CallbackAccess::onSelectLibraryContinueWatching(receiver);
}

void on_calendar_loading(std::size_t receiver, bool loading) {
    stremio::qt::CallbackAccess::onCalendarLoading(receiver, loading);
}

void on_calendar_synced(std::size_t receiver, const CalendarSyncData& data) {
    QVector<stremio::qt::CalendarCellEntry> cells;
    int totalCells = 0;
    for (const auto& row : data.rows) {
        totalCells += static_cast<int>(row.cells.size());
    }
    cells.reserve(totalCells);
    for (const auto& row : data.rows) {
        for (const auto& cell : row.cells) {
            QVector<stremio::qt::CalendarMediaItemEntry> items;
            items.reserve(static_cast<int>(cell.items.size()));
            for (const auto& item : cell.items) {
                items.push_back(stremio::qt::CalendarMediaItemEntry {
                    .metaId = stremio::qt::toQString(item.meta_id),
                    .mediaType = stremio::qt::toQString(item.media_type),
                    .videoId = stremio::qt::toQString(item.video_id),
                    .title = stremio::qt::toQString(item.title),
                    .episodeTitle = stremio::qt::toQString(item.episode_title),
                    .season = item.season,
                    .episode = item.episode,
                    .posterUrl = stremio::qt::toQString(item.poster_url),
                });
            }
            cells.push_back(stremio::qt::CalendarCellEntry {
                .blank = cell.blank,
                .day = cell.day,
                .today = cell.today,
                .items = std::move(items),
            });
        }
    }
    stremio::qt::CallbackAccess::onCalendarSynced(receiver,
                                                  stremio::qt::CalendarSyncState {
                                                      .selectedYear = data.selected_year,
                                                      .selectedMonth = stremio::qt::toQString(data.selected_month),
                                                      .previousMonth = stremio::qt::toQString(data.previous_month),
                                                      .nextMonth = stremio::qt::toQString(data.next_month),
                                                      .rowCount = static_cast<int>(data.rows.size()),
                                                      .cells = std::move(cells),
                                                  });
}

void on_details_loading(std::size_t receiver, bool loading) {
    stremio::qt::CallbackAccess::onDetailsLoading(receiver, loading);
}

void on_details_synced(std::size_t receiver, const DetailsSyncData& data) {
    QVector<int> seasons;
    seasons.reserve(static_cast<qsizetype>(data.seasons.size()));
    for (const auto season : data.seasons) {
        seasons.append(season);
    }

    QVector<stremio::qt::EpisodeEntry> episodes;
    episodes.reserve(static_cast<qsizetype>(data.episodes.size()));
    for (const auto& ep : data.episodes) {
        episodes.append(stremio::qt::EpisodeEntry {
            .episodeId = stremio::qt::toQString(ep.id),
            .title = stremio::qt::toQString(ep.title),
            .released = stremio::qt::toQString(ep.released),
            .thumbnailUrl = stremio::qt::toQString(ep.thumbnail_url),
            .season = ep.season,
            .episodeNum = ep.episode_num,
            .isUpcoming = ep.is_upcoming,
            .isWatched = ep.is_watched,
            .isScheduled = ep.is_scheduled,
            .progress = ep.progress,
            .canPlay = ep.can_play,
        });
    }

    stremio::qt::CallbackAccess::onDetailsSynced(receiver,
                                                 stremio::qt::DetailsSyncState {
                                                     .mediaId = stremio::qt::toQString(data.media_id),
                                                     .isPreview = data.is_preview,
                                                     .shareUrl = stremio::qt::toQString(data.share_url),
                                                     .title = stremio::qt::toQString(data.title),
                                                     .description = stremio::qt::toQString(data.description),
                                                     .year = stremio::qt::toQString(data.year),
                                                     .runtime = stremio::qt::toQString(data.runtime),
                                                     .rating = stremio::qt::toQString(data.rating),
                                                     .posterUrl = stremio::qt::toQString(data.poster_url),
                                                     .logoUrl = stremio::qt::toQString(data.logo_url),
                                                     .backgroundUrl = stremio::qt::toQString(data.background_url),
                                                     .hasTrailer = data.has_trailer,
                                                     .genres = stremio::qt::toStringList(data.genres),
                                                     .cast = stremio::qt::toStringList(data.cast),
                                                     .directors = stremio::qt::toStringList(data.directors),
                                                     .isInLibrary = data.is_in_library,
                                                     .isWatched = data.is_watched,
                                                     .notificationsEnabled = data.notifications_enabled,
                                                     .isSeries = data.is_series,
                                                     .routeReset = data.route_reset,
                                                     .seasons = std::move(seasons),
                                                     .activeSeason = data.active_season,
                                                     .activeEpisodeIdx = data.active_episode_idx,
                                                     .activeEpisodeId = stremio::qt::toQString(data.active_episode_id),
                                                     .hasEpisodes = data.has_episodes,
                                                     .episodes = std::move(episodes),
                                                     .filterRevision = data.filter_revision,
                                                     .routeRevision = data.route_revision,
                                                     .userRating =
                                                         stremio::qt::DetailsUserRatingState {
                                                             .mediaId = stremio::qt::toQString(data.media_id),
                                                             .supported = data.user_rating_supported,
                                                             .loading = data.user_rating_loading,
                                                             .status = stremio::qt::toQString(data.user_rating_status),
                                                             .error = stremio::qt::toQString(data.user_rating_error),
                                                         },
                                                 });
}

void on_details_user_rating(std::size_t receiver, const DetailsUserRatingData& data) {
    stremio::qt::CallbackAccess::onDetailsUserRating(receiver, stremio::qt::DetailsUserRatingState {
                                                                   .mediaId = stremio::qt::toQString(data.media_id),
                                                                   .supported = data.supported,
                                                                   .loading = data.loading,
                                                                   .status = stremio::qt::toQString(data.status),
                                                                   .error = stremio::qt::toQString(data.error),
                                                               });
}

void on_details_library_flags(std::size_t receiver, bool is_in_library, bool is_watched, bool notifications_enabled) {
    stremio::qt::CallbackAccess::onDetailsLibraryFlags(receiver, is_in_library, is_watched, notifications_enabled);
}

void on_details_active_season(std::size_t receiver, std::int32_t season) {
    stremio::qt::CallbackAccess::onDetailsActiveSeason(receiver, season);
}

void on_details_trailer_id(std::size_t receiver, rust::Str selection_id) {
    stremio::qt::CallbackAccess::onDetailsTrailerId(receiver, stremio::qt::toQString(selection_id));
}

void on_streams_synced(std::size_t receiver, rust::Slice<const StreamLinkData> streams,
                       rust::Slice<const rust::String> providers) {
    QVector<stremio::qt::StreamEntry> converted;
    converted.reserve(static_cast<qsizetype>(streams.size()));
    for (const auto& s : streams) {
        QList<stremio::qt::StreamBadgeEntry> badges;
        badges.reserve(static_cast<qsizetype>(s.badges.size()));
        for (const auto& badge : s.badges) {
            badges.append(stremio::qt::StreamBadgeEntry {
                .label = stremio::qt::toQString(badge.label),
                .imageSource = stremio::qt::encodeMediaImageUrl(stremio::qt::toQString(badge.image_url)),
                .isIcon = badge.is_icon,
            });
        }
        converted.append(stremio::qt::StreamEntry {
            .streamId = stremio::qt::toQString(s.id),
            .name = stremio::qt::toQString(s.name),
            .description = stremio::qt::toQString(s.description),
            .provider = stremio::qt::toQString(s.provider),
            .thumbnailUrl = stremio::qt::toQString(s.thumbnail_url),
            .progress = s.progress,
            .score = s.score,
            .scoreReasons = stremio::qt::toStringList(s.score_reasons),
            .scoreSummary = stremio::qt::toQString(s.score_summary),
            .filtered = s.filtered,
            .badges = {std::move(badges)},
            .canDownload = s.can_download,
            .canDownloadSeason = s.can_download_season,
            .downloadId = stremio::qt::toQString(s.download_id),
            .downloadStatus = stremio::qt::toQString(s.download_status),
            .downloadProgress = s.download_progress,
        });
    }
    stremio::qt::CallbackAccess::onStreamsSynced(receiver, converted, stremio::qt::toStringList(providers));
}

void on_details_stream_loading_count(std::size_t receiver, std::int32_t count) {
    stremio::qt::CallbackAccess::onDetailsStreamLoadingCount(receiver, count);
}

void on_ranking_settings(std::size_t receiver, rust::Str mode, bool show_filtered) {
    stremio::qt::CallbackAccess::onRankingSettings(receiver, stremio::qt::toQString(mode), show_filtered);
}

void on_player_opening(std::size_t receiver, const PlayerOpeningData& data) {
    stremio::qt::CallbackAccess::onPlayerOpening(receiver,
                                                 stremio::qt::PlayerOpeningEntry {
                                                     .title = stremio::qt::toQString(data.title),
                                                     .streamName = stremio::qt::toQString(data.stream_name),
                                                     .isSeries = data.is_series,
                                                     .activeVideoId = stremio::qt::toQString(data.active_video_id),
                                                 });
}

void on_player_load_media(std::size_t receiver, const PlayerLoadMediaData& data) {
    QVector<stremio::qt::PlayerHttpHeaderEntry> headers;
    headers.reserve(static_cast<qsizetype>(data.http_headers.size()));
    for (const auto& header : data.http_headers) {
        headers.append(stremio::qt::PlayerHttpHeaderEntry {
            .name = stremio::qt::toQString(header.name),
            .value = stremio::qt::toQString(header.value),
        });
    }
    QVector<stremio::qt::PlayerSubtitleEntry> subtitles;
    subtitles.reserve(static_cast<qsizetype>(data.subtitles.size()));
    for (const auto& sub : data.subtitles) {
        subtitles.append(stremio::qt::PlayerSubtitleEntry {
            .id = stremio::qt::toQString(sub.id),
            .lang = stremio::qt::toQString(sub.lang),
            .label = stremio::qt::toQString(sub.label),
            .url = stremio::qt::toQString(sub.url),
            .isLocal = sub.is_local,
        });
    }
    stremio::qt::CallbackAccess::onPlayerLoadMedia(receiver,
                                                   stremio::qt::PlayerLoadMediaEntry {
                                                       .generation = data.generation,
                                                       .url = stremio::qt::toQString(data.url),
                                                       .httpHeaders = std::move(headers),
                                                       .title = stremio::qt::toQString(data.title),
                                                       .streamLabel = stremio::qt::toQString(data.stream_label),
                                                       .startOffsetSecs = data.start_offset_secs,
                                                       .isSeries = data.is_series,
                                                       .activeVideoId = stremio::qt::toQString(data.active_video_id),
                                                       .subtitles = std::move(subtitles),
                                                       .isLocal = data.is_local,
                                                   });
}

void on_player_subtitles_updated(std::size_t receiver, rust::Slice<const PlayerSubtitleData> subtitles) {
    QVector<stremio::qt::PlayerSubtitleEntry> converted;
    converted.reserve(static_cast<qsizetype>(subtitles.size()));
    for (const auto& sub : subtitles) {
        converted.append(stremio::qt::PlayerSubtitleEntry {
            .id = stremio::qt::toQString(sub.id),
            .lang = stremio::qt::toQString(sub.lang),
            .label = stremio::qt::toQString(sub.label),
            .url = stremio::qt::toQString(sub.url),
            .isLocal = sub.is_local,
        });
    }
    stremio::qt::CallbackAccess::onPlayerSubtitlesUpdated(receiver, converted);
}

void on_player_subtitle_style_synced(std::size_t receiver, const PlayerSubtitleStyleData& data) {
    stremio::qt::CallbackAccess::onPlayerSubtitleStyleSynced(
        receiver, stremio::qt::PlayerSubtitleStyleEntry {
                      .language = stremio::qt::toQString(data.language),
                      .autoSelect = data.auto_select,
                      .font = stremio::qt::toQString(data.font),
                      .sizePercent = static_cast<int>(data.size_percent),
                      .bold = data.bold,
                      .offsetPercent = static_cast<int>(data.offset_percent),
                      .assStyling = data.ass_styling,
                      .textColorHex = stremio::qt::toQString(data.text_color_hex),
                      .backgroundColorHex = stremio::qt::toQString(data.background_color_hex),
                      .outlineColorHex = stremio::qt::toQString(data.outline_color_hex),
                      .seekStepSeconds = data.seek_step_seconds,
                      .shortSeekStepSeconds = data.short_seek_step_seconds,
                      .nextVideoPopupSeconds = data.next_video_popup_seconds,
                      .audioLanguage = stremio::qt::toQString(data.audio_language),
                  });
}

void on_player_episode_summary_updated(std::size_t receiver, const PlayerEpisodeSummaryData& data) {
    stremio::qt::CallbackAccess::onPlayerEpisodeSummaryUpdated(
        receiver, stremio::qt::PlayerEpisodeSummaryEntry {
                      .hasEpisodeSelector = data.has_episode_selector,
                      .metaId = stremio::qt::toQString(data.meta_id),
                      .activeSeason = data.active_season,
                      .activeEpisodeIdx = data.active_episode_idx,
                      .activeVideoId = stremio::qt::toQString(data.active_video_id),
                      .hasNextEpisode = data.has_next_episode,
                      .nextEpisodeTitle = stremio::qt::toQString(data.next_episode_title),
                      .seriesName = stremio::qt::toQString(data.series_name),
                  });
}

void on_player_skip_segment(std::size_t receiver, bool visible, rust::Str label) {
    stremio::qt::CallbackAccess::onPlayerSkipSegment(receiver, visible, stremio::qt::toQString(label));
}

void on_player_skip_segments_updated(std::size_t receiver, rust::Slice<const PlayerSkipSegmentData> segments) {
    QVector<stremio::qt::PlayerSkipSegmentEntry> converted;
    converted.reserve(static_cast<qsizetype>(segments.size()));
    for (const auto& segment : segments) {
        converted.append(stremio::qt::PlayerSkipSegmentEntry {
            .kind = stremio::qt::toQString(segment.kind),
            .label = stremio::qt::toQString(segment.label),
            .startSecs = segment.start_secs,
            .endSecs = segment.end_secs,
        });
    }
    stremio::qt::CallbackAccess::onPlayerSkipSegmentsUpdated(receiver, converted);
}

void on_player_sleep_timer_label(std::size_t receiver, rust::Str label) {
    stremio::qt::CallbackAccess::onPlayerSleepTimerLabel(receiver, stremio::qt::toQString(label));
}

void on_player_media_command(std::size_t receiver, rust::Str command, double value) {
    stremio::qt::CallbackAccess::onPlayerMediaCommand(receiver, stremio::qt::toQString(command), value);
}

void on_player_error(std::size_t receiver, rust::Str message) {
    stremio::qt::CallbackAccess::onPlayerError(receiver, stremio::qt::toQString(message));
}

void on_player_close_requested(std::size_t receiver, bool clear_details_stream_view) {
    stremio::qt::CallbackAccess::onPlayerCloseRequested(receiver, clear_details_stream_view);
}

void on_player_episode_fallback_to_details(std::size_t receiver, std::int32_t episode_idx,
                                           bool clear_episode_selector) {
    stremio::qt::CallbackAccess::onPlayerEpisodeFallbackToDetails(receiver, episode_idx, clear_episode_selector);
}

void on_streaming_stats_updated(std::size_t receiver, bool available, rust::Str download_speed, rust::Str upload_speed,
                                std::int32_t peer_count, float stream_progress) {
    stremio::qt::CallbackAccess::onStreamingStatsUpdated(receiver, available, stremio::qt::toQString(download_speed),
                                                         stremio::qt::toQString(upload_speed), peer_count,
                                                         static_cast<double>(stream_progress));
}

void on_search_local_synced(std::size_t receiver, rust::Slice<const SearchSuggestionData> suggestions) {
    QVector<stremio::qt::SearchSuggestionEntry> converted;
    converted.reserve(static_cast<qsizetype>(suggestions.size()));
    for (const auto& s : suggestions) {
        converted.append(stremio::qt::SearchSuggestionEntry {
            .mediaId = stremio::qt::toQString(s.id),
            .mediaType = stremio::qt::toQString(s.media_type),
            .title = stremio::qt::toQString(s.title),
            .releaseInfo = stremio::qt::toQString(s.release_info),
            .posterUrl = stremio::qt::toQString(s.poster_url),
            .query = stremio::qt::toQString(s.query),
            .generation = s.generation,
        });
    }
    stremio::qt::CallbackAccess::onSearchLocalSynced(receiver, converted);
}

void on_search_submitted(std::size_t receiver, rust::Str query) {
    stremio::qt::CallbackAccess::onSearchSubmitted(receiver, stremio::qt::toQString(query));
}

void on_search_results_synced(std::size_t receiver, const SearchResultsSyncData& data) {
    stremio::qt::CallbackAccess::onSearchResultsSynced(receiver,
                                                       stremio::qt::SearchResultsSyncState {
                                                           .catalogCount = data.catalog_count,
                                                           .loading = data.loading,
                                                           .sections = stremio::qt::convertBoardSections(data.sections),
                                                       });
}

void on_search_history_synced(std::size_t receiver, rust::Slice<const SearchHistoryEntryData> entries) {
    QStringList queries;
    queries.reserve(static_cast<qsizetype>(entries.size()));
    for (const auto& entry : entries) {
        queries.append(stremio::qt::toQString(entry.query));
    }
    stremio::qt::CallbackAccess::onSearchHistorySynced(receiver, queries);
}

void on_content_settings_synced(std::size_t receiver, const BridgeContentSettingsSync& data) {
    QVector<stremio::qt::ContentSettingsItemEntry> items;
    items.reserve(static_cast<qsizetype>(data.items.size()));
    for (const auto& item : data.items) {
        items.append(stremio::qt::ContentSettingsItemEntry {
            .key = stremio::qt::toQString(item.key),
            .group = stremio::qt::toQString(item.group),
            .position = item.position,
            .visible = item.visible,
            .customTitle = stremio::qt::toQString(item.custom_title),
            .defaultTitle = stremio::qt::toQString(item.default_title),
            .effectiveTitle = stremio::qt::toQString(item.effective_title),
            .addonName = stremio::qt::toQString(item.addon_name),
            .catalogType = stremio::qt::toQString(item.catalog_type),
            .catalogId = stremio::qt::toQString(item.catalog_id),
            .transportUrl = stremio::qt::toQString(item.transport_url),
        });
    }
    stremio::qt::CallbackAccess::onContentSettingsSynced(
        receiver, stremio::qt::ContentSettingsSyncState {
                      .canCustomize = data.can_customize,
                      .authenticated = data.authenticated,
                      .targetProfileId = stremio::qt::toQString(data.target_profile_id),
                      .targetProfileName = stremio::qt::toQString(data.target_profile_name),
                      .items = std::move(items),
                      .boardTotal = data.board_total,
                      .boardVisible = data.board_visible,
                      .searchTotal = data.search_total,
                      .searchVisible = data.search_visible,
                      .streamsTotal = data.streams_total,
                      .streamsVisible = data.streams_visible,
                  });
}

void on_content_settings_sync_error(std::size_t receiver, rust::Str message) {
    stremio::qt::CallbackAccess::onContentSettingsSyncError(receiver, stremio::qt::toQString(message));
}

void on_settings_synced(std::size_t receiver, const SettingsSyncData& data) {
    stremio::qt::CallbackAccess::onSettingsSynced(
        receiver,
        stremio::qt::SettingsSyncState {
            .interfaceLanguage = stremio::qt::toQString(data.interface_language),
            .subtitlesLanguage = stremio::qt::toQString(data.subtitles_language),
            .seekDuration = data.seek_duration,
            .seekShortDuration = data.seek_short_duration,
            .nextVideoPopupDuration = data.next_video_popup_duration,
            .subtitlesSize = data.subtitles_size,
            .subtitlesOffset = data.subtitles_offset,
            .subtitlesBold = data.subtitles_bold,
            .subtitlesTextColor = QColor::fromRgba(data.subtitles_text_color),
            .subtitlesBackgroundColor = QColor::fromRgba(data.subtitles_background_color),
            .subtitlesOutlineColor = QColor::fromRgba(data.subtitles_outline_color),
            .audioLanguage = stremio::qt::toQString(data.audio_language),
            .hardwareAcceleration = data.hardware_acceleration,
            .bingeWatching = data.binge_watching,
            .discordRpcEnabled = data.discord_rpc_enabled,
            .hideSpoilers = data.hide_spoilers,
            .gamepadSupport = data.gamepad_support,
            .playInBackground = data.play_in_background,
            .pauseOnMinimize = data.pause_on_minimize,
            .quitOnClose = data.quit_on_close,
            .escExitFullscreen = data.esc_exit_fullscreen,
            .boardSpotlightEnabled = data.board_spotlight_enabled,
            .boardSpotlightShowCatalogRows = data.board_spotlight_show_catalog_rows,
            .interfaceScale = static_cast<int>(data.interface_scale),
            .userId = stremio::qt::toQString(data.user_id),
            .traktAuthenticated = data.trakt_authenticated,
            .streamingServerUrl = stremio::qt::toQString(data.streaming_server_url),
            .streamingServerUrls = stremio::qt::toStringList(data.streaming_server_urls),
            .streamingServerStatus = stremio::qt::toQString(data.streaming_server_status),
            .streamingHttpsEndpoint = stremio::qt::toQString(data.streaming_https_endpoint),
            .streamingHttpsEndpointOptions = stremio::qt::toStringList(data.streaming_https_endpoint_options),
            .streamingTranscodeProfile = stremio::qt::toQString(data.streaming_transcode_profile),
            .streamingTranscodeProfileOptions = stremio::qt::toStringList(data.streaming_transcode_profile_options),
            .streamingRemoteUrl = stremio::qt::toQString(data.streaming_remote_url),
        });
}

void on_board_catalogs_synced(std::size_t receiver, const BoardCatalogsSyncData& data) {
    QVector<stremio::qt::BoardCatalogEntry> catalogs;
    catalogs.reserve(static_cast<qsizetype>(data.catalogs.size()));
    for (const auto& entry : data.catalogs) {
        catalogs.append(stremio::qt::BoardCatalogEntry {
            .catalogId = stremio::qt::toQString(entry.id),
            .name = stremio::qt::toQString(entry.name),
            .catalogType = stremio::qt::toQString(entry.catalog_type),
            .addonName = stremio::qt::toQString(entry.addon_name),
            .addonBase = stremio::qt::toQString(entry.addon_base),
            .title = stremio::qt::toQString(entry.title),
            .selected = entry.selected,
            .selectedIndex = entry.selected_index,
            .isDefault = entry.is_default,
            .loading = entry.loading,
            .errorMessage = stremio::qt::toQString(entry.error_message),
            .previewBackgroundUrl = stremio::qt::toQString(entry.preview_background_url),
            .previewLogoUrl = stremio::qt::toQString(entry.preview_logo_url),
            .previewName = stremio::qt::toQString(entry.preview_name),
            .previewCount = entry.preview_count,
        });
    }
    stremio::qt::CallbackAccess::onBoardCatalogsSynced(
        receiver, stremio::qt::BoardCatalogsSyncState {
                      .loaded = data.loaded,
                      .loadedAll = data.loaded_all,
                      .maxCatalogs = data.max_catalogs,
                      .showCatalogRows = data.show_catalog_rows,
                      .hasCustomCatalogs = data.has_custom_catalogs,
                      .previewBackgroundUrl = stremio::qt::toQString(data.preview_background_url),
                      .previewLogoUrl = stremio::qt::toQString(data.preview_logo_url),
                      .previewName = stremio::qt::toQString(data.preview_name),
                      .previewCount = data.preview_count,
                      .catalogs = std::move(catalogs),
                  });
}

void on_settings_bootstrapped(std::size_t receiver, const SettingsBootstrapData& data) {
    stremio::qt::CallbackAccess::onSettingsBootstrapped(
        receiver, stremio::qt::SettingsBootstrapState {
                      .interfaceLanguageOptions = stremio::qt::toStringList(data.interface_language_options),
                      .tidbShowIntro = data.tidb_show_intro,
                      .tidbShowRecap = data.tidb_show_recap,
                      .tidbShowCredits = data.tidb_show_credits,
                      .tidbShowPreview = data.tidb_show_preview,
                      .customTitlebar = data.custom_titlebar,
                      .appVersion = stremio::qt::toQString(data.app_version),
                      .buildVersion = stremio::qt::toQString(data.build_version),
                  });
}

void on_streaming_server_config_updated(std::size_t receiver, const StreamingServerConfigData& data) {
    stremio::qt::CallbackAccess::onStreamingServerConfigUpdated(
        receiver, stremio::qt::StreamingServerConfigState {
                      .cacheSize = stremio::qt::toQString(data.cache_size),
                      .cacheRoot = stremio::qt::toQString(data.cache_root),
                      .seeding = data.seeding,
                      .dht = data.dht,
                      .pex = data.pex,
                      .lsd = data.lsd,
                      .serverVersion = stremio::qt::toQString(data.server_version),
                      .torrentProfile = stremio::qt::toQString(data.torrent_profile),
                      .proxyStreamsEnabled = data.proxy_streams_enabled,
                      .btEncryptionMode = stremio::qt::toQString(data.bt_encryption_mode),
                      .btAnonymousMode = data.bt_anonymous_mode,
                      .btAllowMultipleConnectionsPerIp = data.bt_allow_multiple_connections_per_ip,
                      .btValidateHttpsTrackers = data.bt_validate_https_trackers,
                      .btSsrfMitigation = data.bt_ssrf_mitigation,
                      .btProxyType = stremio::qt::toQString(data.bt_proxy_type),
                      .btProxyHost = stremio::qt::toQString(data.bt_proxy_host),
                      .btProxyPort = data.bt_proxy_port,
                      .btProxyUsername = stremio::qt::toQString(data.bt_proxy_username),
                      .btProxyPassword = stremio::qt::toQString(data.bt_proxy_password),
                      .btProxyHostnames = data.bt_proxy_hostnames,
                      .btProxyPeerConnections = data.bt_proxy_peer_connections,
                      .btProxyTrackerConnections = data.bt_proxy_tracker_connections,
                      .btProxySendHostInConnect = data.bt_proxy_send_host_in_connect,
                  });
}

void on_tidb_settings_updated(std::size_t receiver, const TidbSettingsData& data) {
    stremio::qt::CallbackAccess::onTidbSettingsUpdated(receiver, stremio::qt::TidbSettingsState {
                                                                     .hasApiKey = data.has_api_key,
                                                                     .showIntro = data.show_intro,
                                                                     .showRecap = data.show_recap,
                                                                     .showCredits = data.show_credits,
                                                                     .showPreview = data.show_preview,
                                                                 });
}

void on_video_engine_settings_updated(std::size_t receiver, const VideoEngineSettingsData& data) {
    stremio::qt::CallbackAccess::onVideoEngineSettingsUpdated(
        receiver, stremio::qt::VideoEngineSettingsState {
                      .videoRenderer = stremio::qt::toQString(data.video_renderer),
                      .hwdecOverride = stremio::qt::toQString(data.hwdec_override),
                      .interpolationMode = stremio::qt::toQString(data.interpolation_mode),
                      .toneMapping = stremio::qt::toQString(data.tone_mapping),
                      .targetPeak = stremio::qt::toQString(data.target_peak),
                      .debandPreset = stremio::qt::toQString(data.deband_preset),
                      .deinterlaceMode = stremio::qt::toQString(data.deinterlace_mode),
                      .scalingProfile = stremio::qt::toQString(data.scaling_profile),
                      .audioDevice = stremio::qt::toQString(data.audio_device),
                      .audioPassthroughCodecs = stremio::qt::toStringList(data.audio_passthrough_codecs),
                      .audioChannels = stremio::qt::toQString(data.audio_channels),
                      .audioLoudnessPreset = stremio::qt::toQString(data.audio_loudness_preset),
                      .subAssOverride = stremio::qt::toQString(data.sub_ass_override),
                      .subHdrPeak = stremio::qt::toQString(data.sub_hdr_peak),
                      .cachePreset = stremio::qt::toQString(data.cache_preset),
                      .seekPrecision = stremio::qt::toQString(data.seek_precision),
                      .screenshotFormat = stremio::qt::toQString(data.screenshot_format),
                      .customShaderPaths = stremio::qt::toStringList(data.custom_shader_paths),
                      .advancedMpvOptions = stremio::qt::toStringList(data.advanced_mpv_options),
                      .motionStrength = data.motion_strength,
                      .secondarySubScale = data.secondary_sub_scale,
                      .volumeMax = data.volume_max,
                      .displayResampleSync = data.display_resample_sync,
                      .dvP7ElFallback = data.dv_p7_el_fallback,
                      .audioPassthroughEnabled = data.audio_passthrough_enabled,
                      .audioNormalizeDownmix = data.audio_normalize_downmix,
                      .audioPitchCorrection = data.audio_pitch_correction,
                      .secondarySubPos = data.secondary_sub_pos,
                      .subFixTiming = data.sub_fix_timing,
                  });
}

void on_torrent_cache_size(std::size_t receiver, rust::Str cache_size) {
    stremio::qt::CallbackAccess::onTorrentCacheSize(receiver, stremio::qt::toQString(cache_size));
}

void on_streaming_logs_text(std::size_t receiver, rust::Str logs_text) {
    stremio::qt::CallbackAccess::onStreamingLogsText(receiver, stremio::qt::toQString(logs_text));
}

void on_addons_synced(std::size_t receiver, const AddonsSyncData& data) {
    const rust::Slice<const AddonItemData> itemsSlice(data.items.data(), data.items.size());
    stremio::qt::CallbackAccess::onAddonsSynced(receiver, stremio::qt::AddonsSyncState {
                                                              .hasNextPage = data.has_next_page,
                                                              .items = stremio::qt::convertAddonItems(itemsSlice),
                                                          });
}

void on_addon_details_synced(std::size_t receiver, const AddonDetailsSyncData& data) {
    stremio::qt::CallbackAccess::onAddonDetailsSynced(receiver,
                                                      stremio::qt::AddonDetailsSyncState {
                                                          .loading = data.loading,
                                                          .error = stremio::qt::toQString(data.error),
                                                          .hasAddon = data.has_addon,
                                                          .addon = stremio::qt::convertAddonItem(data.addon),
                                                          .configurable = data.configurable,
                                                          .configurationRequired = data.configuration_required,
                                                      });
}

void on_open_addon_details(std::size_t receiver, rust::Str transport_url) {
    stremio::qt::CallbackAccess::onOpenAddonDetails(receiver, stremio::qt::toQString(transport_url));
}

void on_community_addons_loading(std::size_t receiver) {
    stremio::qt::CallbackAccess::onCommunityAddonsLoading(receiver);
}

void on_community_addons_loaded(std::size_t receiver, rust::Slice<const AddonItemData> items, bool has_next_page,
                                bool append, std::uint64_t revision) {
    stremio::qt::CallbackAccess::onCommunityAddonsLoaded(receiver, stremio::qt::convertAddonItems(items), has_next_page,
                                                         append, revision);
}

void on_community_addons_unavailable(std::size_t receiver, rust::Str message, std::uint64_t revision) {
    stremio::qt::CallbackAccess::onCommunityAddonsUnavailable(receiver, stremio::qt::toQString(message), revision);
}

void on_community_adult_unlocked(std::size_t receiver) {
    stremio::qt::CallbackAccess::onCommunityAdultUnlocked(receiver);
}

void on_downloads_synced(std::size_t receiver, const DownloadsSyncData& data) {
    QVector<stremio::qt::DownloadTitleEntry> titles;
    titles.reserve(static_cast<qsizetype>(data.titles.size()));
    for (const auto& t : data.titles) {
        QList<stremio::qt::DownloadItemEntry> items;
        items.reserve(static_cast<qsizetype>(t.items.size()));
        for (const auto& item : t.items) {
            const QString thumbUrl = stremio::qt::toQString(item.thumbnail_url);
            items.append(stremio::qt::DownloadItemEntry {
                .id = stremio::qt::toQString(item.id),
                .metaId = stremio::qt::toQString(item.meta_id),
                .videoId = stremio::qt::toQString(item.video_id),
                .mediaType = stremio::qt::toQString(item.media_type),
                .title = stremio::qt::toQString(item.title),
                .episodeTitle = stremio::qt::toQString(item.episode_title),
                .season = item.season,
                .episode = item.episode,
                .fileName = stremio::qt::toQString(item.file_name),
                .thumbnailUrl = thumbUrl,
                .thumbnailSource = stremio::qt::encodeMediaImageUrl(thumbUrl),
                .status = stremio::qt::toQString(item.status),
                .queueReason = stremio::qt::toQString(item.queue_reason),
                .progress = static_cast<double>(item.progress),
                .totalBytes = static_cast<double>(item.total_bytes),
                .downloadedBytes = static_cast<double>(item.downloaded_bytes),
                .speedBytesPerSec = static_cast<double>(item.speed_bytes_per_sec),
                .error = stremio::qt::toQString(item.error),
                .createdAtMs = item.created_at_ms,
                .watched = item.watched,
                .playbackProgress = static_cast<double>(item.playback_progress),
                .playbackTimeLeftMs = static_cast<double>(item.playback_time_left_ms),
                .subtitleLanguages = stremio::qt::toStringList(item.subtitle_languages),
                .audioLanguages = stremio::qt::toStringList(item.audio_languages),
                .tracksProbed = item.tracks_probed,
                .missingPreferredAudio = item.missing_preferred_audio,
                .missingPreferredSubtitle = item.missing_preferred_subtitle,
                .failedAssetCount = static_cast<int>(item.failed_asset_count),
                .fileAvailable = item.file_available,
                .driveAvailable = item.drive_available,
                .canPlay = item.can_play,
                .isOwnProfile = item.is_own_profile,
            });
        }
        const QString posterUrl = stremio::qt::toQString(t.poster_url);
        titles.append(stremio::qt::DownloadTitleEntry {
            .key = stremio::qt::toQString(t.key),
            .metaId = stremio::qt::toQString(t.meta_id),
            .mediaType = stremio::qt::toQString(t.media_type),
            .title = stremio::qt::toQString(t.title),
            .posterUrl = posterUrl,
            .posterSource = stremio::qt::encodeMediaImageUrl(posterUrl),
            .backgroundUrl = stremio::qt::toQString(t.background_url),
            .ownerProfileId = stremio::qt::toQString(t.owner_profile_id),
            .isOwnProfile = t.is_own_profile,
            .isIndividualFiles = t.is_individual_files,
            .totalBytes = static_cast<double>(t.total_bytes),
            .downloadedBytes = static_cast<double>(t.downloaded_bytes),
            .aggregateStatus = stremio::qt::toQString(t.aggregate_status),
            .aggregateProgress = static_cast<double>(t.aggregate_progress),
            .finishedCount = static_cast<int>(t.finished_count),
            .items = {std::move(items)},
        });
    }
    stremio::qt::CallbackAccess::onDownloadsSynced(
        receiver, stremio::qt::DownloadsSyncState {
                      .loaded = data.loaded,
                      .failed = data.failed,
                      .authenticated = data.authenticated,
                      .canAdd = data.can_add,
                      .serverMismatch = data.server_mismatch,
                      .isOnline = data.is_online,
                      .activeCount = static_cast<int>(data.active_count),
                      .totalSpeedBytesPerSec = static_cast<double>(data.total_speed_bytes_per_sec),
                      .diskUsage =
                          stremio::qt::DownloadsDiskUsageEntry {
                              .mediaBytes = static_cast<double>(data.disk_usage.media_bytes),
                              .assetBytes = static_cast<double>(data.disk_usage.asset_bytes),
                              .reservedBytes = static_cast<double>(data.disk_usage.reserved_bytes),
                              .availableBytes = static_cast<double>(data.disk_usage.available_bytes),
                              .availableKnown = data.disk_usage.available_known,
                              .driveAvailable = data.disk_usage.drive_available,
                              .downloadCount = static_cast<int>(data.disk_usage.download_count),
                          },
                      .titles = std::move(titles),
                  });
}

void on_download_progress_updated(std::size_t receiver, const DownloadProgressPatchData& data) {
    stremio::qt::CallbackAccess::onDownloadProgressUpdated(
        receiver, stremio::qt::DownloadProgressPatchEntry {
                      .id = stremio::qt::toQString(data.id),
                      .status = stremio::qt::toQString(data.status),
                      .queueReason = stremio::qt::toQString(data.queue_reason),
                      .progress = static_cast<double>(data.progress),
                      .downloadedBytes = static_cast<double>(data.downloaded_bytes),
                      .totalBytes = static_cast<double>(data.total_bytes),
                      .speedBytesPerSec = static_cast<double>(data.speed_bytes_per_sec),
                  });
}

void on_download_estimate_updated(std::size_t receiver, const DownloadEstimateData& data) {
    stremio::qt::CallbackAccess::onDownloadEstimateUpdated(
        receiver, stremio::qt::DownloadEstimateEntry {
                      .selectionId = stremio::qt::toQString(data.selection_id),
                      .totalBytes = static_cast<double>(data.total_bytes),
                      .cachedBytes = static_cast<double>(data.cached_bytes),
                      .remainingNetworkBytes = static_cast<double>(data.remaining_network_bytes),
                      .requiredDestinationBytes = static_cast<double>(data.required_destination_bytes),
                      .availableBytes = static_cast<double>(data.available_bytes),
                      .availableKnown = data.available_known,
                      .hasEnoughSpace = data.has_enough_space,
                      .error = stremio::qt::toQString(data.error),
                  });
}

void on_download_toast(std::size_t receiver, const DownloadToastData& data) {
    stremio::qt::CallbackAccess::onDownloadToast(receiver, stremio::qt::DownloadToastEntry {
                                                               .message = stremio::qt::toQString(data.message),
                                                               .isError = data.is_error,
                                                               .undoIds = stremio::qt::toStringList(data.undo_ids),
                                                               .undoTimeoutMs = static_cast<int>(data.undo_timeout_ms),
                                                           });
}

void on_search_downloads_synced(std::size_t receiver, rust::Slice<const SearchDownloadData> items) {
    QVector<stremio::qt::SearchDownloadEntry> out;
    out.reserve(static_cast<qsizetype>(items.size()));
    for (const auto& item : items) {
        const QString posterUrl = stremio::qt::toQString(item.poster_url);
        out.append(stremio::qt::SearchDownloadEntry {
            .downloadId = stremio::qt::toQString(item.download_id),
            .metaId = stremio::qt::toQString(item.meta_id),
            .mediaType = stremio::qt::toQString(item.media_type),
            .videoId = stremio::qt::toQString(item.video_id),
            .title = stremio::qt::toQString(item.title),
            .subtitle = stremio::qt::toQString(item.subtitle),
            .posterUrl = posterUrl,
            .posterSource = stremio::qt::encodeMediaImageUrl(posterUrl),
            .status = stremio::qt::toQString(item.status),
        });
    }
    stremio::qt::CallbackAccess::onSearchDownloadsSynced(receiver, out);
}

void on_player_download_state_updated(std::size_t receiver, rust::Str download_id, rust::Str status, float progress,
                                      bool can_download, bool is_local_playback) {
    stremio::qt::CallbackAccess::onPlayerDownloadStateUpdated(
        receiver, stremio::qt::toQString(download_id), stremio::qt::toQString(status), static_cast<double>(progress),
        can_download, is_local_playback);
}

void on_downloads_active_count_changed(std::size_t receiver, std::uint32_t count) {
    stremio::qt::CallbackAccess::onDownloadsActiveCountChanged(receiver, static_cast<int>(count));
}

void on_image_fetched(std::size_t receiver, const ImageResultData& result) {
    const QByteArray data(reinterpret_cast<const char*>(result.data.data()),
                          static_cast<qsizetype>(result.data.size()));
    stremio::qt::CallbackAccess::onImageFetched(receiver, result.request_id, result.ok, result.encoded, result.width,
                                                result.height, data, stremio::qt::toQString(result.error));
}

} // namespace stremio::bridge
