#pragma once

#include <QColor>
#include <QList>
#include <QMetaType>
#include <QString>
#include <QStringList>
#include <QVector>
#include <QtQml/qqmlregistration.h>

#include <cstdint>

namespace stremio::qt {

/// One installed add-on on a cloud profile, as known to the upstream
/// profiles-manager model (shown in the picker edit view).
struct ProfileAddonEntry {
    QString id;
    QString name;
    QString version;
    QString transportUrl;
    QString logoUrl;
};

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
    // Encoded avatar source, precomputed by ProfileListModel from
    // `gravatar`/`avatar` at ingestion (see there).
    QString avatarSource;
    QVector<ProfileAddonEntry> addons;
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
    // Encoded poster source, precomputed at model ingestion from
    // `posterUrl` (trim + UTF-8 + Base64 in the model setters, so
    // `data()` never re-encodes on delegate fetches). Derived fields
    // sit at the struct end and are excluded from the models'
    // explicit field-equality helpers: they are a deterministic
    // function of the compared source fields.
    QString posterSource {};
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
    // Encoded sources + joined genres, precomputed at ingestion
    // (see MediaCardEntry).
    QString logoSource {};
    QString backgroundSource {};
    QString posterSource {};
    QString genresText {};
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
    QString episodeTitle;
    int season = -1;
    int episode = -1;
    QString posterUrl;
    QString posterSource {};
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
    QString thumbnailSource {};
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

struct StreamBadgeEntry {
    Q_GADGET
    QML_VALUE_TYPE(streamBadgeEntry)
    Q_PROPERTY(QString label MEMBER label CONSTANT)
    Q_PROPERTY(QString imageSource MEMBER imageSource CONSTANT)
    Q_PROPERTY(bool isIcon MEMBER isIcon CONSTANT)

public:
    QString label;
    QString imageSource;
    bool isIcon = false;

    bool operator==(const StreamBadgeEntry&) const = default;
};

struct StreamBadgeList {
    Q_GADGET
    QML_VALUE_TYPE(streamBadgeList)
    Q_PROPERTY(int count READ count CONSTANT)

public:
    QList<StreamBadgeEntry> entries;

