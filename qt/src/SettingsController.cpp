#include "SettingsController.h"

#include "BridgeClient.h"
#include "ControllerUtils.h"
#include "ThemeHelper.h"
#include "qt_bridge_cxx/lib.h"

#include <QByteArray>
#include <QClipboard>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QUrl>

#include <algorithm>
#include <cmath>

namespace stremio::qt {
SettingsController::SettingsController(BridgeClient* bridge, QObject* parent)
    : QObject(parent)
    , m_bridge(bridge)
    , m_boardCatalogsModel(new BoardCatalogListModel(this)) {
    if (m_bridge != nullptr) {
        connect(m_bridge, &BridgeClient::settingsSynced, this, &SettingsController::handleSettingsSynced);
        connect(m_bridge, &BridgeClient::boardCatalogsSynced, this, &SettingsController::handleBoardCatalogsSynced);
        connect(m_bridge, &BridgeClient::settingsBootstrapped, this, &SettingsController::handleSettingsBootstrapped);
        connect(m_bridge, &BridgeClient::streamingServerConfigUpdated, this,
                &SettingsController::handleStreamingServerConfigUpdated);
        connect(m_bridge, &BridgeClient::tidbSettingsUpdated, this, &SettingsController::handleTidbSettingsUpdated);
        connect(m_bridge, &BridgeClient::videoEngineSettingsUpdated, this,
                &SettingsController::handleVideoEngineSettingsUpdated);
        connect(m_bridge, &BridgeClient::torrentCacheSizeUpdated, this, &SettingsController::handleTorrentCacheSize);
        connect(m_bridge, &BridgeClient::streamingLogsTextUpdated, this, &SettingsController::handleStreamingLogsText);
        const QString currentSpec = m_bridge->logLevelSpec();
        if (logLevelOptions().contains(currentSpec)) {
            m_logLevel = currentSpec;
        } else {
            // A filtered spec (e.g. `info,enginefs=trace`) is not one of
            // the bare levels: show the custom-filter state instead of
            // pretending the level is the "info" default. The active
            // spec itself is left untouched until the user picks a
            // replacement level (see setLogLevel).
            m_logLevel = QStringLiteral("custom");
        }
        connect(m_bridge, &BridgeClient::profileSwitchedCleanup, this, &SettingsController::handleProfileReset);
        connect(m_bridge, &BridgeClient::loggedOut, this, &SettingsController::handleProfileReset);
        m_bridge->replaySettingsState();
        m_bridge->replayBoardCatalogsState();
    }
}

SettingsController* SettingsController::create(QQmlEngine* qmlEngine, QJSEngine* jsEngine) {
    return createBridgeController<SettingsController>(qmlEngine, jsEngine);
}

QString SettingsController::interfaceLanguage() const {
    return m_interfaceLanguage;
}

int SettingsController::seekDuration() const {
    return m_seekDuration;
}

int SettingsController::seekShortDuration() const {
    return m_seekShortDuration;
}

int SettingsController::nextVideoPopupDuration() const {
    return m_nextVideoPopupDuration;
}

int SettingsController::subtitlesSize() const {
    return m_subtitlesSize;
}

int SettingsController::subtitlesOffset() const {
    return m_subtitlesOffset;
}

bool SettingsController::subtitlesBold() const {
    return m_subtitlesBold;
}

QColor SettingsController::subtitlesTextColor() const {
    return m_subtitlesTextColor;
}

QColor SettingsController::subtitlesBackgroundColor() const {
    return m_subtitlesBackgroundColor;
}

QColor SettingsController::subtitlesOutlineColor() const {
    return m_subtitlesOutlineColor;
}

QString SettingsController::subtitlesLanguage() const {
    return m_subtitlesLanguage;
}

QString SettingsController::audioLanguage() const {
    return m_audioLanguage;
}

bool SettingsController::hardwareAcceleration() const {
    return m_hardwareAcceleration;
}

bool SettingsController::bingeWatching() const {
    return m_bingeWatching;
}

bool SettingsController::discordRpcEnabled() const {
    return m_discordRpcEnabled;
}

bool SettingsController::hideSpoilers() const {
    return m_hideSpoilers;
}

bool SettingsController::gamepadSupport() const {
    return m_gamepadSupport;
}

bool SettingsController::playInBackground() const {
    return m_playInBackground;
}

bool SettingsController::pauseOnMinimize() const {
    return m_pauseOnMinimize;
}

bool SettingsController::quitOnClose() const {
    return m_quitOnClose;
}

bool SettingsController::escExitFullscreen() const {
    return m_escExitFullscreen;
}

bool SettingsController::customTitlebar() const {
    return m_customTitlebar;
}

bool SettingsController::boardSpotlightEnabled() const {
    return m_boardSpotlightEnabled;
}

bool SettingsController::boardSpotlightShowCatalogRows() const {
    return m_boardSpotlightShowCatalogRows;
}

bool SettingsController::boardCatalogsLoaded() const {
    return m_boardCatalogsLoaded;
}

bool SettingsController::boardCatalogsLoadedAll() const {
    return m_boardCatalogsLoadedAll;
}

int SettingsController::boardSpotlightMaxCatalogs() const {
    return m_boardSpotlightMaxCatalogs;
}

int SettingsController::boardSpotlightSelectedCount() const {
    return m_boardSpotlightSelectedCount;
}

bool SettingsController::boardSpotlightHasCustomCatalogs() const {
    return m_boardSpotlightHasCustomCatalogs;
}

QString SettingsController::boardSpotlightCatalogsSummary() const {
    return m_boardSpotlightCatalogsSummary;
}

QString SettingsController::boardSpotlightPreviewBackgroundSource() const {
    return m_boardSpotlightPreviewBackgroundSource;
}

QString SettingsController::boardSpotlightPreviewLogoSource() const {
    return m_boardSpotlightPreviewLogoSource;
}

QString SettingsController::boardSpotlightPreviewName() const {
    return m_boardSpotlightPreviewName;
}

int SettingsController::boardSpotlightPreviewCount() const {
    return m_boardSpotlightPreviewCount;
}

BoardCatalogListModel* SettingsController::boardCatalogsModel() const {
    return m_boardCatalogsModel;
}

int SettingsController::interfaceScale() const {
    return m_interfaceScale;
}

QList<int> SettingsController::interfaceScaleOptions() const {
    return m_interfaceScaleOptions;
}

QString SettingsController::userId() const {
    return m_userId;
}

bool SettingsController::traktAuthenticated() const {
    return m_traktAuthenticated;
}

QString SettingsController::streamingServerUrl() const {
    return m_streamingServerUrl;
}

QStringList SettingsController::streamingServerUrls() const {
    return m_streamingServerUrls;
}

QString SettingsController::streamingServerStatus() const {
    return m_streamingServerStatus;
}

QString SettingsController::streamingHttpsEndpoint() const {
    return m_streamingHttpsEndpoint;
}

QStringList SettingsController::streamingHttpsEndpointOptions() const {
    return m_streamingHttpsEndpointOptions;
}

QString SettingsController::streamingTranscodeProfile() const {
    return m_streamingTranscodeProfile;
}

QStringList SettingsController::streamingTranscodeProfileOptions() const {
    return m_streamingTranscodeProfileOptions;
}

QStringList SettingsController::interfaceLanguageOptions() const {
    return m_interfaceLanguageOptions;
}

QString SettingsController::cacheSize() const {
    return m_cacheSize;
}

QStringList SettingsController::cacheSizeOptions() const {
    if (!m_cacheSize.isEmpty() && !m_cacheSizeOptions.contains(m_cacheSize)) {
        QStringList options = m_cacheSizeOptions;
        options.append(m_cacheSize);
        return options;
    }
    return m_cacheSizeOptions;
}

QString SettingsController::cacheRoot() const {
    return m_cacheRoot;
}

bool SettingsController::seedingEnabled() const {
    return m_seedingEnabled;
}

bool SettingsController::dhtEnabled() const {
    return m_dhtEnabled;
}

bool SettingsController::pexEnabled() const {
    return m_pexEnabled;
}

bool SettingsController::lsdEnabled() const {
    return m_lsdEnabled;
}

QString SettingsController::serverVersion() const {
    return m_serverVersion;
}

QString SettingsController::torrentProfile() const {
    return m_torrentProfile;
}

QStringList SettingsController::torrentProfileOptions() const {
    return m_torrentProfileOptions;
}

QString SettingsController::streamingRemoteUrl() const {
    return m_streamingRemoteUrl;
}

QString SettingsController::streamingLogsText() const {
    return m_streamingLogsText;
}

QString SettingsController::logLevel() const {
    return m_logLevel;
}

QStringList SettingsController::logLevelOptions() const {
    // "custom" is a display-only state for filtered specs; it is never
    // applied as a filter (setLogLevel ignores it).
    return {QStringLiteral("off"),   QStringLiteral("error"), QStringLiteral("warn"),  QStringLiteral("info"),
            QStringLiteral("debug"), QStringLiteral("trace"), QStringLiteral("custom")};
}

void SettingsController::setLogLevel(const QString& spec) {
    if (spec == QLatin1String("custom")) {
        // Display-only: keep the active filtered spec unchanged until
        // the user selects an actual bare level.
        return;
    }
    if (!logLevelOptions().contains(spec)) {
        return;
    }
    // Applies live through the reloadable tracing filter (also re-seeds
    // Qt logging rules through the message handler path on next start).
    const bool applied = m_bridge != nullptr && m_bridge->setLogLevel(spec);
    if (applied && m_logLevel != spec) {
        m_logLevel = spec;
        emit logLevelChanged();
    }
}

bool SettingsController::proxyStreamsEnabled() const {
    return m_proxyStreamsEnabled;
}

QString SettingsController::btEncryptionMode() const {
    return m_btEncryptionMode;
}

QStringList SettingsController::btEncryptionModeOptions() const {
    return m_btEncryptionModeOptions;
}

bool SettingsController::btAnonymousMode() const {
    return m_btAnonymousMode;
}

bool SettingsController::btAllowMultipleConnectionsPerIp() const {
    return m_btAllowMultipleConnectionsPerIp;
}

bool SettingsController::btValidateHttpsTrackers() const {
    return m_btValidateHttpsTrackers;
}

bool SettingsController::btSsrfMitigation() const {
    return m_btSsrfMitigation;
}

QString SettingsController::btProxyType() const {
    return m_btProxyType;
}

QStringList SettingsController::btProxyTypeOptions() const {
    return m_btProxyTypeOptions;
}

QString SettingsController::btProxyHost() const {
    return m_btProxyHost;
}

int SettingsController::btProxyPort() const {
    return m_btProxyPort;
}

QString SettingsController::btProxyUsername() const {
    return m_btProxyUsername;
}

QString SettingsController::btProxyPassword() const {
    return m_btProxyPassword;
}

bool SettingsController::btProxyHostnames() const {
    return m_btProxyHostnames;
}

bool SettingsController::btProxyPeerConnections() const {
    return m_btProxyPeerConnections;
}

bool SettingsController::btProxyTrackerConnections() const {
    return m_btProxyTrackerConnections;
}

bool SettingsController::btProxySendHostInConnect() const {
    return m_btProxySendHostInConnect;
}

bool SettingsController::tidbHasApiKey() const {
    return m_tidbHasApiKey;
}

bool SettingsController::tidbShowIntro() const {
    return m_tidbShowIntro;
}

bool SettingsController::tidbShowRecap() const {
    return m_tidbShowRecap;
}

bool SettingsController::tidbShowCredits() const {
    return m_tidbShowCredits;
}

bool SettingsController::tidbShowPreview() const {
    return m_tidbShowPreview;
}

QString SettingsController::videoRenderer() const {
    return m_videoRenderer;
}

QStringList SettingsController::videoRendererOptions() const {
    return m_videoRendererOptions;
}

QString SettingsController::hwdecOverride() const {
    return m_hwdecOverride;
}

QStringList SettingsController::hwdecOverrideOptions() const {
    return m_hwdecOverrideOptions;
}

bool SettingsController::displayResampleSync() const {
    return m_displayResampleSync;
}

QString SettingsController::interpolationMode() const {
    return m_interpolationMode;
}

QStringList SettingsController::interpolationModeOptions() const {
    return m_interpolationModeOptions;
}

double SettingsController::motionStrength() const {
    return m_motionStrength;
}

bool SettingsController::dvP7ElFallback() const {
    return m_dvP7ElFallback;
}

QString SettingsController::toneMapping() const {
    return m_toneMapping;
}

QStringList SettingsController::toneMappingOptions() const {
    return m_toneMappingOptions;
}

QString SettingsController::targetPeak() const {
    return m_targetPeak;
}

QStringList SettingsController::targetPeakOptions() const {
    return m_targetPeakOptions;
}

QString SettingsController::debandPreset() const {
    return m_debandPreset;
}

QStringList SettingsController::debandPresetOptions() const {
    return m_debandPresetOptions;
}

QString SettingsController::deinterlaceMode() const {
    return m_deinterlaceMode;
}

QStringList SettingsController::deinterlaceModeOptions() const {
    return m_deinterlaceModeOptions;
}

QString SettingsController::scalingProfile() const {
    return m_scalingProfile;
}

QStringList SettingsController::scalingProfileOptions() const {
    return m_scalingProfileOptions;
}

QString SettingsController::audioDevice() const {
    return m_audioDevice;
}

bool SettingsController::audioPassthroughEnabled() const {
    return m_audioPassthroughEnabled;
}

QStringList SettingsController::audioPassthroughCodecs() const {
    return m_audioPassthroughCodecs;
}

QStringList SettingsController::supportedPassthroughCodecs() const {
    return m_supportedPassthroughCodecs;
}

QString SettingsController::audioChannels() const {
    return m_audioChannels;
}

QStringList SettingsController::audioChannelsOptions() const {
    return m_audioChannelsOptions;
}

bool SettingsController::audioNormalizeDownmix() const {
    return m_audioNormalizeDownmix;
}

QString SettingsController::audioLoudnessPreset() const {
    return m_audioLoudnessPreset;
}

QStringList SettingsController::audioLoudnessPresetOptions() const {
    return m_audioLoudnessPresetOptions;
}

int SettingsController::volumeMax() const {
    return m_volumeMax;
}

QList<int> SettingsController::volumeMaxOptions() const {
    return m_volumeMaxOptions;
}

bool SettingsController::audioPitchCorrection() const {
    return m_audioPitchCorrection;
}

QString SettingsController::subAssOverride() const {
    return m_subAssOverride;
}

QStringList SettingsController::subAssOverrideOptions() const {
    return m_subAssOverrideOptions;
}

double SettingsController::secondarySubScale() const {
    return m_secondarySubScale;
}

int SettingsController::secondarySubPos() const {
    return m_secondarySubPos;
}

QString SettingsController::subHdrPeak() const {
    return m_subHdrPeak;
}

QStringList SettingsController::subHdrPeakOptions() const {
    return m_subHdrPeakOptions;
}

bool SettingsController::subFixTiming() const {
    return m_subFixTiming;
}

QString SettingsController::cachePreset() const {
    return m_cachePreset;
}

QStringList SettingsController::cachePresetOptions() const {
    return m_cachePresetOptions;
}

QString SettingsController::seekPrecision() const {
    return m_seekPrecision;
}

QStringList SettingsController::seekPrecisionOptions() const {
    return m_seekPrecisionOptions;
}

QString SettingsController::screenshotFormat() const {
    return m_screenshotFormat;
}

QStringList SettingsController::screenshotFormatOptions() const {
    return m_screenshotFormatOptions;
}

QStringList SettingsController::customShaderPaths() const {
    return m_customShaderPaths;
}

QString SettingsController::customShaderPathsText() const {
    return m_customShaderPaths.join(QLatin1Char('\n'));
}

QStringList SettingsController::advancedMpvOptions() const {
    return m_advancedMpvOptions;
}

QString SettingsController::advancedMpvOptionsText() const {
    return m_advancedMpvOptions.join(QLatin1Char('\n'));
}

QString SettingsController::advancedMpvOptionsError() const {
    return m_advancedMpvOptionsError;
}

QString SettingsController::appVersion() const {
    return m_appVersion;
}

QString SettingsController::buildVersion() const {
    return m_buildVersion;
}

void SettingsController::changeInterfaceLanguage(const QString& lang) {
    dispatchString(m_bridge.data(), lang,
                   [](const auto& session, rust::Str value) { session.settings_change_interface_language(value); });
}

void SettingsController::changeSeekDuration(int value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([value](const auto& session) { session.settings_change_seek_duration(value); });
    }
}

