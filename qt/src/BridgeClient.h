#pragma once

#include "BridgeTypes.h"

#include <QImage>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVector>
#include <QtQml/qqmlregistration.h>

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>

namespace stremio::bridge {
struct SessionHandle;
} // namespace stremio::bridge

namespace stremio::qt {

class StremioImageProvider;

class BridgeClient : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(QString bridgeVersion READ bridgeVersion CONSTANT FINAL)
    Q_PROPERTY(QString rustTarget READ rustTarget CONSTANT FINAL)
    Q_PROPERTY(QString greeting READ greeting CONSTANT FINAL)
    Q_PROPERTY(QString lastPong READ lastPong NOTIFY lastPongChanged FINAL)
    Q_PROPERTY(bool loading READ loading NOTIFY loadingChanged FINAL)
    Q_PROPERTY(bool loadingUiThreadVerified READ loadingUiThreadVerified NOTIFY loadingChanged FINAL)
    Q_PROPERTY(bool sessionReady READ sessionReady NOTIFY sessionStateChanged FINAL)
    Q_PROPERTY(bool sessionShutDown READ sessionShutDown NOTIFY sessionStateChanged FINAL)
    Q_PROPERTY(QString sessionStatus READ sessionStatus NOTIFY sessionStateChanged FINAL)
    Q_PROPERTY(QString sessionError READ sessionError NOTIFY sessionStateChanged FINAL)
    Q_PROPERTY(bool sessionErrorIsDataFolderFailure READ sessionErrorIsDataFolderFailure NOTIFY
               sessionStateChanged FINAL)
    Q_PROPERTY(bool sessionErrorIsStreamingServerBindFailure READ
               sessionErrorIsStreamingServerBindFailure NOTIFY sessionStateChanged FINAL)
    Q_PROPERTY(QString globalError READ globalError NOTIFY globalErrorChanged FINAL)
    Q_PROPERTY(QString serverUrl READ serverUrl NOTIFY serverStatusChanged FINAL)
    Q_PROPERTY(QString serverStatus READ serverStatus NOTIFY serverStatusChanged FINAL)

public:
    explicit BridgeClient(QObject* parent = nullptr);
    ~BridgeClient() override;

    QString bridgeVersion() const;
    QString rustTarget() const;
    QString greeting() const;
    QString lastPong() const;
    bool loading() const;
    bool loadingUiThreadVerified() const;
    bool sessionReady() const;
    bool sessionShutDown() const;
    QString sessionStatus() const;
    QString sessionError() const;
    bool sessionErrorIsDataFolderFailure() const;
    bool sessionErrorIsStreamingServerBindFailure() const;
    QString globalError() const;
    QString serverUrl() const;
    QString serverStatus() const;

    Q_INVOKABLE QString ping(const QString& message);
    Q_INVOKABLE void startSession();
    Q_INVOKABLE void shutdownSession();
    Q_INVOKABLE void clearGlobalError();
    Q_INVOKABLE void openExternalUrl(const QString& url);
    Q_INVOKABLE bool setLogLevel(const QString& spec);
    Q_INVOKABLE QString logLevelSpec() const;
    Q_INVOKABLE void playClipboardUrl();
    Q_INVOKABLE void dispatchFocusSync();
    Q_INVOKABLE void syncNow();

    // Internal C++ collaboration APIs for sibling controllers and providers.
    void setImageProvider(StremioImageProvider* provider);
    bool requestImageAsync(std::uint64_t requestId, const QString& url, int maxWidth, int maxHeight,
                           bool qtSupportsWebp);
    void cancelImageAsync(std::uint64_t requestId);
    bool withSession(const std::function<void(const stremio::bridge::SessionHandle&)>& action) const;
    bool withActiveSession(const std::function<void(const stremio::bridge::SessionHandle&)>& action) const;
    // Test seam: makes withActiveSession report success without a
    // live Rust session, so dispatch-success paths can be exercised
    // deterministically in unit tests.
    void setForcedDispatchResultForTest(bool result);
    // Test seam: the live callback receiver token, so tests can call the
    // Rust->C++ `on_*` callbacks directly (with real, bogus, and dead
    // tokens) instead of bypassing the conversion layer by emitting
    // BridgeClient signals.
    std::size_t callbackTokenForTest() const;
    // Test seams: drive the Rust->C++ state handlers directly so
    // replay-cache lifecycles (populate -> logout -> controller
    // created later) can be exercised without a live session.
    void simulateRustRankingSettingsForTest(const QString& mode, bool showFiltered) {
        handleRustRankingSettings(mode, showFiltered);
    }
    void simulateRustCloudProfilesForTest(const CloudProfilesState& state) { handleRustCloudProfilesUpdated(state); }
    void simulateRustLoggedOutForTest() { handleRustLoggedOut(); }
    bool copyTextToClipboard(const QString& text) const;

