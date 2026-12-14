#pragma once

#include <QImage>
#include <QMetaType>
#include <QString>
#include <QStringList>
#include <QVector>

#include <cstdint>

namespace stremio::qt {

struct ProfileEntry {
    QString id;
    QString name;
    bool hasPin = false;
    bool canManageAddons = true;
    bool locked = false;
    int avatar = 0;
    QString gravatar;
    bool isMaster = false;
    bool selected = false;
};

struct CloudProfilesState {
    QVector<ProfileEntry> profiles;
    bool isMasterAccount = false;
    bool canManageProfiles = false;
    quint32 maxProfiles = 0;
    QString activeProfileId;
    bool addonsLocked = false;
    bool canManageAddons = true;
    quint32 profileLockTimeoutMs = 0;
    bool canEditProfileLockTimeout = false;
    bool idleLockEligible = false;
    qint64 profileLockLastActivityMs = 0;
};

struct AuthState {
    bool authenticated = false;
    bool guest = false;
    QString email;
    QString avatarLetter;
    QString avatarUrl;
};

struct NavigationSnapshotState {
    int activeTab = 0;
    bool showDetails = false;
    bool showPlayer = false;
    bool showAddonDetails = false;
    bool canGoBack = false;
    bool canGoForward = false;
    QString searchQuery;
    QString discoverPreviewId;
    QString detailsMediaId;
    std::uint64_t revision = 0;
};

struct MediaCardEntry {
    QString mediaId;
    QString mediaType;
    QString videoId;
    QString title;
    QString posterUrl;
    QString description;
    bool showCheckmark = false;
    bool showProgress = false;
    float progressValue = 0.0F;
    int newVideos = 0;
    bool canPlay = false;
    // Cached encoded poster source, recomputed only when `posterUrl`
    // changes: `data()` otherwise re-encodes (trim + UTF-8 + Base64)
    // on every delegate fetch and dataChanged round. Cache fields sit
    // at the struct end and are excluded from the models' explicit
    // field-equality helpers.
    mutable QString posterSourceFor {};
    mutable QString posterSource {};
};

struct BoardSectionEntry {
    QString title;
    QString rType;
    QString catalogId;
    QString addonBase;
    int catalogIndex = 0;
    bool loading = false;
    QString errorMessage;
    QVector<MediaCardEntry> items;
    bool isContinueWatching = false;
    QString posterShape;
    bool hasNextPage = false;
    bool loadingNextPage = false;
};

struct SpotlightItemEntry {
    QString mediaId;
    QString mediaType;
    QString videoId;
    QString title;
    QString logoUrl;
    QString backgroundUrl;
    QString posterUrl;
    QString description;
    QString releaseInfo;
    QString runtime;
    QString imdbRating;
    QStringList genres;
    bool inLibrary = false;
    bool watched = false;
    bool hasTrailer = false;
    // Cached encoded sources + joined genres (see MediaCardEntry).
    mutable QString logoSourceFor {};
    mutable QString logoSource {};
    mutable QString backgroundSourceFor {};
    mutable QString backgroundSource {};
    mutable QString posterSourceFor {};
    mutable QString posterSource {};
    mutable QStringList genresTextFor {};
    mutable QString genresText {};
};

struct BoardSyncState {
    bool firstSyncComplete = false;
    bool showServerWarning = false;
    bool spotlightEnabled = false;
    bool spotlightLoading = false;
    QVector<SpotlightItemEntry> spotlight;
    QVector<MediaCardEntry> continueWatching;
    QVector<BoardSectionEntry> sections;
};

struct DiscoverExtraOptionEntry {
    QString extraName;
    QString extraLabel;
    QString value;
    QString label;
    bool selected = false;
};

struct DiscoverSyncState {
    bool loading = false;
    bool loadingNextPage = false;
    QString errorMessage;
    bool hasNextPage = false;
    bool supportsSearch = false;
    QString activeSearch;
    QStringList types;
    QString activeType;
    QStringList catalogs;
    QString activeCatalog;
    int activeCatalogIndex = -1;
    QStringList genres;
    QString activeGenre;
    QVector<DiscoverExtraOptionEntry> extraOptions;
    bool selectedAddonInstalled = false;
    QString selectedAddonName;
    QString posterShape = QStringLiteral("poster");
    QVector<MediaCardEntry> items;
};

struct LibrarySyncState {
    bool hasNextPage = false;
    bool authenticated = false;
    bool hasActiveType = false;
    QString activeType;
    QString activeSort;
    QVector<MediaCardEntry> items;
};

struct CalendarMediaItemEntry {
    QString metaId;
    QString mediaType;
    QString videoId;
    QString title;
    QString posterUrl;
    mutable QString posterSourceFor {};
    mutable QString posterSource {};
};

struct CalendarCellEntry {
    bool blank = true;
    int day = 0;
    bool today = false;
    QVector<CalendarMediaItemEntry> items;
};

struct CalendarSyncState {
    int selectedYear = 0;
    QString selectedMonth;
    QString previousMonth;
    QString nextMonth;
    int rowCount = 0;
    QVector<CalendarCellEntry> cells;
};

struct EpisodeEntry {
    QString episodeId;
    QString title;
    QString released;
    QString thumbnailUrl;
    int season = 0;
    int episodeNum = 0;
    bool isUpcoming = false;
    bool isWatched = false;
    bool isScheduled = false;
    float progress = 0.0F;
    bool canPlay = false;
    mutable QString thumbnailSourceFor {};
    mutable QString thumbnailSource {};
};

struct DetailsUserRatingState {
    QString mediaId;
    bool supported = false;
    bool loading = false;
    QString status;
    QString error;
};

struct DetailsSyncState {
    QString mediaId;
    bool isPreview = false;
    QString shareUrl;
    QString title;
    QString description;
    QString year;
    QString runtime;
    QString rating;
    QString posterUrl;
    QString logoUrl;
    QString backgroundUrl;
    bool hasTrailer = false;
    QStringList genres;
    QStringList cast;
    QStringList directors;
    bool isInLibrary = false;
    bool isWatched = false;
    bool notificationsEnabled = false;
    bool isSeries = false;
    bool routeReset = false;
    QVector<int> seasons;
    int activeSeason = -1;
    int activeEpisodeIdx = -1;
    QString activeEpisodeId;
    bool hasEpisodes = false;
    QVector<EpisodeEntry> episodes;
    std::uint64_t filterRevision = 0;
    std::uint64_t routeRevision = 0;
    DetailsUserRatingState userRating;
};

struct StreamEntry {
    QString streamId;
    QString name;
    QString description;
    QString provider;
    QString thumbnailUrl;
    float progress = 0.0F;
    int score = 0;
    QStringList scoreReasons;
    QString scoreSummary;
    bool filtered = false;
    // Cached thumbnail source + formatted description (the latter
    // re-runs a dozen QString::replace scans of `description`).
    mutable QString thumbnailSourceFor {};
    mutable QString thumbnailSource {};
    mutable QString formattedDescriptionFor {};
    mutable QString formattedDescription {};
};

struct SettingsSyncState {
    QString interfaceLanguage;
    QString subtitlesLanguage;
    QString audioLanguage;
    bool hardwareAcceleration = false;
    bool bingeWatching = false;
    bool discordRpcEnabled = false;
    bool hideSpoilers = false;
    bool gamepadSupport = false;
    bool playInBackground = true;
    bool pauseOnMinimize = false;
    bool quitOnClose = false;
    bool escExitFullscreen = true;
    bool boardSpotlightEnabled = false;
    bool boardSpotlightShowCatalogRows = true;
    int interfaceScale = 100;
    QString userId;
    bool traktAuthenticated = false;
    QString streamingServerUrl;
    QStringList streamingServerUrls;
    QString streamingServerStatus;
    QString streamingHttpsEndpoint;
    QStringList streamingHttpsEndpointOptions;
    QString streamingTranscodeProfile;
    QStringList streamingTranscodeProfileOptions;
    QString streamingRemoteUrl;
};

struct StreamingServerConfigState {
    QString cacheSize;
    QString cacheRoot;
    bool seeding = false;
    bool dht = false;
    bool pex = false;
    bool lsd = false;
    QString serverVersion;
    QString torrentProfile;
    bool proxyStreamsEnabled = false;
    QString btEncryptionMode;
    bool btAnonymousMode = false;
    bool btAllowMultipleConnectionsPerIp = false;
    bool btValidateHttpsTrackers = true;
    bool btSsrfMitigation = true;
    QString btProxyType;
    QString btProxyHost;
    std::uint16_t btProxyPort = 0;
    QString btProxyUsername;
    QString btProxyPassword;
    bool btProxyHostnames = false;
    bool btProxyPeerConnections = false;
    bool btProxyTrackerConnections = false;
    bool btProxySendHostInConnect = false;
};

struct TidbSettingsState {
    bool hasApiKey = false;
    bool showIntro = true;
    bool showRecap = true;
    bool showCredits = true;
    bool showPreview = true;
};

struct SettingsBootstrapState {
    QStringList interfaceLanguageOptions;
    bool tidbShowIntro = true;
    bool tidbShowRecap = true;
    bool tidbShowCredits = true;
    bool tidbShowPreview = true;
    QString appVersion;
    QString buildVersion;
};

struct PlayerOpeningEntry {
    QString title;
    QString streamName;
    bool isSeries = false;
    QString activeVideoId;
};

struct SearchSuggestionEntry {
    QString mediaId;
    QString mediaType;
    QString title;
    QString releaseInfo;
    QString posterUrl;
    QString query;
    std::uint64_t generation = 0;
    mutable QString posterSourceFor {};
    mutable QString posterSource {};
};

struct SearchResultsSyncState {
    int catalogCount = 0;
    bool loading = false;
    QVector<BoardSectionEntry> sections;
};

struct AddonItemEntry {
    QString id;
    QString name;
    QString version;
    QString description;
    QString logoUrl;
    bool isInstalled = false;
    QString transportUrl;
    QString configurationUrl;
    QString typesLabel;
    bool configurable = false;
    bool configurationRequired = false;
    bool supportsMovie = false;
    bool supportsSeries = false;
    bool supportsAnime = false;
    bool supportsTv = false;
    bool adult = false;
    bool p2p = false;
    bool official = false;
    bool protectedAddon = false;
    mutable QString logoSourceFor {};
    mutable QString logoSource {};
};

struct AddonsSyncState {
    bool hasNextPage = false;
    QVector<AddonItemEntry> items;
};

struct AddonDetailsSyncState {
    bool loading = false;
    QString error;
    bool hasAddon = false;
    AddonItemEntry addon;
    bool configurable = false;
    bool configurationRequired = false;
};

struct ContentSettingsItemEntry {
    // Canonical opaque upstream key; treated as an identifier, never parsed.
    QString key;
    QString group;
    int position = 0;
    bool visible = true;
    QString customTitle;
    QString defaultTitle;
    QString effectiveTitle;
    QString addonName;
    QString catalogType;
    QString catalogId;
    QString transportUrl;
};

struct ContentSettingsSyncState {
    bool canCustomize = false;
    bool authenticated = false;
    QString targetProfileId;
    QString targetProfileName;
    QVector<ContentSettingsItemEntry> items;
    int boardTotal = 0;
    int boardVisible = 0;
    int searchTotal = 0;
    int searchVisible = 0;
    int streamsTotal = 0;
    int streamsVisible = 0;
};

struct BoardCatalogEntry {
    QString catalogId;
    QString name;
    QString catalogType;
    QString addonName;
    QString addonBase;
    QString title;
    bool selected = false;
    int selectedIndex = -1;
    bool isDefault = false;
    bool loading = false;
    QString errorMessage;
    QString previewBackgroundUrl;
    QString previewLogoUrl;
    QString previewName;
    int previewCount = 0;
    mutable QString previewBackgroundSourceFor {};
    mutable QString previewBackgroundSource {};
    mutable QString previewLogoSourceFor {};
    mutable QString previewLogoSource {};
};

struct BoardCatalogsSyncState {
    bool loaded = false;
    bool loadedAll = false;
    int maxCatalogs = 3;
    bool showCatalogRows = true;
    bool hasCustomCatalogs = false;
    QString previewBackgroundUrl;
    QString previewLogoUrl;
    QString previewName;
    int previewCount = 0;
    QVector<BoardCatalogEntry> catalogs;
};

} // namespace stremio::qt