void SettingsController::changeSeekShortDuration(int value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [value](const auto& session) { session.settings_change_seek_short_duration(value); });
    }
}

void SettingsController::changeNextVideoPopupDuration(int value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [value](const auto& session) { session.settings_change_next_video_popup_duration(value); });
    }
}

void SettingsController::changeSubtitlesSize(int value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([value](const auto& session) { session.settings_change_subtitles_size(value); });
    }
}

void SettingsController::changeSubtitlesOffset(int value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([value](const auto& session) { session.settings_change_subtitles_offset(value); });
    }
}

void SettingsController::changeSubtitlesBold(bool value) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([value](const auto& session) { session.settings_change_subtitles_bold(value); });
    }
}

void SettingsController::changeSubtitlesTextColor(const QColor& value) {
    if (!value.isValid()) {
        return;
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [value](const auto& session) { session.settings_change_subtitles_text_color(value.rgba()); });
    }
}

void SettingsController::changeSubtitlesBackgroundColor(const QColor& value) {
    if (!value.isValid()) {
        return;
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [value](const auto& session) { session.settings_change_subtitles_background_color(value.rgba()); });
    }
}

void SettingsController::changeSubtitlesOutlineColor(const QColor& value) {
    if (!value.isValid()) {
        return;
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [value](const auto& session) { session.settings_change_subtitles_outline_color(value.rgba()); });
    }
}