    void replayProfilesState() const;
    void replayAuthState() const;
    void replayNavigationState() const;
    std::optional<NavigationSnapshotState> lastNavigation() const;
    void replayBoardState() const;
    void replayDiscoverState() const;
    void replayLibraryState() const;
    void replayCalendarState() const;
    void replayDetailsState() const;
    void replaySearchState() const;
    void replayAddonsState() const;
    void replayContentSettingsState() const;
    void replaySettingsState() const;
    void replayBoardCatalogsState() const;
    void replayDownloadsState() const;

signals:
    void lastPongChanged();
    void loadingChanged();
    void sessionStateChanged();
    void globalErrorChanged();
    void serverStatusChanged();
    void showWindowRequested();

    // Forwarded Rust events consumed by focused controllers/models.
    void cloudProfilesUpdated(const stremio::qt::CloudProfilesState& state);
    void addonPermissionsUpdated(bool addonsLocked, bool canManageAddons);
    void profilePickerStateUpdated(bool open, bool locked, const QString& error);
    void profileManagerMessageReceived(const QString& message);
    void profileManagerOperationCompleted();
    void accountImported(std::uint64_t libraryItemsImported, std::uint64_t addonsImported,
                         std::uint64_t libraryItemsSkipped, std::uint64_t addonsSkipped);
    void profileSwitchedCleanup();

    void authUpdated(const stremio::qt::AuthState& state);
    void authLoadingChanged(bool loading);
    void authErrorReceived(const QString& error);
    void guestLoginActivated();
    void loggedOut();
    void dataExportSynced(bool loading, int state, const QString& detail);

    void navigationChanged(const stremio::qt::NavigationSnapshotState& state);
    void selectTabRequested(int tab);

    void boardSynced(const stremio::qt::BoardSyncState& state);

    void discoverSynced(const stremio::qt::DiscoverSyncState& state);
    void discoverHasNextPageChanged(bool hasNextPage);
    void discoverResetScroll();

    void librarySynced(const stremio::qt::LibrarySyncState& state);
    void libraryMetaUpdated(bool hasNextPage, bool authenticated);
    void libraryContinueWatchingModeChanged(bool enabled);
    void libraryResetScroll();
    void selectLibraryContinueWatchingRequested();

    void calendarLoadingChanged(bool loading);
    void calendarSynced(const stremio::qt::CalendarSyncState& state);

    void detailsLoadingChanged(bool loading);
    void detailsSynced(const stremio::qt::DetailsSyncState& state);
    void detailsUserRatingUpdated(const stremio::qt::DetailsUserRatingState& rating);
    void detailsLibraryFlagsUpdated(bool isInLibrary, bool isWatched, bool notificationsEnabled);
    void detailsActiveSeasonChanged(int season);
    void detailsTrailerIdUpdated(const QString& selectionId);
    void streamsSynced(const QVector<stremio::qt::StreamEntry>& streams, const QStringList& providers);
    void detailsStreamLoadingCountChanged(int count);
    void rankingSettingsUpdated(const QString& mode, bool showFiltered);
    void playerOpening(const stremio::qt::PlayerOpeningEntry& data);
    void playerLoadMedia(const stremio::qt::PlayerLoadMediaEntry& data);
    void playerSubtitlesUpdated(const QVector<stremio::qt::PlayerSubtitleEntry>& subtitles);
    void playerSubtitleStyleSynced(const stremio::qt::PlayerSubtitleStyleEntry& data);
    void playerEpisodeSummaryUpdated(const stremio::qt::PlayerEpisodeSummaryEntry& data);
    void playerSkipSegmentUpdated(bool visible, const QString& label);
    void playerSkipSegmentsUpdated(const QVector<stremio::qt::PlayerSkipSegmentEntry>& segments);
    void playerSleepTimerLabelUpdated(const QString& label);
    void playerMediaCommandReceived(const QString& command, double value);
    void playerErrorReceived(const QString& message);
    void playerCloseRequested(bool clearDetailsStreamView);
    void playerEpisodeFallbackToDetails(int episodeIdx, bool clearEpisodeSelector);
    void streamingStatsUpdated(bool available, const QString& downloadSpeed, const QString& uploadSpeed, int peerCount,
                               double streamProgress);

    void searchLocalSynced(const QVector<stremio::qt::SearchSuggestionEntry>& suggestions);
    void searchSubmitted(const QString& query);
    void searchResultsSynced(const stremio::qt::SearchResultsSyncState& state);
    void searchHistorySynced(const QStringList& queries);