    int count() const { return static_cast<int>(entries.size()); }
    Q_INVOKABLE stremio::qt::StreamBadgeEntry badgeAt(int index) const { return entries.value(index); }
    bool operator==(const StreamBadgeList&) const = default;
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
    StreamBadgeList badges {};
    // Thumbnail source + formatted description, precomputed at
    // ingestion (the latter re-runs a dozen QString::replace scans
    // of `description`).
    QString thumbnailSource {};
    QString formattedDescription {};
};

struct SettingsSyncState {
    QString interfaceLanguage;
    QString subtitlesLanguage;
    int seekDuration = 10;
    int seekShortDuration = 3;
    int nextVideoPopupDuration = 35;
    int subtitlesSize = 100;
    int subtitlesOffset = 5;
    bool subtitlesBold = false;
    QColor subtitlesTextColor = QColor::fromRgba(0xFFFFFFFFU);
    QColor subtitlesBackgroundColor = QColor::fromRgba(0x00000000U);
    QColor subtitlesOutlineColor = QColor::fromRgba(0xFF000000U);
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

struct VideoEngineSettingsState {
    QString videoRenderer = QStringLiteral("gpu-next");
    QString hwdecOverride = QStringLiteral("auto");
    QString interpolationMode = QStringLiteral("off");
    QString toneMapping = QStringLiteral("auto");
    QString targetPeak = QStringLiteral("auto");
    QString debandPreset = QStringLiteral("off");
    QString deinterlaceMode = QStringLiteral("auto");
    QString scalingProfile = QStringLiteral("balanced");
    QString audioDevice = QStringLiteral("auto");
    QStringList audioPassthroughCodecs = {QStringLiteral("ac3"), QStringLiteral("eac3"), QStringLiteral("dts"),
                                          QStringLiteral("dts-hd"), QStringLiteral("truehd")};
    QString audioChannels = QStringLiteral("auto-safe");
    QString audioLoudnessPreset = QStringLiteral("off");
    QString subAssOverride = QStringLiteral("auto");
    QString subHdrPeak = QStringLiteral("auto");
    QString cachePreset = QStringLiteral("balanced");
    QString seekPrecision = QStringLiteral("exact");
    QString screenshotFormat = QStringLiteral("png");
    QStringList customShaderPaths;
    QStringList advancedMpvOptions;
    float motionStrength = 0.0F;
    float secondarySubScale = 1.0F;
    std::uint16_t volumeMax = 150;
    bool displayResampleSync = false;
    bool dvP7ElFallback = false;
    bool audioPassthroughEnabled = false;
    bool audioNormalizeDownmix = false;
    bool audioPitchCorrection = true;
    std::uint8_t secondarySubPos = 0;
    bool subFixTiming = false;
};

struct SettingsBootstrapState {
    QStringList interfaceLanguageOptions;
    bool tidbShowIntro = true;
    bool tidbShowRecap = true;
    bool tidbShowCredits = true;
    bool tidbShowPreview = true;
    bool customTitlebar = true;
    QString appVersion;
    QString buildVersion;
};

struct PlayerOpeningEntry {
    QString title;
    QString streamName;
    bool isSeries = false;
    QString activeVideoId;
};

struct PlayerHttpHeaderEntry {
    QString name;
    QString value;
};

struct PlayerSubtitleEntry {
    QString id;
    QString lang;
    QString label;
    QString url;
};

struct PlayerLoadMediaEntry {
    std::uint64_t generation = 0;
    QString url;
    QVector<PlayerHttpHeaderEntry> httpHeaders;
    QString title;
    QString streamLabel;
    double startOffsetSecs = 0.0;
    bool isSeries = false;
    QString activeVideoId;
    QVector<PlayerSubtitleEntry> subtitles;
};

struct PlayerSubtitleStyleEntry {
    QString language;
    bool autoSelect = true;
    QString font;
    int sizePercent = 100;
    bool bold = false;
    int offsetPercent = 5;
    bool assStyling = false;
    QString textColorHex;
    QString backgroundColorHex;
    QString outlineColorHex;
    float seekStepSeconds = 10.0F;
    float shortSeekStepSeconds = 5.0F;
    std::uint32_t nextVideoPopupSeconds = 35;
    QString audioLanguage;
};

struct PlayerEpisodeSummaryEntry {
    bool hasEpisodeSelector = false;
    QString metaId;
    int activeSeason = -1;
    int activeEpisodeIdx = -1;
    QString activeVideoId;
    bool hasNextEpisode = false;
    QString nextEpisodeTitle;
    QString seriesName;
};

struct PlayerSkipSegmentEntry {
    QString kind;
    QString label;
    double startSecs = 0.0;
    double endSecs = 0.0;
};

struct SearchSuggestionEntry {
    QString mediaId;
    QString mediaType;
    QString title;
    QString releaseInfo;
    QString posterUrl;
    QString query;
    std::uint64_t generation = 0;
    QString posterSource {};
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
    QString logoSource {};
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
    QString previewBackgroundSource {};
    QString previewLogoSource {};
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

// Every struct above travels through BridgeClient signals (directly,
// nested inside a *SyncState, or as a QVector element), so register
// them all with QMetaType: queued signal delivery and QVariant use
// require a known metatype. Declaring the nested entry structs too
// keeps QVector<T> registration consistent. No operator== is
// declared: the models' field-equality helpers intentionally exclude
// the derived source fields, which a defaulted == would wrongly
// include.
Q_DECLARE_METATYPE(stremio::qt::ProfileEntry)
Q_DECLARE_METATYPE(stremio::qt::CloudProfilesState)
Q_DECLARE_METATYPE(stremio::qt::AuthState)
Q_DECLARE_METATYPE(stremio::qt::NavigationSnapshotState)
Q_DECLARE_METATYPE(stremio::qt::MediaCardEntry)
Q_DECLARE_METATYPE(stremio::qt::BoardSectionEntry)
Q_DECLARE_METATYPE(stremio::qt::SpotlightItemEntry)
Q_DECLARE_METATYPE(stremio::qt::BoardSyncState)
Q_DECLARE_METATYPE(stremio::qt::DiscoverExtraOptionEntry)
Q_DECLARE_METATYPE(stremio::qt::DiscoverSyncState)
Q_DECLARE_METATYPE(stremio::qt::LibrarySyncState)
Q_DECLARE_METATYPE(stremio::qt::CalendarMediaItemEntry)
Q_DECLARE_METATYPE(stremio::qt::CalendarCellEntry)
Q_DECLARE_METATYPE(stremio::qt::CalendarSyncState)
Q_DECLARE_METATYPE(stremio::qt::EpisodeEntry)
Q_DECLARE_METATYPE(stremio::qt::DetailsUserRatingState)
Q_DECLARE_METATYPE(stremio::qt::DetailsSyncState)
Q_DECLARE_METATYPE(stremio::qt::StreamEntry)
Q_DECLARE_METATYPE(stremio::qt::SettingsSyncState)
Q_DECLARE_METATYPE(stremio::qt::StreamingServerConfigState)
Q_DECLARE_METATYPE(stremio::qt::TidbSettingsState)
Q_DECLARE_METATYPE(stremio::qt::VideoEngineSettingsState)
Q_DECLARE_METATYPE(stremio::qt::SettingsBootstrapState)
Q_DECLARE_METATYPE(stremio::qt::PlayerOpeningEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerHttpHeaderEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerSubtitleEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerLoadMediaEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerSubtitleStyleEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerEpisodeSummaryEntry)
Q_DECLARE_METATYPE(stremio::qt::PlayerSkipSegmentEntry)
Q_DECLARE_METATYPE(stremio::qt::SearchSuggestionEntry)
Q_DECLARE_METATYPE(stremio::qt::SearchResultsSyncState)
Q_DECLARE_METATYPE(stremio::qt::AddonItemEntry)
Q_DECLARE_METATYPE(stremio::qt::AddonsSyncState)
Q_DECLARE_METATYPE(stremio::qt::AddonDetailsSyncState)
Q_DECLARE_METATYPE(stremio::qt::ContentSettingsItemEntry)
Q_DECLARE_METATYPE(stremio::qt::ContentSettingsSyncState)
Q_DECLARE_METATYPE(stremio::qt::BoardCatalogEntry)
Q_DECLARE_METATYPE(stremio::qt::BoardCatalogsSyncState)