void SettingsController::changeSubtitlesLanguage(const QString& lang) {
    dispatchString(m_bridge.data(), lang,
                   [](const auto& session, rust::Str value) { session.settings_change_subtitles_language(value); });
}

void SettingsController::changeAudioLanguage(const QString& lang) {
    dispatchString(m_bridge.data(), lang,
                   [](const auto& session, rust::Str value) { session.settings_change_audio_language(value); });
}

void SettingsController::changeTorrentProfile(const QString& profile) {
    if (profile.trimmed().compare(QStringLiteral("Custom"), Qt::CaseInsensitive) == 0) {
        return;
    }
    dispatchString(m_bridge.data(), profile,
                   [](const auto& session, rust::Str value) { session.settings_change_torrent_profile(value); });
}

void SettingsController::setHardwareAcceleration(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_hardware_acceleration(enabled);
        }) &&
        m_hardwareAcceleration != enabled) {
        m_hardwareAcceleration = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setBingeWatching(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_binge_watching(enabled);
        }) &&
        m_bingeWatching != enabled) {
        m_bingeWatching = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setDiscordRpcEnabled(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_discord_rpc_enabled(enabled);
        }) &&
        m_discordRpcEnabled != enabled) {
        m_discordRpcEnabled = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setHideSpoilers(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_hide_spoilers(enabled);
        }) &&
        m_hideSpoilers != enabled) {
        m_hideSpoilers = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setGamepadSupport(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_gamepad_support(enabled);
        }) &&
        m_gamepadSupport != enabled) {
        m_gamepadSupport = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setPlayInBackground(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_play_in_background(val); }) &&
        m_playInBackground != enabled) {
        m_playInBackground = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setPauseOnMinimize(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_pause_on_minimize(enabled);
        }) &&
        m_pauseOnMinimize != enabled) {
        m_pauseOnMinimize = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setQuitOnClose(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_quit_on_close(enabled);
        }) &&
        m_quitOnClose != enabled) {
        m_quitOnClose = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setEscExitFullscreen(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_esc_exit_fullscreen(val); }) &&
        m_escExitFullscreen != enabled) {
        m_escExitFullscreen = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setCustomTitlebar(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_custom_titlebar(val); }) &&
        m_customTitlebar != enabled) {
        m_customTitlebar = enabled;
        emit customTitlebarChanged();
    }
}