    void contentSettingsSynced(const stremio::qt::ContentSettingsSyncState& state);
    void contentSettingsSyncError(const QString& message);

    void settingsSynced(const stremio::qt::SettingsSyncState& state);
    void boardCatalogsSynced(const stremio::qt::BoardCatalogsSyncState& state);
    void settingsBootstrapped(const stremio::qt::SettingsBootstrapState& state);
    void streamingServerConfigUpdated(const stremio::qt::StreamingServerConfigState& state);
    void tidbSettingsUpdated(const stremio::qt::TidbSettingsState& state);
    void videoEngineSettingsUpdated(const stremio::qt::VideoEngineSettingsState& state);
    void torrentCacheSizeUpdated(const QString& cacheSize);
    void streamingLogsTextUpdated(const QString& logsText);

    void addonsSynced(const stremio::qt::AddonsSyncState& state);
    void addonDetailsSynced(const stremio::qt::AddonDetailsSyncState& state);
    void openAddonDetailsRequested(const QString& transportUrl);
    void communityAddonsLoading();
    void communityAddonsLoaded(const QVector<stremio::qt::AddonItemEntry>& items, bool hasNextPage, bool append,
                               std::uint64_t revision);
    void communityAddonsUnavailable(const QString& message, std::uint64_t revision);
    void communityAdultUnlocked();

