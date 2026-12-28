#pragma once

#include "BoardCatalogListModel.h"
#include "BridgeTypes.h"

#include <QObject>
#include <QPointer>
#include <QString>
#include <QStringList>
#include <QUrl>
#include <QtQml/qqmlregistration.h>

class QJSEngine;
class QQmlEngine;

namespace stremio::qt {

class BridgeClient;

class SettingsController : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(QString interfaceLanguage READ interfaceLanguage NOTIFY settingsChanged FINAL)
    Q_PROPERTY(int seekDuration READ seekDuration NOTIFY settingsChanged FINAL)
    Q_PROPERTY(int seekShortDuration READ seekShortDuration NOTIFY settingsChanged FINAL)
    Q_PROPERTY(int nextVideoPopupDuration READ nextVideoPopupDuration NOTIFY settingsChanged FINAL)
    Q_PROPERTY(int subtitlesSize READ subtitlesSize NOTIFY settingsChanged FINAL)
    Q_PROPERTY(int subtitlesOffset READ subtitlesOffset NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool subtitlesBold READ subtitlesBold NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QColor subtitlesTextColor READ subtitlesTextColor NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QColor subtitlesBackgroundColor READ subtitlesBackgroundColor NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QColor subtitlesOutlineColor READ subtitlesOutlineColor NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString subtitlesLanguage READ subtitlesLanguage NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString audioLanguage READ audioLanguage NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool hardwareAcceleration READ hardwareAcceleration NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool bingeWatching READ bingeWatching NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool discordRpcEnabled READ discordRpcEnabled NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool hideSpoilers READ hideSpoilers NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool gamepadSupport READ gamepadSupport NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool playInBackground READ playInBackground NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool pauseOnMinimize READ pauseOnMinimize NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool quitOnClose READ quitOnClose NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool escExitFullscreen READ escExitFullscreen NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool boardSpotlightEnabled READ boardSpotlightEnabled NOTIFY settingsChanged FINAL)
    Q_PROPERTY(
        bool boardSpotlightShowCatalogRows READ boardSpotlightShowCatalogRows NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool boardCatalogsLoaded READ boardCatalogsLoaded NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(bool boardCatalogsLoadedAll READ boardCatalogsLoadedAll NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(int boardSpotlightMaxCatalogs READ boardSpotlightMaxCatalogs NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(int boardSpotlightSelectedCount READ boardSpotlightSelectedCount NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(
        bool boardSpotlightHasCustomCatalogs READ boardSpotlightHasCustomCatalogs NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(
        QString boardSpotlightCatalogsSummary READ boardSpotlightCatalogsSummary NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(
        QString boardSpotlightPreviewBackgroundSource READ boardSpotlightPreviewBackgroundSource NOTIFY
            boardCatalogsChanged FINAL)
    Q_PROPERTY(
        QString boardSpotlightPreviewLogoSource READ boardSpotlightPreviewLogoSource NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(QString boardSpotlightPreviewName READ boardSpotlightPreviewName NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(int boardSpotlightPreviewCount READ boardSpotlightPreviewCount NOTIFY boardCatalogsChanged FINAL)
    Q_PROPERTY(stremio::qt::BoardCatalogListModel* boardCatalogsModel READ boardCatalogsModel CONSTANT FINAL)
    Q_PROPERTY(int interfaceScale READ interfaceScale NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QList<int> interfaceScaleOptions READ interfaceScaleOptions CONSTANT FINAL)
    Q_PROPERTY(QString userId READ userId NOTIFY settingsChanged FINAL)
    Q_PROPERTY(bool traktAuthenticated READ traktAuthenticated NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString streamingServerUrl READ streamingServerUrl NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QStringList streamingServerUrls READ streamingServerUrls NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString streamingServerStatus READ streamingServerStatus NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString streamingHttpsEndpoint READ streamingHttpsEndpoint NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QStringList streamingHttpsEndpointOptions READ streamingHttpsEndpointOptions NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString streamingTranscodeProfile READ streamingTranscodeProfile NOTIFY settingsChanged FINAL)
    Q_PROPERTY(
        QStringList streamingTranscodeProfileOptions READ streamingTranscodeProfileOptions NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QStringList interfaceLanguageOptions READ interfaceLanguageOptions NOTIFY bootstrapChanged FINAL)
    Q_PROPERTY(QString cacheSize READ cacheSize NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QStringList cacheSizeOptions READ cacheSizeOptions NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString cacheRoot READ cacheRoot NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool seedingEnabled READ seedingEnabled NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool dhtEnabled READ dhtEnabled NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool pexEnabled READ pexEnabled NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool lsdEnabled READ lsdEnabled NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString serverVersion READ serverVersion NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString torrentProfile READ torrentProfile NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QStringList torrentProfileOptions READ torrentProfileOptions CONSTANT FINAL)
    Q_PROPERTY(QString streamingRemoteUrl READ streamingRemoteUrl NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QString streamingLogsText READ streamingLogsText NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString logLevel READ logLevel WRITE setLogLevel NOTIFY logLevelChanged FINAL)
    Q_PROPERTY(QStringList logLevelOptions READ logLevelOptions CONSTANT FINAL)
    Q_PROPERTY(bool proxyStreamsEnabled READ proxyStreamsEnabled NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString btEncryptionMode READ btEncryptionMode NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QStringList btEncryptionModeOptions READ btEncryptionModeOptions CONSTANT FINAL)
    Q_PROPERTY(bool btAnonymousMode READ btAnonymousMode NOTIFY streamingChanged FINAL)
    Q_PROPERTY(
        bool btAllowMultipleConnectionsPerIp READ btAllowMultipleConnectionsPerIp NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btValidateHttpsTrackers READ btValidateHttpsTrackers NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btSsrfMitigation READ btSsrfMitigation NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString btProxyType READ btProxyType NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QStringList btProxyTypeOptions READ btProxyTypeOptions CONSTANT FINAL)
    Q_PROPERTY(QString btProxyHost READ btProxyHost NOTIFY streamingChanged FINAL)
    Q_PROPERTY(int btProxyPort READ btProxyPort NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString btProxyUsername READ btProxyUsername NOTIFY streamingChanged FINAL)
    Q_PROPERTY(QString btProxyPassword READ btProxyPassword NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btProxyHostnames READ btProxyHostnames NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btProxyPeerConnections READ btProxyPeerConnections NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btProxyTrackerConnections READ btProxyTrackerConnections NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool btProxySendHostInConnect READ btProxySendHostInConnect NOTIFY streamingChanged FINAL)
    Q_PROPERTY(bool tidbHasApiKey READ tidbHasApiKey NOTIFY tidbChanged FINAL)
    Q_PROPERTY(bool tidbShowIntro READ tidbShowIntro NOTIFY tidbChanged FINAL)
    Q_PROPERTY(bool tidbShowRecap READ tidbShowRecap NOTIFY tidbChanged FINAL)
    Q_PROPERTY(bool tidbShowCredits READ tidbShowCredits NOTIFY tidbChanged FINAL)
    Q_PROPERTY(bool tidbShowPreview READ tidbShowPreview NOTIFY tidbChanged FINAL)
    Q_PROPERTY(bool customTitlebar READ customTitlebar NOTIFY customTitlebarChanged FINAL)
    Q_PROPERTY(QString videoRenderer READ videoRenderer NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList videoRendererOptions READ videoRendererOptions CONSTANT FINAL)
    Q_PROPERTY(QString hwdecOverride READ hwdecOverride NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList hwdecOverrideOptions READ hwdecOverrideOptions CONSTANT FINAL)
    Q_PROPERTY(bool displayResampleSync READ displayResampleSync NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString interpolationMode READ interpolationMode NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList interpolationModeOptions READ interpolationModeOptions CONSTANT FINAL)
    Q_PROPERTY(double motionStrength READ motionStrength NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(bool dvP7ElFallback READ dvP7ElFallback NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString toneMapping READ toneMapping NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList toneMappingOptions READ toneMappingOptions CONSTANT FINAL)
    Q_PROPERTY(QString targetPeak READ targetPeak NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList targetPeakOptions READ targetPeakOptions CONSTANT FINAL)
    Q_PROPERTY(QString debandPreset READ debandPreset NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList debandPresetOptions READ debandPresetOptions CONSTANT FINAL)
    Q_PROPERTY(QString deinterlaceMode READ deinterlaceMode NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList deinterlaceModeOptions READ deinterlaceModeOptions CONSTANT FINAL)
    Q_PROPERTY(QString scalingProfile READ scalingProfile NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList scalingProfileOptions READ scalingProfileOptions CONSTANT FINAL)
    Q_PROPERTY(QString audioDevice READ audioDevice NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(bool audioPassthroughEnabled READ audioPassthroughEnabled NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList audioPassthroughCodecs READ audioPassthroughCodecs NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList supportedPassthroughCodecs READ supportedPassthroughCodecs CONSTANT FINAL)
    Q_PROPERTY(QString audioChannels READ audioChannels NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList audioChannelsOptions READ audioChannelsOptions CONSTANT FINAL)
    Q_PROPERTY(bool audioNormalizeDownmix READ audioNormalizeDownmix NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString audioLoudnessPreset READ audioLoudnessPreset NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList audioLoudnessPresetOptions READ audioLoudnessPresetOptions CONSTANT FINAL)
    Q_PROPERTY(int volumeMax READ volumeMax NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QList<int> volumeMaxOptions READ volumeMaxOptions CONSTANT FINAL)
    Q_PROPERTY(bool audioPitchCorrection READ audioPitchCorrection NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString subAssOverride READ subAssOverride NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList subAssOverrideOptions READ subAssOverrideOptions CONSTANT FINAL)
    Q_PROPERTY(double secondarySubScale READ secondarySubScale NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(int secondarySubPos READ secondarySubPos NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString subHdrPeak READ subHdrPeak NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList subHdrPeakOptions READ subHdrPeakOptions CONSTANT FINAL)
    Q_PROPERTY(bool subFixTiming READ subFixTiming NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString cachePreset READ cachePreset NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList cachePresetOptions READ cachePresetOptions CONSTANT FINAL)
    Q_PROPERTY(QString seekPrecision READ seekPrecision NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList seekPrecisionOptions READ seekPrecisionOptions CONSTANT FINAL)
    Q_PROPERTY(QString screenshotFormat READ screenshotFormat NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList screenshotFormatOptions READ screenshotFormatOptions CONSTANT FINAL)
    Q_PROPERTY(QStringList customShaderPaths READ customShaderPaths NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString customShaderPathsText READ customShaderPathsText NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QStringList advancedMpvOptions READ advancedMpvOptions NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString advancedMpvOptionsText READ advancedMpvOptionsText NOTIFY videoEngineSettingsChanged FINAL)
    Q_PROPERTY(QString advancedMpvOptionsError READ advancedMpvOptionsError NOTIFY advancedMpvOptionsErrorChanged FINAL)
    Q_PROPERTY(QString appVersion READ appVersion NOTIFY bootstrapChanged FINAL)
    Q_PROPERTY(QString buildVersion READ buildVersion NOTIFY bootstrapChanged FINAL)

public:
    explicit SettingsController(BridgeClient* bridge, QObject* parent = nullptr);
    static SettingsController* create(QQmlEngine* qmlEngine, QJSEngine* jsEngine);

    QString interfaceLanguage() const;
    int seekDuration() const;
    int seekShortDuration() const;
    int nextVideoPopupDuration() const;
    int subtitlesSize() const;
    int subtitlesOffset() const;
    bool subtitlesBold() const;
    QColor subtitlesTextColor() const;
    QColor subtitlesBackgroundColor() const;
    QColor subtitlesOutlineColor() const;
    QString subtitlesLanguage() const;
    QString audioLanguage() const;
    bool hardwareAcceleration() const;
    bool bingeWatching() const;
    bool discordRpcEnabled() const;
    bool hideSpoilers() const;
    bool gamepadSupport() const;
    bool playInBackground() const;
    bool pauseOnMinimize() const;
    bool quitOnClose() const;
    bool escExitFullscreen() const;
    bool boardSpotlightEnabled() const;
    bool boardSpotlightShowCatalogRows() const;
    bool boardCatalogsLoaded() const;
    bool boardCatalogsLoadedAll() const;
    int boardSpotlightMaxCatalogs() const;
    int boardSpotlightSelectedCount() const;
    bool boardSpotlightHasCustomCatalogs() const;
    QString boardSpotlightCatalogsSummary() const;
    QString boardSpotlightPreviewBackgroundSource() const;
    QString boardSpotlightPreviewLogoSource() const;
    QString boardSpotlightPreviewName() const;
    int boardSpotlightPreviewCount() const;
    BoardCatalogListModel* boardCatalogsModel() const;
    int interfaceScale() const;
    QList<int> interfaceScaleOptions() const;
    QString userId() const;
    bool traktAuthenticated() const;
    QString streamingServerUrl() const;
    QStringList streamingServerUrls() const;
    QString streamingServerStatus() const;
    QString streamingHttpsEndpoint() const;
    QStringList streamingHttpsEndpointOptions() const;
    QString streamingTranscodeProfile() const;
    QStringList streamingTranscodeProfileOptions() const;
    QStringList interfaceLanguageOptions() const;
    QString cacheSize() const;
    QStringList cacheSizeOptions() const;
    QString cacheRoot() const;
    bool seedingEnabled() const;
    bool dhtEnabled() const;
    bool pexEnabled() const;
    bool lsdEnabled() const;
    QString serverVersion() const;
    QString torrentProfile() const;
    QStringList torrentProfileOptions() const;
    QString streamingRemoteUrl() const;
    QString streamingLogsText() const;
    QString logLevel() const;
    QStringList logLevelOptions() const;
    bool proxyStreamsEnabled() const;
    QString btEncryptionMode() const;
    QStringList btEncryptionModeOptions() const;
    bool btAnonymousMode() const;
    bool btAllowMultipleConnectionsPerIp() const;
    bool btValidateHttpsTrackers() const;
    bool btSsrfMitigation() const;
    QString btProxyType() const;
    QStringList btProxyTypeOptions() const;
    QString btProxyHost() const;
    int btProxyPort() const;
    QString btProxyUsername() const;
    QString btProxyPassword() const;
    bool btProxyHostnames() const;
    bool btProxyPeerConnections() const;
    bool btProxyTrackerConnections() const;
    bool btProxySendHostInConnect() const;
    bool tidbHasApiKey() const;
    bool tidbShowIntro() const;
    bool tidbShowRecap() const;
    bool tidbShowCredits() const;
    bool tidbShowPreview() const;
    bool customTitlebar() const;
    QString videoRenderer() const;
    QStringList videoRendererOptions() const;
    QString hwdecOverride() const;
    QStringList hwdecOverrideOptions() const;
    bool displayResampleSync() const;
    QString interpolationMode() const;
    QStringList interpolationModeOptions() const;
    double motionStrength() const;
    bool dvP7ElFallback() const;
    QString toneMapping() const;
    QStringList toneMappingOptions() const;
    QString targetPeak() const;
    QStringList targetPeakOptions() const;
    QString debandPreset() const;
    QStringList debandPresetOptions() const;
    QString deinterlaceMode() const;
    QStringList deinterlaceModeOptions() const;
    QString scalingProfile() const;
    QStringList scalingProfileOptions() const;
    QString audioDevice() const;
    bool audioPassthroughEnabled() const;
    QStringList audioPassthroughCodecs() const;
    QStringList supportedPassthroughCodecs() const;
    QString audioChannels() const;
    QStringList audioChannelsOptions() const;
    bool audioNormalizeDownmix() const;
    QString audioLoudnessPreset() const;
    QStringList audioLoudnessPresetOptions() const;
    int volumeMax() const;
    QList<int> volumeMaxOptions() const;
    bool audioPitchCorrection() const;
    QString subAssOverride() const;
    QStringList subAssOverrideOptions() const;
    double secondarySubScale() const;
    int secondarySubPos() const;
    QString subHdrPeak() const;
    QStringList subHdrPeakOptions() const;
    bool subFixTiming() const;
    QString cachePreset() const;
    QStringList cachePresetOptions() const;
    QString seekPrecision() const;
    QStringList seekPrecisionOptions() const;
    QString screenshotFormat() const;
    QStringList screenshotFormatOptions() const;
    QStringList customShaderPaths() const;
    QString customShaderPathsText() const;
    QStringList advancedMpvOptions() const;
    QString advancedMpvOptionsText() const;
    QString advancedMpvOptionsError() const;
    QString appVersion() const;
    QString buildVersion() const;

    Q_INVOKABLE void changeInterfaceLanguage(const QString& lang);
    Q_INVOKABLE void changeSeekDuration(int value);
    Q_INVOKABLE void changeSeekShortDuration(int value);
    Q_INVOKABLE void changeNextVideoPopupDuration(int value);
    Q_INVOKABLE void changeSubtitlesSize(int value);
    Q_INVOKABLE void changeSubtitlesOffset(int value);
    Q_INVOKABLE void changeSubtitlesBold(bool value);
    Q_INVOKABLE void changeSubtitlesTextColor(const QColor& value);
    Q_INVOKABLE void changeSubtitlesBackgroundColor(const QColor& value);
    Q_INVOKABLE void changeSubtitlesOutlineColor(const QColor& value);
    Q_INVOKABLE void changeSubtitlesLanguage(const QString& lang);
    Q_INVOKABLE void changeAudioLanguage(const QString& lang);
    Q_INVOKABLE void changeTorrentProfile(const QString& profile);
    Q_INVOKABLE void setHardwareAcceleration(bool enabled);
    Q_INVOKABLE void setBingeWatching(bool enabled);
    Q_INVOKABLE void setDiscordRpcEnabled(bool enabled);
    Q_INVOKABLE void setHideSpoilers(bool enabled);
    Q_INVOKABLE void setGamepadSupport(bool enabled);
    Q_INVOKABLE void setPlayInBackground(bool enabled);
    Q_INVOKABLE void setPauseOnMinimize(bool enabled);
    Q_INVOKABLE void setQuitOnClose(bool enabled);
    Q_INVOKABLE void setEscExitFullscreen(bool enabled);
    Q_INVOKABLE void setBoardSpotlightEnabled(bool enabled);
    Q_INVOKABLE void setBoardSpotlightShowCatalogRows(bool show);
    Q_INVOKABLE void loadBoardCatalogs(bool loadAll);
    Q_INVOKABLE void unloadBoardCatalogs();
    Q_INVOKABLE void toggleBoardSpotlightCatalog(const QString& addonBase, const QString& catalogType,
                                                 const QString& catalogId);
    Q_INVOKABLE void resetBoardSpotlightCatalogs();
    Q_INVOKABLE void changeInterfaceScale(int scale);
    Q_INVOKABLE void stepInterfaceScale(int delta);
    Q_INVOKABLE void setSeedingEnabled(bool enabled);
    Q_INVOKABLE void setDhtEnabled(bool enabled);
    Q_INVOKABLE void setPexEnabled(bool enabled);
    Q_INVOKABLE void setLsdEnabled(bool enabled);
    Q_INVOKABLE void clearSearchHistory();
    Q_INVOKABLE void toggleTrakt();
    Q_INVOKABLE void subscribeCalendar();
    Q_INVOKABLE void openChangePassword(const QString& email);
    Q_INVOKABLE void copyText(const QString& text);
    Q_INVOKABLE void copyVersionDetails();
    Q_INVOKABLE void exportData();
    Q_INVOKABLE bool addStreamingServerUrl(const QString& value);
    Q_INVOKABLE void selectStreamingServerUrl(const QString& value);
    Q_INVOKABLE void reloadStreamingServer();
    Q_INVOKABLE void deleteStreamingServerUrl(const QString& value);
    Q_INVOKABLE bool isDefaultStreamingServerUrl(const QString& value) const;
    Q_INVOKABLE void changeCacheRoot(const QString& path);
    Q_INVOKABLE void changeCacheRootUrl(const QUrl& url);
    Q_INVOKABLE void changeStreamingHttpsEndpoint(const QString& value);
    Q_INVOKABLE void changeStreamingTranscodeProfile(const QString& value);
    Q_INVOKABLE void applyCacheSettings(double gb);
    Q_INVOKABLE bool applyCacheSettingsText(const QString& text);
    Q_INVOKABLE void changeCacheSize(const QString& option);
    Q_INVOKABLE void copyRemoteUrl();
    Q_INVOKABLE void setLogLevel(const QString& spec);
    Q_INVOKABLE void refreshLogs();
    Q_INVOKABLE void openLogsFolder();
    Q_INVOKABLE void changeTidbApiKey(const QString& value);
    Q_INVOKABLE void setTidbShowIntro(bool enabled);
    Q_INVOKABLE void setTidbShowRecap(bool enabled);
    Q_INVOKABLE void setTidbShowCredits(bool enabled);
    Q_INVOKABLE void setTidbShowPreview(bool enabled);
    Q_INVOKABLE void setCustomTitlebar(bool enabled);
    Q_INVOKABLE void changeVideoRenderer(const QString& renderer);
    Q_INVOKABLE void changeHwdecOverride(const QString& hwdec);
    Q_INVOKABLE void setDisplayResampleSync(bool enabled);
    Q_INVOKABLE void changeInterpolationMode(const QString& mode);
    Q_INVOKABLE void setMotionStrength(double strength);
    Q_INVOKABLE void setDvP7ElFallback(bool enabled);
    Q_INVOKABLE void changeToneMapping(const QString& mode);
    Q_INVOKABLE void changeTargetPeak(const QString& peak);
    Q_INVOKABLE void changeDebandPreset(const QString& preset);
    Q_INVOKABLE void changeDeinterlaceMode(const QString& mode);
    Q_INVOKABLE void changeScalingProfile(const QString& profile);
    Q_INVOKABLE void changeAudioDevice(const QString& deviceId);
    Q_INVOKABLE void setAudioPassthroughEnabled(bool enabled);
    Q_INVOKABLE void setAudioPassthroughCodecEnabled(const QString& codec, bool enabled);
    Q_INVOKABLE bool hasPassthroughCodec(const QString& codec) const;
    Q_INVOKABLE void changeAudioChannels(const QString& channels);
    Q_INVOKABLE void setAudioNormalizeDownmix(bool enabled);
    Q_INVOKABLE void changeAudioLoudnessPreset(const QString& preset);
    Q_INVOKABLE void changeVolumeMax(int volumeMax);
    Q_INVOKABLE void setAudioPitchCorrection(bool enabled);
    Q_INVOKABLE void changeSubAssOverride(const QString& mode);
    Q_INVOKABLE void setSecondarySubScale(double scale);
    Q_INVOKABLE void setSecondarySubPos(int pos);
    Q_INVOKABLE void changeSubHdrPeak(const QString& peak);
    Q_INVOKABLE void setSubFixTiming(bool enabled);
    Q_INVOKABLE void changeCachePreset(const QString& preset);
    Q_INVOKABLE void changeSeekPrecision(const QString& mode);
    Q_INVOKABLE void changeScreenshotFormat(const QString& format);
    Q_INVOKABLE void setCustomShaderPathsText(const QString& text);
    Q_INVOKABLE void setAdvancedMpvOptionsText(const QString& text);
    Q_INVOKABLE void clearAdvancedMpvOptionsError();
    Q_INVOKABLE void setProxyStreamsEnabled(bool enabled);
    Q_INVOKABLE void changeBtEncryptionMode(const QString& mode);
    Q_INVOKABLE void setBtAnonymousMode(bool enabled);
    Q_INVOKABLE void setBtAllowMultipleConnectionsPerIp(bool enabled);
    Q_INVOKABLE void setBtValidateHttpsTrackers(bool enabled);
    Q_INVOKABLE void setBtSsrfMitigation(bool enabled);
    Q_INVOKABLE void changeBtProxyType(const QString& proxyType);
    Q_INVOKABLE void changeBtProxyHost(const QString& host);
    Q_INVOKABLE bool changeBtProxyPort(int port);
    Q_INVOKABLE bool changeBtProxyPortText(const QString& portText);
    Q_INVOKABLE void changeBtProxyUsername(const QString& username);
    Q_INVOKABLE void changeBtProxyPassword(const QString& password);
    Q_INVOKABLE bool changeBtProxyHostPort(const QString& host, const QString& portText);
    Q_INVOKABLE void changeBtProxyCredentials(const QString& username, const QString& password);
    Q_INVOKABLE void setBtProxyHostnames(bool enabled);
    Q_INVOKABLE void setBtProxyPeerConnections(bool enabled);
    Q_INVOKABLE void setBtProxyTrackerConnections(bool enabled);
    Q_INVOKABLE void setBtProxySendHostInConnect(bool enabled);

signals:
    void settingsChanged();
    void boardCatalogsChanged();
    void bootstrapChanged();
    void streamingChanged();
    void logLevelChanged();
    void tidbChanged();
    void customTitlebarChanged();
    void videoEngineSettingsChanged();
    void advancedMpvOptionsErrorChanged();

private:
    void handleSettingsSynced(const SettingsSyncState& state);
    void handleBoardCatalogsSynced(const BoardCatalogsSyncState& state);
    void handleSettingsBootstrapped(const SettingsBootstrapState& state);
    void handleStreamingServerConfigUpdated(const StreamingServerConfigState& state);
    void handleTidbSettingsUpdated(const TidbSettingsState& state);
    void handleVideoEngineSettingsUpdated(const VideoEngineSettingsState& state);
    void handleTorrentCacheSize(const QString& cacheSize);
    void handleStreamingLogsText(const QString& logsText);
    void handleProfileReset();

    QPointer<BridgeClient> m_bridge;
    BoardCatalogListModel* m_boardCatalogsModel = nullptr;
    QString m_interfaceLanguage;
    int m_seekDuration = 10;
    int m_seekShortDuration = 3;
    int m_nextVideoPopupDuration = 35;
    int m_subtitlesSize = 100;
    int m_subtitlesOffset = 5;
    bool m_subtitlesBold = false;
    QColor m_subtitlesTextColor = QColor::fromRgba(0xFFFFFFFFU);
    QColor m_subtitlesBackgroundColor = QColor::fromRgba(0x00000000U);
    QColor m_subtitlesOutlineColor = QColor::fromRgba(0xFF000000U);
    QString m_subtitlesLanguage;
    QString m_audioLanguage;
    bool m_hardwareAcceleration = true;
    bool m_bingeWatching = true;
    bool m_discordRpcEnabled = false;
    bool m_hideSpoilers = false;
    bool m_gamepadSupport = false;
    bool m_playInBackground = true;
    bool m_pauseOnMinimize = false;
    bool m_quitOnClose = true;
    bool m_escExitFullscreen = true;
    bool m_boardSpotlightEnabled = false;
    bool m_boardSpotlightShowCatalogRows = true;
    bool m_boardCatalogsLoaded = false;
    bool m_boardCatalogsLoadedAll = false;
    int m_boardSpotlightMaxCatalogs = 3;
    int m_boardSpotlightSelectedCount = 0;
    bool m_boardSpotlightHasCustomCatalogs = false;
    QString m_boardSpotlightCatalogsSummary;
    QString m_boardSpotlightPreviewBackgroundUrl;
    QString m_boardSpotlightPreviewLogoUrl;
    // Cached encoded preview sources (see DetailsController).
    mutable QString m_boardSpotlightPreviewBackgroundSource;
    mutable QString m_boardSpotlightPreviewLogoSource;
    QString m_boardSpotlightPreviewName;
    int m_boardSpotlightPreviewCount = 0;
    int m_interfaceScale = 100;
    QList<int> m_interfaceScaleOptions = {75, 100, 125, 150, 175};
    QString m_userId;
    bool m_traktAuthenticated = false;
    QString m_streamingServerUrl;
    QStringList m_streamingServerUrls;
    QString m_streamingServerStatus;
    QString m_streamingHttpsEndpoint;
    QStringList m_streamingHttpsEndpointOptions = {QStringLiteral("Disabled")};
    QString m_streamingTranscodeProfile;
    QStringList m_streamingTranscodeProfileOptions = {QStringLiteral("Disabled")};
    QStringList m_interfaceLanguageOptions;
    QString m_cacheSize;
    QStringList m_cacheSizeOptions = {QStringLiteral("No Caching"), QStringLiteral("2.0 GB"), QStringLiteral("5.0 GB"),
                                      QStringLiteral("10.0 GB"), QStringLiteral("Infinite")};
    QString m_cacheRoot;
    bool m_seedingEnabled = false;
    bool m_dhtEnabled = false;
    bool m_pexEnabled = false;
    bool m_lsdEnabled = false;
    QString m_serverVersion;
    QString m_torrentProfile;
    QStringList m_torrentProfileOptions = {QStringLiteral("Default"), QStringLiteral("Soft"), QStringLiteral("Fast"),
                                           QStringLiteral("Ultra Fast"), QStringLiteral("Custom")};
    QString m_streamingRemoteUrl;
    QString m_streamingLogsText;
    QString m_logLevel = QStringLiteral("info");
    bool m_proxyStreamsEnabled = false;
    QString m_btEncryptionMode = QStringLiteral("Allow");
    QStringList m_btEncryptionModeOptions = {QStringLiteral("Allow"), QStringLiteral("Require"),
                                             QStringLiteral("Disable")};
    bool m_btAnonymousMode = false;
    bool m_btAllowMultipleConnectionsPerIp = false;
    bool m_btValidateHttpsTrackers = true;
    bool m_btSsrfMitigation = true;
    QString m_btProxyType = QStringLiteral("None");
    QStringList m_btProxyTypeOptions = {
        QStringLiteral("None"),   QStringLiteral("SOCKS4"),
        QStringLiteral("SOCKS5"), QStringLiteral("SOCKS5 (Password)"),
        QStringLiteral("HTTP"),   QStringLiteral("HTTP (Password)"),
    };
    QString m_btProxyHost;
    int m_btProxyPort = 0;
    QString m_btProxyUsername;
    QString m_btProxyPassword;
    bool m_btProxyHostnames = false;
    bool m_btProxyPeerConnections = false;
    bool m_btProxyTrackerConnections = false;
    bool m_btProxySendHostInConnect = false;
    bool m_tidbHasApiKey = false;
    bool m_tidbShowIntro = true;
    bool m_tidbShowRecap = true;
    bool m_tidbShowCredits = true;
    bool m_tidbShowPreview = true;
    bool m_customTitlebar = true;
    QString m_videoRenderer = QStringLiteral("gpu-next");
    QStringList m_videoRendererOptions = {QStringLiteral("gpu-next"), QStringLiteral("gpu")};
    QString m_hwdecOverride = QStringLiteral("auto");
#if defined(Q_OS_WIN)
    QStringList m_hwdecOverrideOptions = {QStringLiteral("auto"),         QStringLiteral("d3d11va"),
                                          QStringLiteral("d3d11va-copy"), QStringLiteral("nvdec"),
                                          QStringLiteral("nvdec-copy"),   QStringLiteral("no")};
#else
    QStringList m_hwdecOverrideOptions = {QStringLiteral("auto"),       QStringLiteral("vaapi"),
                                          QStringLiteral("vaapi-copy"), QStringLiteral("nvdec"),
                                          QStringLiteral("nvdec-copy"), QStringLiteral("no")};
#endif
    bool m_displayResampleSync = false;
    QString m_interpolationMode = QStringLiteral("off");
    QStringList m_interpolationModeOptions = {QStringLiteral("off"), QStringLiteral("blend"), QStringLiteral("motion")};
    double m_motionStrength = 0.0;
    bool m_dvP7ElFallback = false;
    QString m_toneMapping = QStringLiteral("auto");
    QStringList m_toneMappingOptions = {QStringLiteral("auto"), QStringLiteral("bt.2446a"), QStringLiteral("st2094-40"),
                                        QStringLiteral("bt.2390")};
    QString m_targetPeak = QStringLiteral("auto");
    QStringList m_targetPeakOptions = {QStringLiteral("auto"), QStringLiteral("bright"), QStringLiteral("standard"),
                                       QStringLiteral("dark")};
    QString m_debandPreset = QStringLiteral("off");
    QStringList m_debandPresetOptions = {QStringLiteral("off"), QStringLiteral("low"), QStringLiteral("medium"),
                                         QStringLiteral("high")};
    QString m_deinterlaceMode = QStringLiteral("auto");
    QStringList m_deinterlaceModeOptions = {QStringLiteral("auto"), QStringLiteral("off")};
    QString m_scalingProfile = QStringLiteral("balanced");
    QStringList m_scalingProfileOptions = {QStringLiteral("battery"), QStringLiteral("balanced"),
                                           QStringLiteral("high-quality")};
    QString m_audioDevice = QStringLiteral("auto");
    bool m_audioPassthroughEnabled = false;
    QStringList m_audioPassthroughCodecs = {QStringLiteral("ac3"), QStringLiteral("eac3"), QStringLiteral("dts"),
                                            QStringLiteral("dts-hd"), QStringLiteral("truehd")};
    QStringList m_supportedPassthroughCodecs = {QStringLiteral("ac3"), QStringLiteral("eac3"), QStringLiteral("dts"),
                                                QStringLiteral("dts-hd"), QStringLiteral("truehd")};
    QString m_audioChannels = QStringLiteral("auto-safe");
    QStringList m_audioChannelsOptions = {QStringLiteral("auto-safe"), QStringLiteral("stereo"), QStringLiteral("mono"),
                                          QStringLiteral("5.1"), QStringLiteral("7.1")};
    bool m_audioNormalizeDownmix = false;
    QString m_audioLoudnessPreset = QStringLiteral("off");
    QStringList m_audioLoudnessPresetOptions = {QStringLiteral("off"), QStringLiteral("night"),
                                                QStringLiteral("broadcast")};
    int m_volumeMax = 150;
    QList<int> m_volumeMaxOptions = {100, 150, 200};
    bool m_audioPitchCorrection = true;
    QString m_subAssOverride = QStringLiteral("auto");
    QStringList m_subAssOverrideOptions = {QStringLiteral("auto"), QStringLiteral("no"), QStringLiteral("scale"),
                                           QStringLiteral("force"), QStringLiteral("strip")};
    double m_secondarySubScale = 1.0;
    int m_secondarySubPos = 0;
    QString m_subHdrPeak = QStringLiteral("auto");
    QStringList m_subHdrPeakOptions = {QStringLiteral("auto"), QStringLiteral("100"), QStringLiteral("150"),
                                       QStringLiteral("203")};
    bool m_subFixTiming = false;
    QString m_cachePreset = QStringLiteral("balanced");
    QStringList m_cachePresetOptions = {QStringLiteral("low"), QStringLiteral("balanced"), QStringLiteral("large")};
    QString m_seekPrecision = QStringLiteral("exact");
    QStringList m_seekPrecisionOptions = {QStringLiteral("exact"), QStringLiteral("keyframe")};
    QString m_screenshotFormat = QStringLiteral("png");
    QStringList m_screenshotFormatOptions = {QStringLiteral("png"), QStringLiteral("webp"), QStringLiteral("jxl")};
    QStringList m_customShaderPaths;
    QStringList m_advancedMpvOptions;
    QString m_advancedMpvOptionsError;
    QString m_appVersion;
    QString m_buildVersion;
};

} // namespace stremio::qt