void SettingsController::changeVideoRenderer(const QString& renderer) {
    const QString normalized =
        renderer.trimmed().toLower() == QLatin1String("gpu") ? QStringLiteral("gpu") : QStringLiteral("gpu-next");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_video_renderer(val); }) &&
        m_videoRenderer != normalized) {
        m_videoRenderer = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeHwdecOverride(const QString& hwdec) {
    const QString lowered = hwdec.trimmed().toLower();
    const QString normalized = m_hwdecOverrideOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_hwdec_override(val); }) &&
        m_hwdecOverride != normalized) {
        m_hwdecOverride = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setDisplayResampleSync(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_display_resample_sync(val); }) &&
        m_displayResampleSync != enabled) {
        m_displayResampleSync = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeInterpolationMode(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    const QString normalized = m_interpolationModeOptions.contains(lowered) ? lowered : QStringLiteral("off");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_interpolation_mode(val); }) &&
        m_interpolationMode != normalized) {
        m_interpolationMode = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setMotionStrength(double strength) {
    const float clamped = static_cast<float>(std::clamp(std::isfinite(strength) ? strength : 0.0, -1.0, 1.0));
    if (dispatch(m_bridge.data(),
                 [clamped](const auto& session) { session.settings_change_motion_strength(clamped); }) &&
        std::abs(m_motionStrength - static_cast<double>(clamped)) > 0.001) {
        m_motionStrength = static_cast<double>(clamped);
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setDvP7ElFallback(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_dv_p7_el_fallback(val); }) &&
        m_dvP7ElFallback != enabled) {
        m_dvP7ElFallback = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeToneMapping(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    const QString normalized = m_toneMappingOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_tone_mapping(val); }) &&
        m_toneMapping != normalized) {
        m_toneMapping = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeTargetPeak(const QString& peak) {
    const QString lowered = peak.trimmed().toLower();
    const QString normalized = m_targetPeakOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_target_peak(val); }) &&
        m_targetPeak != normalized) {
        m_targetPeak = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeDebandPreset(const QString& preset) {
    const QString lowered = preset.trimmed().toLower();
    const QString normalized = m_debandPresetOptions.contains(lowered) ? lowered : QStringLiteral("off");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_deband_preset(val); }) &&
        m_debandPreset != normalized) {
        m_debandPreset = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeDeinterlaceMode(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    const QString normalized = m_deinterlaceModeOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_deinterlace_mode(val); }) &&
        m_deinterlaceMode != normalized) {
        m_deinterlaceMode = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeScalingProfile(const QString& profile) {
    const QString lowered = profile.trimmed().toLower();
    const QString normalized = m_scalingProfileOptions.contains(lowered) ? lowered : QStringLiteral("balanced");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_scaling_profile(val); }) &&
        m_scalingProfile != normalized) {
        m_scalingProfile = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeAudioDevice(const QString& deviceId) {
    const QString trimmed = deviceId.trimmed();
    const QString normalized = trimmed.isEmpty() ? QStringLiteral("auto") : trimmed;
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_audio_device(val); }) &&
        m_audioDevice != normalized) {
        m_audioDevice = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setAudioPassthroughEnabled(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_audio_passthrough_enabled(val); }) &&
        m_audioPassthroughEnabled != enabled) {
        m_audioPassthroughEnabled = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setAudioPassthroughCodecEnabled(const QString& codec, bool enabled) {
    const QString lowered = codec.trimmed().toLower();
    if (!m_supportedPassthroughCodecs.contains(lowered)) {
        return;
    }
    QStringList next = m_audioPassthroughCodecs;
    if (enabled && !next.contains(lowered)) {
        next.append(lowered);
    } else if (!enabled) {
        next.removeAll(lowered);
    }
    const auto vec = toRustStringVec(next);
    if (dispatch(m_bridge.data(),
                 [&vec](const auto& session) { session.settings_change_audio_passthrough_codecs(vec); })) {
        m_audioPassthroughCodecs = next;
        emit videoEngineSettingsChanged();
    }
}

bool SettingsController::hasPassthroughCodec(const QString& codec) const {
    return m_audioPassthroughCodecs.contains(codec.trimmed().toLower());
}

void SettingsController::changeAudioChannels(const QString& channels) {
    const QString lowered = channels.trimmed().toLower();
    const QString normalized = m_audioChannelsOptions.contains(lowered) ? lowered : QStringLiteral("auto-safe");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_audio_channels(val); }) &&
        m_audioChannels != normalized) {
        m_audioChannels = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setAudioNormalizeDownmix(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_audio_normalize_downmix(val); }) &&
        m_audioNormalizeDownmix != enabled) {
        m_audioNormalizeDownmix = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeAudioLoudnessPreset(const QString& preset) {
    const QString lowered = preset.trimmed().toLower();
    const QString normalized = m_audioLoudnessPresetOptions.contains(lowered) ? lowered : QStringLiteral("off");
    if (dispatchString(
            m_bridge.data(), normalized,
            [](const auto& session, rust::Str val) { session.settings_change_audio_loudness_preset(val); }) &&
        m_audioLoudnessPreset != normalized) {
        m_audioLoudnessPreset = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeVolumeMax(int volumeMax) {
    const std::uint16_t normalized = volumeMax == 100 ? 100 : (volumeMax == 200 ? 200 : 150);
    if (dispatch(m_bridge.data(),
                 [normalized](const auto& session) { session.settings_change_volume_max(normalized); }) &&
        m_volumeMax != static_cast<int>(normalized)) {
        m_volumeMax = static_cast<int>(normalized);
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setAudioPitchCorrection(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_audio_pitch_correction(val); }) &&
        m_audioPitchCorrection != enabled) {
        m_audioPitchCorrection = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeSubAssOverride(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    const QString normalized = m_subAssOverrideOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_sub_ass_override(val); }) &&
        m_subAssOverride != normalized) {
        m_subAssOverride = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setSecondarySubScale(double scale) {
    const float clamped = static_cast<float>(std::clamp(std::isfinite(scale) ? scale : 1.0, 0.5, 2.0));
    if (dispatch(m_bridge.data(),
                 [clamped](const auto& session) { session.settings_change_secondary_sub_scale(clamped); }) &&
        std::abs(m_secondarySubScale - static_cast<double>(clamped)) > 0.001) {
        m_secondarySubScale = static_cast<double>(clamped);
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setSecondarySubPos(int pos) {
    const std::uint8_t clamped = static_cast<std::uint8_t>(std::clamp(pos, 0, 100));
    if (dispatch(m_bridge.data(),
                 [clamped](const auto& session) { session.settings_change_secondary_sub_pos(clamped); }) &&
        m_secondarySubPos != static_cast<int>(clamped)) {
        m_secondarySubPos = static_cast<int>(clamped);
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeSubHdrPeak(const QString& peak) {
    const QString lowered = peak.trimmed().toLower();
    const QString normalized = m_subHdrPeakOptions.contains(lowered) ? lowered : QStringLiteral("auto");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_sub_hdr_peak(val); }) &&
        m_subHdrPeak != normalized) {
        m_subHdrPeak = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setSubFixTiming(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_sub_fix_timing(val); }) &&
        m_subFixTiming != enabled) {
        m_subFixTiming = enabled;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeCachePreset(const QString& preset) {
    const QString lowered = preset.trimmed().toLower();
    const QString normalized = m_cachePresetOptions.contains(lowered) ? lowered : QStringLiteral("balanced");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_cache_preset(val); }) &&
        m_cachePreset != normalized) {
        m_cachePreset = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeSeekPrecision(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    const QString normalized = m_seekPrecisionOptions.contains(lowered) ? lowered : QStringLiteral("exact");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_seek_precision(val); }) &&
        m_seekPrecision != normalized) {
        m_seekPrecision = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::changeScreenshotFormat(const QString& format) {
    const QString lowered = format.trimmed().toLower();
    const QString normalized = m_screenshotFormatOptions.contains(lowered) ? lowered : QStringLiteral("png");
    if (dispatchString(m_bridge.data(), normalized,
                       [](const auto& session, rust::Str val) { session.settings_change_screenshot_format(val); }) &&
        m_screenshotFormat != normalized) {
        m_screenshotFormat = normalized;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setCustomShaderPathsText(const QString& text) {
    QStringList lines;
    for (const QString& line : text.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) {
            lines.append(trimmed);
        }
    }
    const auto vec = toRustStringVec(lines);
    if (dispatch(m_bridge.data(), [&vec](const auto& session) { session.settings_change_custom_shader_paths(vec); })) {
        m_customShaderPaths = lines;
        emit videoEngineSettingsChanged();
    }
}

void SettingsController::setAdvancedMpvOptionsText(const QString& text) {
    QStringList lines;
    for (const QString& line : text.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) {
            lines.append(trimmed);
        }
    }
    const auto vec = toRustStringVec(lines);
    QStringList rejected;
    const bool ok = dispatch(m_bridge.data(), [&vec, &rejected](const auto& session) {
        const auto res = session.settings_change_advanced_mpv_options(vec);
        for (const auto& item : res) {
            rejected.append(QString::fromUtf8(item.data(), static_cast<qsizetype>(item.size())));
        }
    });
    if (ok) {
        const QString errorMsg = rejected.isEmpty() ? QString() : rejected.join(QStringLiteral("; "));
        if (m_advancedMpvOptionsError != errorMsg) {
            m_advancedMpvOptionsError = errorMsg;
            emit advancedMpvOptionsErrorChanged();
        }
    }
}

void SettingsController::clearAdvancedMpvOptionsError() {
    if (!m_advancedMpvOptionsError.isEmpty()) {
        m_advancedMpvOptionsError.clear();
        emit advancedMpvOptionsErrorChanged();
    }
}

void SettingsController::setBoardSpotlightEnabled(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool val) { session.settings_change_board_spotlight_enabled(val); }) &&
        m_boardSpotlightEnabled != enabled) {
        m_boardSpotlightEnabled = enabled;
        emit settingsChanged();
    }
}