    void downloadsSynced(const stremio::qt::DownloadsSyncState& state);
    void downloadProgressUpdated(const stremio::qt::DownloadProgressPatchEntry& patch);
    void downloadEstimateUpdated(const stremio::qt::DownloadEstimateEntry& estimate);
    void downloadToastReceived(const stremio::qt::DownloadToastEntry& toast);
    void searchDownloadsSynced(const QVector<stremio::qt::SearchDownloadEntry>& items);
    void playerDownloadStateUpdated(const QString& downloadId, const QString& status, double progress, bool canDownload,
                                    bool isLocalPlayback);
    void downloadsActiveCountChanged(int count);

private:
    void handleRustLoading(bool loading);
    void handleRustSessionStarted(bool ok, const QString& error);
    void handleRustQuit();
    void handleRustShowWindow();
    void handleRustErrorMessage(const QString& message, bool isCoreError);
    void handleRustServerStatus(const QString& url, const QString& status);
    void handleRustProfileSwitchedCleanup();
    void handleRustSelectTab(int tab);
    void handleRustCloudProfilesUpdated(const CloudProfilesState& state);
    void handleRustAddonPermissionsUpdated(bool addonsLocked, bool canManageAddons);
    void handleRustProfilePickerState(bool open, bool locked, const QString& error);
    void handleRustProfileManagerMessage(const QString& message);
    void handleRustProfileManagerCompleted();
    void handleRustAccountImported(std::uint64_t libraryItemsImported, std::uint64_t addonsImported,
                                   std::uint64_t libraryItemsSkipped, std::uint64_t addonsSkipped);
    void handleRustAuthUpdated(const AuthState& state);
    void handleRustAuthLoading(bool loading);
    void handleRustAuthError(const QString& error);
    void handleRustGuestLogin();
    void handleRustLoggedOut();
    void handleRustDataExportSynced(bool loading, int state, const QString& detail);
    void handleRustNavigationChanged(const NavigationSnapshotState& state);
    void handleRustBoardSynced(const BoardSyncState& state);
    void handleRustDiscoverSynced(const DiscoverSyncState& state);
    void handleRustDiscoverHasNextPage(bool hasNextPage);
    void handleRustDiscoverResetScroll();
    void handleRustLibrarySynced(const LibrarySyncState& state);
    void handleRustLibraryMeta(bool hasNextPage, bool authenticated);
    void handleRustLibraryContinueWatchingMode(bool enabled);
    void handleRustLibraryResetScroll();
    void handleRustSelectLibraryContinueWatching();
    void handleRustCalendarLoading(bool loading);
    void handleRustCalendarSynced(const CalendarSyncState& state);
    void handleRustDetailsLoading(bool loading);
    void handleRustDetailsSynced(const DetailsSyncState& state);
    void handleRustDetailsUserRating(const DetailsUserRatingState& rating);
    void handleRustDetailsLibraryFlags(bool isInLibrary, bool isWatched, bool notificationsEnabled);
    void handleRustDetailsActiveSeason(int season);
    void handleRustDetailsTrailerId(const QString& selectionId);
    void handleRustStreamsSynced(const QVector<StreamEntry>& streams, const QStringList& providers);
    void handleRustDetailsStreamLoadingCount(int count);
    void handleRustRankingSettings(const QString& mode, bool showFiltered);
    void handleRustPlayerOpening(const PlayerOpeningEntry& data);
    void handleRustPlayerLoadMedia(const PlayerLoadMediaEntry& data);
    void handleRustPlayerSubtitlesUpdated(const QVector<PlayerSubtitleEntry>& subtitles);
    void handleRustPlayerSubtitleStyleSynced(const PlayerSubtitleStyleEntry& data);
    void handleRustPlayerEpisodeSummaryUpdated(const PlayerEpisodeSummaryEntry& data);
    void handleRustPlayerSkipSegment(bool visible, const QString& label);
    void handleRustPlayerSkipSegmentsUpdated(const QVector<PlayerSkipSegmentEntry>& segments);
    void handleRustPlayerSleepTimerLabel(const QString& label);
    void handleRustPlayerMediaCommand(const QString& command, double value);
    void handleRustPlayerError(const QString& message);
    void handleRustPlayerCloseRequested(bool clearDetailsStreamView);
    void handleRustPlayerEpisodeFallbackToDetails(int episodeIdx, bool clearEpisodeSelector);
    void handleRustStreamingStatsUpdated(bool available, const QString& downloadSpeed, const QString& uploadSpeed,
                                         int peerCount, double streamProgress);
    void handleRustSearchLocalSynced(const QVector<SearchSuggestionEntry>& suggestions);
    void handleRustSearchSubmitted(const QString& query);
    void handleRustSearchResultsSynced(const SearchResultsSyncState& state);
    void handleRustSearchHistorySynced(const QStringList& queries);
    void handleRustContentSettingsSynced(const ContentSettingsSyncState& state);
    void handleRustContentSettingsSyncError(const QString& message);
    void handleRustSettingsSynced(const SettingsSyncState& state);
    void handleRustBoardCatalogsSynced(const BoardCatalogsSyncState& state);
    void handleRustSettingsBootstrapped(const SettingsBootstrapState& state);
    void handleRustStreamingServerConfigUpdated(const StreamingServerConfigState& state);
    void handleRustTidbSettingsUpdated(const TidbSettingsState& state);
    void handleRustVideoEngineSettingsUpdated(const VideoEngineSettingsState& state);
    void handleRustTorrentCacheSize(const QString& cacheSize);
    void handleRustStreamingLogsText(const QString& logsText);
    void handleRustAddonsSynced(const AddonsSyncState& state);
    void handleRustAddonDetailsSynced(const AddonDetailsSyncState& state);
    void handleRustOpenAddonDetails(const QString& transportUrl);
    void handleRustCommunityAddonsLoading();
    void handleRustCommunityAddonsLoaded(const QVector<AddonItemEntry>& items, bool hasNextPage, bool append,
                                         std::uint64_t revision);
    void handleRustCommunityAddonsUnavailable(const QString& message, std::uint64_t revision);
    void handleRustCommunityAdultUnlocked();
    void handleRustDownloadsSynced(const DownloadsSyncState& state);
    void handleRustDownloadProgressUpdated(const DownloadProgressPatchEntry& patch);
    void handleRustDownloadEstimateUpdated(const DownloadEstimateEntry& estimate);
    void handleRustDownloadToast(const DownloadToastEntry& toast);
    void handleRustSearchDownloadsSynced(const QVector<SearchDownloadEntry>& items);
    void handleRustPlayerDownloadStateUpdated(const QString& downloadId, const QString& status, double progress,
                                              bool canDownload, bool isLocalPlayback);
    void handleRustDownloadsActiveCountChanged(int count);
    void handleRustImageFetched(std::uint64_t requestId, bool ok, bool encoded, std::uint32_t width,
                                std::uint32_t height, const QByteArray& data, const QString& error);

    struct Impl;
    std::unique_ptr<Impl> m_impl;

    QString m_bridgeVersion;
    QString m_rustTarget;
    QString m_greeting;
    QString m_lastPong;
    bool m_loading = true;
    bool m_loadingUiThreadVerified = false;
    bool m_sessionReady = false;
    bool m_forcedDispatchResultForTest = false;
    bool m_sessionShutDown = false;
    // Guarded by m_impl->sessionMutex: set before startSession emits
    // state signals, so a direct-connected reentrant start/shutdown
    // handler cannot slip past the "no session yet" check.
    bool m_sessionStarting = false;
    bool m_startCancelled = false;
    // Retained across sessions so each fresh callback gate can be
    // initialized with the provider the app registered.
    StremioImageProvider* m_imageProvider = nullptr;
    QString m_sessionStatus;
    QString m_sessionError;
    QString m_globalError;
    QString m_serverUrl;
    QString m_serverStatus;

    friend struct CallbackAccess;
};

} // namespace stremio::qt