void SettingsController::setBoardSpotlightShowCatalogRows(bool show) {
    if (dispatchBool(
            m_bridge.data(), show,
            [](const auto& session, bool val) { session.settings_change_board_spotlight_show_catalog_rows(val); }) &&
        m_boardSpotlightShowCatalogRows != show) {
        m_boardSpotlightShowCatalogRows = show;
        emit settingsChanged();
    }
}

void SettingsController::loadBoardCatalogs(bool loadAll) {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([loadAll](const auto& session) { session.settings_load_board_catalogs(loadAll); });
}

void SettingsController::unloadBoardCatalogs() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.settings_unload_board_catalogs(); });
}

void SettingsController::toggleBoardSpotlightCatalog(const QString& addonBase, const QString& catalogType,
                                                     const QString& catalogId) {
    if (m_bridge.isNull()) {
        return;
    }
    const QByteArray baseUtf8 = addonBase.toUtf8();
    const QByteArray typeUtf8 = catalogType.toUtf8();
    const QByteArray idUtf8 = catalogId.toUtf8();
    m_bridge->withActiveSession([&baseUtf8, &typeUtf8, &idUtf8](const auto& session) {
        session.settings_toggle_board_spotlight_catalog(toRustStr(baseUtf8), toRustStr(typeUtf8), toRustStr(idUtf8));
    });
}

void SettingsController::resetBoardSpotlightCatalogs() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.settings_reset_board_spotlight_catalogs(); });
}

void SettingsController::changeInterfaceScale(int scale) {
    const int normalized = m_interfaceScaleOptions.contains(scale) ? scale : 100;
    if (!m_bridge.isNull() && m_bridge->withActiveSession([normalized](const auto& session) {
            session.settings_change_interface_scale(static_cast<std::uint8_t>(normalized));
        }) &&
        m_interfaceScale != normalized) {
        m_interfaceScale = normalized;
        emit settingsChanged();
    }
}

void SettingsController::stepInterfaceScale(int delta) {
    // delta==0 is the Ctrl+0 reset-zoom shortcut (see Main.qml), not a
    // no-op step: it always returns to 100%.
    if (delta == 0) {
        changeInterfaceScale(100);
        return;
    }
    const qsizetype currentIdx = m_interfaceScaleOptions.indexOf(m_interfaceScale);
    const qsizetype baseIdx = currentIdx >= 0 ? currentIdx : m_interfaceScaleOptions.indexOf(100);
    const qsizetype nextIdx =
        std::clamp(baseIdx + (delta > 0 ? 1 : -1), qsizetype(0), m_interfaceScaleOptions.size() - 1);
    changeInterfaceScale(m_interfaceScaleOptions.at(nextIdx));
}

void SettingsController::setSeedingEnabled(bool enabled) {
    if (!m_bridge.isNull() && m_bridge->withActiveSession([enabled](const auto& session) {
            session.settings_change_seeding_enabled(enabled);
        }) &&
        m_seedingEnabled != enabled) {
        m_seedingEnabled = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setDhtEnabled(bool enabled) {
    if (!m_bridge.isNull() &&
        m_bridge->withActiveSession([enabled](const auto& session) { session.settings_change_dht_enabled(enabled); }) &&
        m_dhtEnabled != enabled) {
        m_dhtEnabled = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setPexEnabled(bool enabled) {
    if (!m_bridge.isNull() &&
        m_bridge->withActiveSession([enabled](const auto& session) { session.settings_change_pex_enabled(enabled); }) &&
        m_pexEnabled != enabled) {
        m_pexEnabled = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setLsdEnabled(bool enabled) {
    if (!m_bridge.isNull() &&
        m_bridge->withActiveSession([enabled](const auto& session) { session.settings_change_lsd_enabled(enabled); }) &&
        m_lsdEnabled != enabled) {
        m_lsdEnabled = enabled;
        emit streamingChanged();
    }
}

void SettingsController::clearSearchHistory() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_clear_search_history(); });
    }
}

void SettingsController::toggleTrakt() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_toggle_trakt(); });
    }
}

void SettingsController::subscribeCalendar() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_subscribe_calendar(); });
    }
}

void SettingsController::openChangePassword(const QString& email) {
    const QString trimmed = email.trimmed();
    if (trimmed.isEmpty()) {
        return;
    }
    const QString encoded = QString::fromUtf8(QUrl::toPercentEncoding(trimmed));
    QDesktopServices::openUrl(QUrl(QStringLiteral("https://www.strem.io/reset-password/") + encoded));
}

void SettingsController::copyText(const QString& text) {
    if (QClipboard* clipboard = QGuiApplication::clipboard(); clipboard != nullptr && !text.isEmpty()) {
        clipboard->setText(text);
    }
}

void SettingsController::copyVersionDetails() {
    QStringList lines = {
        QStringLiteral("App Version: %1").arg(m_appVersion),
        QStringLiteral("Build Version: %1").arg(m_buildVersion),
    };
    if (!m_serverVersion.isEmpty()) {
        lines.append(QStringLiteral("Server Version: %1").arg(m_serverVersion));
    }
    copyText(lines.join(QLatin1Char('\n')));
}

void SettingsController::exportData() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.export_account_data(); });
    }
}

bool SettingsController::addStreamingServerUrl(const QString& value) {
    const QUrl parsed(value.trimmed());
    const bool valid = parsed.isValid() &&
                       (parsed.scheme() == QLatin1String("http") || parsed.scheme() == QLatin1String("https")) &&
                       !parsed.host().isEmpty();
    if (!valid) {
        return false;
    }
    return dispatchString(m_bridge.data(), value,
                          [](const auto& session, rust::Str url) { session.settings_add_streaming_server_url(url); });
}

void SettingsController::selectStreamingServerUrl(const QString& value) {
    const QUrl parsed(value.trimmed());
    const bool validScheme =
        parsed.isValid() && (parsed.scheme() == QLatin1String("http") || parsed.scheme() == QLatin1String("https"));
    if (dispatchString(m_bridge.data(), value,
                       [](const auto& session, rust::Str url) { session.settings_select_streaming_server_url(url); }) &&
        validScheme && m_streamingServerUrl != parsed.toString()) {
        m_streamingServerUrl = parsed.toString();
        m_streamingServerStatus = QStringLiteral("Loading");
        emit settingsChanged();
    }
}

void SettingsController::reloadStreamingServer() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_reload_streaming_server(); });
        m_streamingServerStatus = QStringLiteral("Loading");
        emit settingsChanged();
    }
}

void SettingsController::deleteStreamingServerUrl(const QString& value) {
    dispatchString(m_bridge.data(), value,
                   [](const auto& session, rust::Str url) { session.settings_delete_streaming_server_url(url); });
}

bool SettingsController::isDefaultStreamingServerUrl(const QString& value) const {
    QUrl parsed(value.trimmed());
    if (!parsed.isValid()) {
        return false;
    }
    // QUrl keeps an empty path distinct from "/"; both spellings name
    // the same default endpoint.
    if (parsed.path().isEmpty()) {
        parsed.setPath(QStringLiteral("/"));
    }
    return parsed == QUrl(QStringLiteral("http://127.0.0.1:11470/"));
}

void SettingsController::changeCacheRoot(const QString& path) {
    QString normalized = path.trimmed();
    if (normalized.startsWith(QStringLiteral("file://"))) {
        const QUrl url(normalized);
        if (url.isLocalFile()) {
            normalized = url.toLocalFile();
        }
    }
    if (normalized.isEmpty()) {
        return;
    }
    // Dispatch only: m_cacheRoot moves when the server confirms the
    // new root through handleStreamingServerConfigUpdated, never
    // optimistically on selection.
    dispatchString(m_bridge.data(), normalized,
                   [](const auto& session, rust::Str dir) { session.settings_change_cache_root(dir); });
}

void SettingsController::changeCacheRootUrl(const QUrl& url) {
    if (url.isLocalFile()) {
        changeCacheRoot(url.toLocalFile());
    } else if (url.isValid()) {
        changeCacheRoot(url.toString());
    }
}

void SettingsController::changeStreamingHttpsEndpoint(const QString& value) {
    dispatchString(m_bridge.data(), value, [](const auto& session, rust::Str endpoint) {
        session.settings_change_streaming_https_endpoint(endpoint);
    });
}

void SettingsController::changeStreamingTranscodeProfile(const QString& value) {
    dispatchString(m_bridge.data(), value, [](const auto& session, rust::Str profile) {
        session.settings_change_streaming_transcode_profile(profile);
    });
}

void SettingsController::applyCacheSettings(double gb) {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession(
            [gb](const auto& session) { session.settings_apply_cache_settings(static_cast<float>(gb)); });
    }
}

bool SettingsController::applyCacheSettingsText(const QString& text) {
    bool ok = false;
    const double gb = text.toDouble(&ok);
    // Zero disables caching in the streaming server, so accept it
    // alongside positive sizes; reject negative or non-finite input.
    if (ok && std::isfinite(gb) && gb >= 0 && !m_bridge.isNull()) {
        applyCacheSettings(gb);
        return true;
    }
    return false;
}

void SettingsController::changeCacheSize(const QString& option) {
    const QString trimmed = option.trimmed();
    if (trimmed.compare(QStringLiteral("No Caching"), Qt::CaseInsensitive) == 0) {
        applyCacheSettings(0.0);
        return;
    }
    if (trimmed.compare(QStringLiteral("Infinite"), Qt::CaseInsensitive) == 0) {
        applyCacheSettings(-1.0);
        return;
    }
    const QStringList parts = trimmed.split(QLatin1Char(' '), Qt::SkipEmptyParts);
    if (!parts.isEmpty()) {
        applyCacheSettingsText(parts.first());
    }
}

void SettingsController::copyRemoteUrl() {
    dispatchString(m_bridge.data(), m_streamingRemoteUrl,
                   [](const auto& session, rust::Str value) { session.settings_copy_remote_url(value); });
}

void SettingsController::refreshLogs() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_refresh_logs(); });
    }
}

void SettingsController::openLogsFolder() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.settings_open_logs_folder(); });
    }
}

void SettingsController::changeTidbApiKey(const QString& value) {
    dispatchString(m_bridge.data(), value,
                   [](const auto& session, rust::Str key) { session.settings_change_tidb_api_key(key); });
}

void SettingsController::setTidbShowIntro(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_tidb_show_intro(v); }) &&
        m_tidbShowIntro != enabled) {
        m_tidbShowIntro = enabled;
        emit tidbChanged();
    }
}

void SettingsController::setTidbShowRecap(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_tidb_show_recap(v); }) &&
        m_tidbShowRecap != enabled) {
        m_tidbShowRecap = enabled;
        emit tidbChanged();
    }
}

void SettingsController::setTidbShowCredits(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_tidb_show_credits(v); }) &&
        m_tidbShowCredits != enabled) {
        m_tidbShowCredits = enabled;
        emit tidbChanged();
    }
}

void SettingsController::setTidbShowPreview(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_tidb_show_preview(v); }) &&
        m_tidbShowPreview != enabled) {
        m_tidbShowPreview = enabled;
        emit tidbChanged();
    }
}

void SettingsController::setProxyStreamsEnabled(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_proxy_streams_enabled(v); }) &&
        m_proxyStreamsEnabled != enabled) {
        m_proxyStreamsEnabled = enabled;
        emit streamingChanged();
    }
}

void SettingsController::changeBtEncryptionMode(const QString& mode) {
    if (dispatchString(m_bridge.data(), mode,
                       [](const auto& session, rust::Str v) { session.settings_change_bt_encryption_mode(v); }) &&
        m_btEncryptionMode != mode) {
        m_btEncryptionMode = mode;
        emit streamingChanged();
    }
}

void SettingsController::setBtAnonymousMode(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_anonymous_mode(v); }) &&
        m_btAnonymousMode != enabled) {
        m_btAnonymousMode = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtAllowMultipleConnectionsPerIp(bool enabled) {
    if (dispatchBool(
            m_bridge.data(), enabled,
            [](const auto& session, bool v) { session.settings_change_bt_allow_multiple_connections_per_ip(v); }) &&
        m_btAllowMultipleConnectionsPerIp != enabled) {
        m_btAllowMultipleConnectionsPerIp = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtValidateHttpsTrackers(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_validate_https_trackers(v); }) &&
        m_btValidateHttpsTrackers != enabled) {
        m_btValidateHttpsTrackers = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtSsrfMitigation(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_ssrf_mitigation(v); }) &&
        m_btSsrfMitigation != enabled) {
        m_btSsrfMitigation = enabled;
        emit streamingChanged();
    }
}

void SettingsController::changeBtProxyType(const QString& proxyType) {
    if (dispatchString(m_bridge.data(), proxyType,
                       [](const auto& session, rust::Str v) { session.settings_change_bt_proxy_type(v); }) &&
        m_btProxyType != proxyType) {
        m_btProxyType = proxyType;
        emit streamingChanged();
    }
}

void SettingsController::changeBtProxyHost(const QString& host) {
    const QString trimmed = host.trimmed();
    if (dispatchString(m_bridge.data(), trimmed,
                       [](const auto& session, rust::Str v) { session.settings_change_bt_proxy_host(v); }) &&
        m_btProxyHost != trimmed) {
        m_btProxyHost = trimmed;
        emit streamingChanged();
    }
}

bool SettingsController::changeBtProxyPort(int port) {
    const int clamped = std::clamp(port, 0, 65535);
    const bool dispatched = !m_bridge.isNull() && m_bridge->withActiveSession([clamped](const auto& session) {
        session.settings_change_bt_proxy_port(static_cast<std::uint16_t>(clamped));
    });
    if (dispatched && m_btProxyPort != clamped) {
        m_btProxyPort = clamped;
        emit streamingChanged();
    }
    return dispatched;
}

bool SettingsController::changeBtProxyPortText(const QString& portText) {
    const QString trimmed = portText.trimmed();
    if (trimmed.isEmpty()) {
        return changeBtProxyPort(0);
    }
    bool ok = false;
    const int parsed = trimmed.toInt(&ok);
    if (!ok || parsed < 0 || parsed > 65535) {
        return false;
    }
    return changeBtProxyPort(parsed);
}

void SettingsController::changeBtProxyUsername(const QString& username) {
    const QString trimmed = username.trimmed();
    if (dispatchString(m_bridge.data(), trimmed,
                       [](const auto& session, rust::Str v) { session.settings_change_bt_proxy_username(v); }) &&
        m_btProxyUsername != trimmed) {
        m_btProxyUsername = trimmed;
        emit streamingChanged();
    }
}

bool SettingsController::changeBtProxyHostPort(const QString& host, const QString& portText) {
    const QString trimmedHost = host.trimmed();
    const QString trimmedPort = portText.trimmed();
    int port = 0;
    if (!trimmedPort.isEmpty()) {
        bool ok = false;
        port = trimmedPort.toInt(&ok);
        if (!ok || port < 0 || port > 65535) {
            return false;
        }
    }
    const QByteArray hostUtf8 = trimmedHost.toUtf8();
    const bool dispatched = !m_bridge.isNull() && m_bridge->withActiveSession([&hostUtf8, port](const auto& session) {
        session.settings_change_bt_proxy_host_port(toRustStr(hostUtf8), static_cast<std::uint16_t>(port));
    });
    if (dispatched) {
        // Update both fields before emitting once, so bound text fields
        // never re-render from a half-saved pair.
        m_btProxyHost = trimmedHost;
        m_btProxyPort = port;
        emit streamingChanged();
    }
    return dispatched;
}

void SettingsController::changeBtProxyCredentials(const QString& username, const QString& password) {
    const QString trimmed = username.trimmed();
    const QByteArray usernameUtf8 = trimmed.toUtf8();
    const QByteArray passwordUtf8 = password.toUtf8();
    if (!m_bridge.isNull() && m_bridge->withActiveSession([&usernameUtf8, &passwordUtf8](const auto& session) {
            session.settings_change_bt_proxy_credentials(toRustStr(usernameUtf8), toRustStr(passwordUtf8));
        })) {
        m_btProxyUsername = trimmed;
        m_btProxyPassword = password;
        emit streamingChanged();
    }
}

void SettingsController::changeBtProxyPassword(const QString& password) {
    if (dispatchString(m_bridge.data(), password,
                       [](const auto& session, rust::Str v) { session.settings_change_bt_proxy_password(v); }) &&
        m_btProxyPassword != password) {
        m_btProxyPassword = password;
        emit streamingChanged();
    }
}

void SettingsController::setBtProxyHostnames(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_proxy_hostnames(v); }) &&
        m_btProxyHostnames != enabled) {
        m_btProxyHostnames = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtProxyPeerConnections(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_proxy_peer_connections(v); }) &&
        m_btProxyPeerConnections != enabled) {
        m_btProxyPeerConnections = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtProxyTrackerConnections(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_proxy_tracker_connections(v); }) &&
        m_btProxyTrackerConnections != enabled) {
        m_btProxyTrackerConnections = enabled;
        emit streamingChanged();
    }
}

void SettingsController::setBtProxySendHostInConnect(bool enabled) {
    if (dispatchBool(m_bridge.data(), enabled,
                     [](const auto& session, bool v) { session.settings_change_bt_proxy_send_host_in_connect(v); }) &&
        m_btProxySendHostInConnect != enabled) {
        m_btProxySendHostInConnect = enabled;
        emit streamingChanged();
    }
}

void SettingsController::handleSettingsSynced(const SettingsSyncState& state) {
    m_interfaceLanguage = state.interfaceLanguage;
    m_seekDuration = state.seekDuration;
    m_seekShortDuration = state.seekShortDuration;
    m_nextVideoPopupDuration = state.nextVideoPopupDuration;
    m_subtitlesSize = state.subtitlesSize;
    m_subtitlesOffset = state.subtitlesOffset;
    m_subtitlesBold = state.subtitlesBold;
    m_subtitlesTextColor = state.subtitlesTextColor;
    m_subtitlesBackgroundColor = state.subtitlesBackgroundColor;
    m_subtitlesOutlineColor = state.subtitlesOutlineColor;
    m_subtitlesLanguage = state.subtitlesLanguage;
    m_audioLanguage = state.audioLanguage;
    m_hardwareAcceleration = state.hardwareAcceleration;
    m_bingeWatching = state.bingeWatching;
    m_discordRpcEnabled = state.discordRpcEnabled;
    m_hideSpoilers = state.hideSpoilers;
    m_gamepadSupport = state.gamepadSupport;
    m_playInBackground = state.playInBackground;
    m_pauseOnMinimize = state.pauseOnMinimize;
    m_quitOnClose = state.quitOnClose;
    m_escExitFullscreen = state.escExitFullscreen;
    m_boardSpotlightEnabled = state.boardSpotlightEnabled;
    m_boardSpotlightShowCatalogRows = state.boardSpotlightShowCatalogRows;
    m_interfaceScale = state.interfaceScale > 0 ? state.interfaceScale : 100;
    m_userId = state.userId;
    m_traktAuthenticated = state.traktAuthenticated;
    m_streamingServerUrl = state.streamingServerUrl;
    m_streamingServerUrls = state.streamingServerUrls;
    m_streamingServerStatus = state.streamingServerStatus;
    m_streamingHttpsEndpoint = state.streamingHttpsEndpoint;
    m_streamingHttpsEndpointOptions = state.streamingHttpsEndpointOptions.isEmpty()
                                          ? QStringList {QStringLiteral("Disabled")}
                                          : state.streamingHttpsEndpointOptions;
    m_streamingTranscodeProfile = state.streamingTranscodeProfile;
    m_streamingTranscodeProfileOptions = state.streamingTranscodeProfileOptions.isEmpty()
                                             ? QStringList {QStringLiteral("Disabled")}
                                             : state.streamingTranscodeProfileOptions;
    m_streamingRemoteUrl = state.streamingRemoteUrl;
    emit settingsChanged();
}

void SettingsController::handleBoardCatalogsSynced(const BoardCatalogsSyncState& state) {
    m_boardCatalogsLoaded = state.loaded;
    m_boardCatalogsLoadedAll = state.loadedAll;
    m_boardSpotlightMaxCatalogs = state.maxCatalogs > 0 ? state.maxCatalogs : 3;
    m_boardSpotlightHasCustomCatalogs = state.hasCustomCatalogs;
    m_boardSpotlightPreviewBackgroundUrl = state.previewBackgroundUrl;
    m_boardSpotlightPreviewBackgroundSource = encodeMediaImageUrl(state.previewBackgroundUrl);
    m_boardSpotlightPreviewLogoUrl = state.previewLogoUrl;
    m_boardSpotlightPreviewLogoSource = encodeMediaImageUrl(state.previewLogoUrl);
    m_boardSpotlightPreviewName = state.previewName;
    m_boardSpotlightPreviewCount = state.previewCount;

    QVector<BoardCatalogEntry> selectedEntries;
    for (const auto& entry : state.catalogs) {
        if (entry.selected) {
            selectedEntries.append(entry);
        }
    }
    std::sort(selectedEntries.begin(), selectedEntries.end(),
              [](const BoardCatalogEntry& a, const BoardCatalogEntry& b) { return a.selectedIndex < b.selectedIndex; });
    m_boardSpotlightSelectedCount = static_cast<int>(selectedEntries.size());

    if (selectedEntries.isEmpty()) {
        m_boardSpotlightCatalogsSummary = tr("Default");
    } else {
        QStringList labels;
        labels.reserve(selectedEntries.size());
        for (const auto& entry : selectedEntries) {
            QString mediaType = entry.catalogType;
            if (!mediaType.isEmpty()) {
                mediaType[0] = mediaType[0].toUpper();
            }
            const QString displayTitle = entry.title.isEmpty() ? entry.name : entry.title;
            labels.append(mediaType.isEmpty() ? displayTitle : QStringLiteral("%1 (%2)").arg(displayTitle, mediaType));
        }
        const QString joined = labels.join(QStringLiteral(", "));
        m_boardSpotlightCatalogsSummary = state.hasCustomCatalogs ? joined : tr("Default: %1").arg(joined);
    }

    m_boardCatalogsModel->setCatalogs(state.catalogs);
    emit boardCatalogsChanged();
}

void SettingsController::handleSettingsBootstrapped(const SettingsBootstrapState& state) {
    m_interfaceLanguageOptions = state.interfaceLanguageOptions;
    m_tidbShowIntro = state.tidbShowIntro;
    m_tidbShowRecap = state.tidbShowRecap;
    m_tidbShowCredits = state.tidbShowCredits;
    m_tidbShowPreview = state.tidbShowPreview;
    const bool titlebarChanged = m_customTitlebar != state.customTitlebar;
    m_customTitlebar = state.customTitlebar;
    m_appVersion = state.appVersion;
    m_buildVersion = state.buildVersion;
    emit bootstrapChanged();
    emit tidbChanged();
    if (titlebarChanged) {
        emit customTitlebarChanged();
    }
}

void SettingsController::handleStreamingServerConfigUpdated(const StreamingServerConfigState& state) {
    m_cacheSize = state.cacheSize;
    m_cacheRoot = state.cacheRoot;
    m_seedingEnabled = state.seeding;
    m_dhtEnabled = state.dht;
    m_pexEnabled = state.pex;
    m_lsdEnabled = state.lsd;
    m_serverVersion = state.serverVersion;
    m_torrentProfile = state.torrentProfile;
    m_proxyStreamsEnabled = state.proxyStreamsEnabled;
    m_btEncryptionMode = state.btEncryptionMode;
    m_btAnonymousMode = state.btAnonymousMode;
    m_btAllowMultipleConnectionsPerIp = state.btAllowMultipleConnectionsPerIp;
    m_btValidateHttpsTrackers = state.btValidateHttpsTrackers;
    m_btSsrfMitigation = state.btSsrfMitigation;
    m_btProxyType = state.btProxyType;
    m_btProxyHost = state.btProxyHost;
    m_btProxyPort = static_cast<int>(state.btProxyPort);
    m_btProxyUsername = state.btProxyUsername;
    m_btProxyPassword = state.btProxyPassword;
    m_btProxyHostnames = state.btProxyHostnames;
    m_btProxyPeerConnections = state.btProxyPeerConnections;
    m_btProxyTrackerConnections = state.btProxyTrackerConnections;
    m_btProxySendHostInConnect = state.btProxySendHostInConnect;
    emit streamingChanged();
}

void SettingsController::handleTidbSettingsUpdated(const TidbSettingsState& state) {
    m_tidbHasApiKey = state.hasApiKey;
    m_tidbShowIntro = state.showIntro;
    m_tidbShowRecap = state.showRecap;
    m_tidbShowCredits = state.showCredits;
    m_tidbShowPreview = state.showPreview;
    emit tidbChanged();
}

void SettingsController::handleVideoEngineSettingsUpdated(const VideoEngineSettingsState& state) {
    m_videoRenderer = state.videoRenderer;
    m_hwdecOverride = state.hwdecOverride;
    m_displayResampleSync = state.displayResampleSync;
    m_interpolationMode = state.interpolationMode;
    m_motionStrength = static_cast<double>(state.motionStrength);
    m_dvP7ElFallback = state.dvP7ElFallback;
    m_toneMapping = state.toneMapping;
    m_targetPeak = state.targetPeak;
    m_debandPreset = state.debandPreset;
    m_deinterlaceMode = state.deinterlaceMode;
    m_scalingProfile = state.scalingProfile;
    m_audioDevice = state.audioDevice;
    m_audioPassthroughEnabled = state.audioPassthroughEnabled;
    m_audioPassthroughCodecs = state.audioPassthroughCodecs;
    m_audioChannels = state.audioChannels;
    m_audioNormalizeDownmix = state.audioNormalizeDownmix;
    m_audioLoudnessPreset = state.audioLoudnessPreset;
    m_volumeMax = static_cast<int>(state.volumeMax);
    m_audioPitchCorrection = state.audioPitchCorrection;
    m_subAssOverride = state.subAssOverride;
    m_secondarySubScale = static_cast<double>(state.secondarySubScale);
    m_secondarySubPos = static_cast<int>(state.secondarySubPos);
    m_subHdrPeak = state.subHdrPeak;
    m_subFixTiming = state.subFixTiming;
    m_cachePreset = state.cachePreset;
    m_seekPrecision = state.seekPrecision;
    m_screenshotFormat = state.screenshotFormat;
    m_customShaderPaths = state.customShaderPaths;
    m_advancedMpvOptions = state.advancedMpvOptions;
    emit videoEngineSettingsChanged();
}

void SettingsController::handleTorrentCacheSize(const QString& cacheSize) {
    m_cacheSize = cacheSize;
    emit streamingChanged();
}

void SettingsController::handleStreamingLogsText(const QString& logsText) {
    m_streamingLogsText = logsText;
    emit streamingChanged();
}

void SettingsController::handleProfileReset() {
    m_interfaceLanguage.clear();
    m_seekDuration = 10;
    m_seekShortDuration = 3;
    m_nextVideoPopupDuration = 35;
    m_subtitlesSize = 100;
    m_subtitlesOffset = 5;
    m_subtitlesBold = false;
    m_subtitlesTextColor = QColor::fromRgba(0xFFFFFFFFU);
    m_subtitlesBackgroundColor = QColor::fromRgba(0x00000000U);
    m_subtitlesOutlineColor = QColor::fromRgba(0xFF000000U);
    m_subtitlesLanguage.clear();
    m_audioLanguage.clear();
    m_hardwareAcceleration = true;
    m_bingeWatching = true;
    m_discordRpcEnabled = false;
    m_hideSpoilers = false;
    m_gamepadSupport = false;
    m_playInBackground = true;
    m_pauseOnMinimize = false;
    m_quitOnClose = true;
    m_escExitFullscreen = true;
    m_boardSpotlightEnabled = false;
    m_boardSpotlightShowCatalogRows = true;
    m_boardCatalogsLoaded = false;
    m_boardCatalogsLoadedAll = false;
    m_boardSpotlightMaxCatalogs = 3;
    m_boardSpotlightSelectedCount = 0;
    m_boardSpotlightHasCustomCatalogs = false;
    m_boardSpotlightCatalogsSummary.clear();
    m_boardSpotlightPreviewBackgroundUrl.clear();
    m_boardSpotlightPreviewBackgroundSource.clear();
    m_boardSpotlightPreviewLogoUrl.clear();
    m_boardSpotlightPreviewLogoSource.clear();
    m_boardSpotlightPreviewName.clear();
    m_boardSpotlightPreviewCount = 0;
    m_boardCatalogsModel->clear();
    m_interfaceScale = 100;
    m_userId.clear();
    m_traktAuthenticated = false;
    m_streamingServerUrl.clear();
    m_streamingServerUrls.clear();
    m_streamingServerStatus.clear();
    m_streamingHttpsEndpoint.clear();
    m_streamingHttpsEndpointOptions = {QStringLiteral("Disabled")};
    m_streamingTranscodeProfile.clear();
    m_streamingTranscodeProfileOptions = {QStringLiteral("Disabled")};
    m_streamingRemoteUrl.clear();
    // The bootstrap language options and the streaming-server config
    // are startup/server-global snapshots that are not re-sent on a
    // profile switch, so keep them instead of blanking the page
    // until restart.
    emit settingsChanged();
    emit boardCatalogsChanged();
    emit bootstrapChanged();
    emit streamingChanged();
}

} // namespace stremio::qt
