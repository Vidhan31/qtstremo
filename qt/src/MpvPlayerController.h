#pragma once

#include "BridgeTypes.h"
#include "VideoRenderBackend.h"

#include <QHash>
#include <QList>
#include <QMutex>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVector>
#include <QtQml/qqmlregistration.h>

#include <atomic>
#include <cstdint>
#include <memory>
#include <optional>

class QAbstractNativeEventFilter;
class QJSEngine;
class QQmlEngine;
class QQuickWindow;
struct mpv_handle;

namespace stremio::qt {

class BridgeClient;

// Owns the libmpv control handle and event loop, strictly separated from the
// graphics render backend (VideoRenderBackend). Deliberately NOT marked `final`
// because QQmlElement<T> inherits from T on MSVC.
class MpvPlayerController : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(bool backendAvailable READ backendAvailable CONSTANT FINAL)
    Q_PROPERTY(bool debugMediaInputEnabled READ debugMediaInputEnabled CONSTANT FINAL)
    Q_PROPERTY(bool active READ active NOTIFY activeChanged FINAL)
    Q_PROPERTY(bool hasMedia READ hasMedia NOTIFY mediaStateChanged FINAL)
    Q_PROPERTY(bool playing READ playing NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(bool paused READ paused NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(bool buffering READ buffering NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(bool seeking READ seeking NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(bool eofReached READ eofReached NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(double position READ position NOTIFY positionChanged FINAL)
    Q_PROPERTY(double duration READ duration NOTIFY durationChanged FINAL)
    Q_PROPERTY(int nextEpisodePromptSeconds READ nextEpisodePromptSeconds NOTIFY preferencesChanged FINAL)
    Q_PROPERTY(double bufferedPosition READ bufferedPosition NOTIFY bufferStateChanged FINAL)
    Q_PROPERTY(int cacheBufferingPercent READ cacheBufferingPercent NOTIFY bufferStateChanged FINAL)
    Q_PROPERTY(double cacheSpeedBytesPerSec READ cacheSpeedBytesPerSec NOTIFY bufferStateChanged FINAL)
    Q_PROPERTY(bool hasStreamStats READ hasStreamStats NOTIFY streamStatsChanged FINAL)
    Q_PROPERTY(QString streamDownloadSpeed READ streamDownloadSpeed NOTIFY streamStatsChanged FINAL)
    Q_PROPERTY(QString streamUploadSpeed READ streamUploadSpeed NOTIFY streamStatsChanged FINAL)
    Q_PROPERTY(int streamPeerCount READ streamPeerCount NOTIFY streamStatsChanged FINAL)
    Q_PROPERTY(double streamProgress READ streamProgress NOTIFY streamStatsChanged FINAL)
    Q_PROPERTY(double volume READ volume NOTIFY audioStateChanged FINAL)
    Q_PROPERTY(int volumeMax READ volumeMax NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(bool muted READ muted NOTIFY audioStateChanged FINAL)
    Q_PROPERTY(QStringList audioDeviceIds READ audioDeviceIds NOTIFY audioDevicesChanged FINAL)
    Q_PROPERTY(QStringList audioDeviceLabels READ audioDeviceLabels NOTIFY audioDevicesChanged FINAL)
    Q_PROPERTY(QString effectiveAudioDevice READ effectiveAudioDevice NOTIFY audioDevicesChanged FINAL)
    Q_PROPERTY(bool audioDeviceMissing READ audioDeviceMissing NOTIFY audioDevicesChanged FINAL)
    Q_PROPERTY(bool passthroughOverridingSync READ passthroughOverridingSync NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(bool motionFallbackActive READ motionFallbackActive NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(bool debandSuppressedForBattery READ debandSuppressedForBattery NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(bool effectiveAssStylingNoOverride READ effectiveAssStylingNoOverride NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(QString shaderNotice READ shaderNotice NOTIFY videoEngineStateChanged FINAL)
    Q_PROPERTY(QString aspectRatioOverride READ aspectRatioOverride NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(double panscan READ panscan NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(int videoRotation READ videoRotation NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(double audioDelaySecs READ audioDelaySecs NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(double subDelaySecs READ subDelaySecs NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(QString sessionDeinterlaceOverride READ sessionDeinterlaceOverride NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(bool hasSessionDebandOverride READ hasSessionDebandOverride NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(bool sessionDebandActive READ sessionDebandActive NOTIFY sessionControlsChanged FINAL)
    Q_PROPERTY(double playbackSpeed READ playbackSpeed NOTIFY playbackStateChanged FINAL)
    Q_PROPERTY(QString activeRenderer READ activeRenderer NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(QString activeHwdec READ activeHwdec NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(QString fallbackWarning READ fallbackWarning NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(QString lastError READ lastError NOTIFY errorChanged FINAL)
    Q_PROPERTY(QString statusMessage READ statusMessage NOTIFY statusMessageChanged FINAL)
    Q_PROPERTY(QString mediaTitle READ mediaTitle NOTIFY mediaStateChanged FINAL)
    Q_PROPERTY(QString openingTitle READ openingTitle NOTIFY mediaStateChanged FINAL)
    Q_PROPERTY(QString streamLabel READ streamLabel NOTIFY mediaStateChanged FINAL)
    Q_PROPERTY(bool hasNextEpisode READ hasNextEpisode NOTIFY episodeStateChanged FINAL)
    Q_PROPERTY(QString nextEpisodeTitle READ nextEpisodeTitle NOTIFY episodeStateChanged FINAL)
    Q_PROPERTY(bool skipSegmentVisible READ skipSegmentVisible NOTIFY skipSegmentChanged FINAL)
    Q_PROPERTY(QString skipSegmentLabel READ skipSegmentLabel NOTIFY skipSegmentChanged FINAL)
    Q_PROPERTY(QStringList skipSegmentKinds READ skipSegmentKinds NOTIFY skipSegmentsChanged FINAL)
    Q_PROPERTY(QStringList skipSegmentLabels READ skipSegmentLabels NOTIFY skipSegmentsChanged FINAL)
    Q_PROPERTY(QList<double> skipSegmentStarts READ skipSegmentStarts NOTIFY skipSegmentsChanged FINAL)
    Q_PROPERTY(QList<double> skipSegmentEnds READ skipSegmentEnds NOTIFY skipSegmentsChanged FINAL)
    Q_PROPERTY(int skipSegmentCount READ skipSegmentCount NOTIFY skipSegmentsChanged FINAL)
    Q_PROPERTY(QList<double> chapterTimes READ chapterTimes NOTIFY chaptersChanged FINAL)
    Q_PROPERTY(QStringList chapterTitles READ chapterTitles NOTIFY chaptersChanged FINAL)
    Q_PROPERTY(int chapterCount READ chapterCount NOTIFY chaptersChanged FINAL)
    Q_PROPERTY(int currentChapterIndex READ currentChapterIndex NOTIFY currentChapterChanged FINAL)
    Q_PROPERTY(QString sleepTimerLabel READ sleepTimerLabel NOTIFY sleepTimerChanged FINAL)
    Q_PROPERTY(int sleepTimerMode READ sleepTimerMode NOTIFY sleepTimerChanged FINAL)
    Q_PROPERTY(double seekStepSeconds READ seekStepSeconds NOTIFY preferencesChanged FINAL)
    Q_PROPERTY(double shortSeekStepSeconds READ shortSeekStepSeconds NOTIFY preferencesChanged FINAL)
    Q_PROPERTY(int subtitleBottomMargin READ subtitleBottomMargin WRITE setSubtitleBottomMargin NOTIFY
               subtitleMarginChanged FINAL)
    Q_PROPERTY(QList<int> audioTrackIds READ audioTrackIds NOTIFY tracksChanged FINAL)
    Q_PROPERTY(QStringList audioTrackLabels READ audioTrackLabels NOTIFY tracksChanged FINAL)
    Q_PROPERTY(int activeAudioTrackId READ activeAudioTrackId NOTIFY tracksChanged FINAL)
    Q_PROPERTY(QList<int> subtitleTrackIds READ subtitleTrackIds NOTIFY tracksChanged FINAL)
    Q_PROPERTY(QStringList subtitleTrackLabels READ subtitleTrackLabels NOTIFY tracksChanged FINAL)
    Q_PROPERTY(int activeSubtitleTrackId READ activeSubtitleTrackId NOTIFY tracksChanged FINAL)
    Q_PROPERTY(int activeSecondarySubtitleTrackId READ activeSecondarySubtitleTrackId NOTIFY tracksChanged FINAL)
    Q_PROPERTY(double displayRefreshRate READ displayRefreshRate NOTIFY displayRefreshRateChanged FINAL)
    Q_PROPERTY(bool softwareRenderer READ softwareRenderer NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(QString glRenderer READ glRenderer NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(int targetWidth READ targetWidth NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(int targetHeight READ targetHeight NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(int targetBitDepth READ targetBitDepth NOTIFY diagnosticsChanged FINAL)
    Q_PROPERTY(QString diagnosticsExportStatus READ diagnosticsExportStatus NOTIFY diagnosticsExportStatusChanged FINAL)
    Q_PROPERTY(QString downloadId READ downloadId NOTIFY downloadStateChanged FINAL)
    Q_PROPERTY(QString downloadStatus READ downloadStatus NOTIFY downloadStateChanged FINAL)
    Q_PROPERTY(double downloadProgress READ downloadProgress NOTIFY downloadStateChanged FINAL)
    Q_PROPERTY(bool canDownloadCurrentStream READ canDownloadCurrentStream NOTIFY downloadStateChanged FINAL)
    Q_PROPERTY(bool isLocalPlayback READ isLocalPlayback NOTIFY downloadStateChanged FINAL)

public:
    explicit MpvPlayerController(QObject* parent = nullptr);
    ~MpvPlayerController() override;

    Q_DISABLE_COPY_MOVE(MpvPlayerController)

    static MpvPlayerController* create(QQmlEngine* qmlEngine, QJSEngine* jsEngine);
    static bool shouldUseFfmpegStream(const QString& url, const QString& serverUrl);
    static bool isAllowedAddonSubtitleUrl(const QString& rawUrl);
    static bool isAllowedPlaybackUrl(const QString& rawUrl, const QString& serverUrl);
    static bool isAllowedVerifiedLocalUrl(const QString& rawUrl);
    static QString proxiedSubtitleUrl(const QString& serverUrl, const QString& subtitleUrl);

    bool backendAvailable() const;
    bool debugMediaInputEnabled() const;
    bool active() const;
    bool hasMedia() const;
    bool playing() const;
    bool paused() const;
    bool buffering() const;
    bool seeking() const;
    bool eofReached() const;
    double position() const;
    double duration() const;
    double bufferedPosition() const;
    int cacheBufferingPercent() const;
    double cacheSpeedBytesPerSec() const;
    bool hasStreamStats() const;
    QString streamDownloadSpeed() const;
    QString streamUploadSpeed() const;
    int streamPeerCount() const;
    double streamProgress() const;
    double volume() const;
    int volumeMax() const;
    bool muted() const;
    QStringList audioDeviceIds() const;
    QStringList audioDeviceLabels() const;
    QString effectiveAudioDevice() const;
    bool audioDeviceMissing() const;
    bool passthroughOverridingSync() const;
    bool motionFallbackActive() const;
    bool debandSuppressedForBattery() const;
    bool effectiveAssStylingNoOverride() const;
    QString shaderNotice() const;
    QString aspectRatioOverride() const;
    double panscan() const;
    int videoRotation() const;
    double audioDelaySecs() const;
    double subDelaySecs() const;
    QString sessionDeinterlaceOverride() const;
    bool hasSessionDebandOverride() const;
    bool sessionDebandActive() const;
    double playbackSpeed() const;
    QString activeRenderer() const;
    QString activeHwdec() const;
    QString fallbackWarning() const;
    QString lastError() const;
    QString statusMessage() const;
    QString mediaTitle() const;
    QString openingTitle() const;
    QString streamLabel() const;
    bool hasNextEpisode() const;
    int nextEpisodePromptSeconds() const;
    QString nextEpisodeTitle() const;
    bool skipSegmentVisible() const;
    QString skipSegmentLabel() const;
    QStringList skipSegmentKinds() const;
    QStringList skipSegmentLabels() const;
    QList<double> skipSegmentStarts() const;
    QList<double> skipSegmentEnds() const;
    int skipSegmentCount() const;
    QList<double> chapterTimes() const;
    QStringList chapterTitles() const;
    int chapterCount() const;
    int currentChapterIndex() const;
    QString sleepTimerLabel() const;
    int sleepTimerMode() const;
    double seekStepSeconds() const;
    double shortSeekStepSeconds() const;
    int subtitleBottomMargin() const;
    QList<int> audioTrackIds() const;
    QStringList audioTrackLabels() const;
    int activeAudioTrackId() const;
    QList<int> subtitleTrackIds() const;
    QStringList subtitleTrackLabels() const;
    int activeSubtitleTrackId() const;
    int activeSecondarySubtitleTrackId() const;
    double displayRefreshRate() const;
    bool softwareRenderer() const;
    QString glRenderer() const;
    int targetWidth() const;
    int targetHeight() const;
    int targetBitDepth() const;
    QString diagnosticsExportStatus() const;
    QString downloadId() const;
    QString downloadStatus() const;
    double downloadProgress() const;
    bool canDownloadCurrentStream() const;
    bool isLocalPlayback() const;

    void attachWindow(QQuickWindow* window);
    void attachBridge(BridgeClient* bridge);
    void shutdown();

    void seedRecoveryStateForTest(bool active, bool hasMedia, double position, bool paused) {
        m_active = active;
        m_hasMedia = hasMedia;
        m_position = position;
        m_paused = paused;
    }
    void triggerContextInvalidatedForTest() { handleBackendContextInvalidated(); }
    void triggerSystemSuspendingForTest() { handleSystemSuspending(); }
    void triggerContextRecoveryForTest(VideoRendererActive activeRenderer) {
        tryRestoreAfterContextRecovery(activeRenderer);
    }
    bool resumeRecoveryPendingForTest() const { return m_resumeRecoveryPending; }
    double resumeRecoveryPositionForTest() const { return m_resumeRecoveryPosition; }
    bool resumeRecoveryWasPausedForTest() const { return m_resumeRecoveryWasPaused; }
    void markAddonSubtitleRequestedForTest(const QString& url) {
        m_requestedAddonUrls.insert(url);
        rebuildSubtitleTrackList();
    }
    void updateTrackListForTest(const void* mpvNodePtr) { updateTrackList(mpvNodePtr); }
    void updateAudioDeviceListForTest(const void* mpvNodePtr) { updateAudioDeviceList(mpvNodePtr); }
    void updateChapterListForTest(const void* mpvNodePtr) { updateChapterList(mpvNodePtr); }
    void setSkipSegmentsForTest(const QVector<PlayerSkipSegmentEntry>& segments) {
        handlePlayerSkipSegmentsUpdated(segments);
    }
    void setMotionSupportedOverrideForTest(bool supported) {
        m_motionSupportedOverrideForTest = supported ? 1 : 0;
        applySyncAndInterpolation();
        emit videoEngineStateChanged();
    }
    QString effectiveSubAssOverrideForTest() const { return resolveEffectiveSubAssOverride(); }
    void seedPositionAndDurationForTest(double position, double duration) {
        m_position = position;
        m_duration = duration;
        syncCurrentChapterFromPosition();
    }

    Q_INVOKABLE void setActive(bool active);
    Q_INVOKABLE void loadMedia(const QString& urlOrPath);
    Q_INVOKABLE void stop();
    Q_INVOKABLE void togglePause();
    Q_INVOKABLE void setPaused(bool paused);
    Q_INVOKABLE void seekAbsolute(double seconds);
    Q_INVOKABLE void seekRelative(double deltaSeconds);
    Q_INVOKABLE void setVolume(double percent);
    Q_INVOKABLE void toggleMute();
    Q_INVOKABLE void setPlaybackSpeed(double speed);
    Q_INVOKABLE void setAspectRatioOverride(const QString& mode);
    Q_INVOKABLE void setPanscan(double amount);
    Q_INVOKABLE void setVideoRotation(int degrees);
    Q_INVOKABLE void stepAudioDelay(double deltaSeconds);
    Q_INVOKABLE void resetAudioDelay();
    Q_INVOKABLE void stepSubDelay(double deltaSeconds);
    Q_INVOKABLE void resetSubDelay();
    Q_INVOKABLE void setSessionDeinterlaceOverride(const QString& mode);
    Q_INVOKABLE void setSessionDebandEnabled(bool enabled);
    Q_INVOKABLE void resetSessionVideoControls();
    Q_INVOKABLE void selectAudioTrack(int trackId);
    Q_INVOKABLE void selectSubtitleTrack(int trackId);
    Q_INVOKABLE void selectSecondarySubtitleTrack(int trackId);
    Q_INVOKABLE void setSubtitleBottomMargin(int margin);
    Q_INVOKABLE void skipActiveSegment();
    Q_INVOKABLE bool previousChapter();
    Q_INVOKABLE bool nextChapter();
    Q_INVOKABLE QString chapterTitleAt(double seconds) const;
    Q_INVOKABLE QString skipSegmentKindAt(double seconds) const;
    Q_INVOKABLE QString skipSegmentLabelAt(double seconds) const;
    Q_INVOKABLE void playNextEpisode();
    Q_INVOKABLE void setSleepMode(int modeValue);
    Q_INVOKABLE void captureFrame();
    Q_INVOKABLE void switchRenderer(const QString& renderer);
    Q_INVOKABLE QString diagnosticSummary() const;
    Q_INVOKABLE void copyDiagnostics();
    Q_INVOKABLE void exportDiagnostics();
    Q_INVOKABLE void clearError();
    Q_INVOKABLE void clearStatusMessage();
    Q_INVOKABLE void clearDiagnosticsExportStatus();
    Q_INVOKABLE void downloadCurrentStream();

signals:
    void activeChanged();
    void mediaStateChanged();
    void playbackStateChanged();
    void audioStateChanged();
    void audioDevicesChanged();
    void videoEngineStateChanged();
    void sessionControlsChanged();
    void positionChanged();
    void durationChanged();
    void bufferStateChanged();
    void streamStatsChanged();
    void diagnosticsChanged();
    void diagnosticsExportStatusChanged();
    void errorChanged();
    void statusMessageChanged();
    void episodeStateChanged();
    void skipSegmentChanged();
    void skipSegmentsChanged();
    void chaptersChanged();
    void currentChapterChanged();
    void chapterNavigated(int chapterIndex, const QString& title);
    void sleepTimerChanged();
    void preferencesChanged();
    void subtitleMarginChanged();
    void tracksChanged();
    void displayRefreshRateChanged();
    void closeRequested();
    void downloadStateChanged();

private:
    struct WakeupState {
        QMutex mutex;
        QPointer<MpvPlayerController> controller;
        std::atomic<bool> enabled {false};
    };

    bool ensureMpvInitialized();
    void drainEvents();
    void loadResolvedMedia(const QString& urlOrPath, const QVector<PlayerHttpHeaderEntry>& headers,
                           double startOffsetSecs, const QVector<PlayerSubtitleEntry>& subtitles,
                           std::uint64_t generation);
    void syncMinimizedPause();
    bool shouldPauseForMinimizedWindow() const;
    bool requestPause(bool paused);
    void applyHttpHeaders(const QVector<PlayerHttpHeaderEntry>& headers);
    void applySubtitleStyle(const PlayerSubtitleStyleEntry& style);
    bool isCurrentPlaylistEntryLoaded() const;
    void reconcilePlaylistEntryLoaded();
    void rebuildSubtitleTrackList();
    QString loadAddonSubtitle(const PlayerSubtitleEntry& sub, bool selectAsPrimary);
    void maybeAutoLoadPreferredAddonSubtitle();
    void updateTrackList(const void* mpvNodePtr);
    void updateAudioDeviceList(const void* mpvNodePtr);
    void updateChapterList(const void* mpvNodePtr);
    void clearChapterState();
    void clearSkipSegmentList();
    int chapterIndexAt(double seconds) const;
    void syncCurrentChapterFromPosition();
    bool applyEffectiveHwdec();
    void failMediaLoad(std::uint64_t generation, const QString& message);
    void cancelPendingMediaLoad();
    void failPendingMediaLoad(const QString& message);
    void reportPauseToBridge(bool paused);
    void applyVideoEngineSettings(const VideoEngineSettingsState& state);
    void applyAudioSettings();
    void applySyncAndInterpolation();
    void syncDisplayFpsOverride();
    void applyHdrAndDeband();
    void applyDeinterlace();
    void applyScalingProfile();
    void applyCacheAndSeekSettings();
    void applyScreenshotFormat();
    void applyCustomShaders();
    void applyAdvancedMpvOptions();
    void restoreRemovedAdvancedMpvOptions();
    void applyDv7Filter();
    void applySessionVideoControls();
    void resetSessionVideoControlsState();
    QString resolveEffectiveSubAssOverride() const;
    QString resolveEffectiveAudioSpdif() const;
    QString resolveEffectiveDebandPreset() const;
    void applyRendererPreferenceFromSettings(const QString& renderer);
    void handleSettingsSynced(const SettingsSyncState& state);
    void handleBackendContextInvalidated();
    void saveResumeRecoverySnapshot();
    void tryRestoreAfterContextRecovery(VideoRendererActive activeRenderer);
    void setDiagnosticsExportStatus(const QString& status);
    void attachMediaControls();
    void handleSystemSuspending();
    void handleSystemResuming();
    void connectSleepMonitor();
    void disconnectSleepMonitor();
    void handleBackendDiagnosticsChanged();
    void handlePlayerOpening(const PlayerOpeningEntry& data);
    void handlePlayerLoadMedia(const PlayerLoadMediaEntry& data);
    void handlePlayerSubtitlesUpdated(const QVector<PlayerSubtitleEntry>& subtitles);
    void handlePlayerSubtitleStyleSynced(const PlayerSubtitleStyleEntry& data);
    void handlePlayerEpisodeSummaryUpdated(const PlayerEpisodeSummaryEntry& data);
    void handlePlayerSkipSegment(bool visible, const QString& label);
    void handlePlayerSkipSegmentsUpdated(const QVector<PlayerSkipSegmentEntry>& segments);
    void handlePlayerSleepTimerLabel(const QString& label);
    void handlePlayerMediaCommand(const QString& command, double value);
    void handlePlayerError(const QString& message);
    void handlePlayerCloseRequested(bool clearDetailsStreamView);
    void handlePlayerEpisodeFallback(int episodeIdx, bool clearEpisodeSelector);
    void handleStreamingStatsUpdated(bool available, const QString& downloadSpeed, const QString& uploadSpeed,
                                     int peerCount, double streamProgress);
    void updatePlayingState();
    void setLastError(const QString& error);
    void setStatusMessage(const QString& message);
    void setFallbackWarning(const QString& warning);
    void reportPositionToBridge();

    static void onMpvWakeup(void* ctx);

    std::unique_ptr<VideoRenderBackend> m_renderBackend;
    QPointer<QQuickWindow> m_window;
    QPointer<BridgeClient> m_bridge;
    std::shared_ptr<WakeupState> m_wakeupState;

    mpv_handle* m_mpv = nullptr;
    std::optional<PlayerLoadMediaEntry> m_pendingMediaLoad;
    QTimer m_rendererStartupTimer;
    std::uint64_t m_streamGeneration = 0;
    std::int64_t m_activePlaylistEntryId = 0;
    std::int64_t m_startedPlaylistEntryId = 0;
    std::int64_t m_loadedPlaylistEntryId = 0;
    bool m_httpHeadersActive = false;
    bool m_active = false;
    bool m_hasMedia = false;
    bool m_fileLoaded = false;
    bool m_coreIdle = true;
    bool m_paused = false;
    bool m_requestedPause = false;
    bool m_pauseOnMinimize = false;
    bool m_pausedForMinimize = false;
    bool m_buffering = false;
    QString m_downloadId;
    QString m_downloadStatus;
    double m_downloadProgress = 0.0;
    bool m_canDownloadCurrentStream = false;
    bool m_isLocalPlayback = false;
    std::uint64_t m_cachePauseEvents = 0;
    std::uint64_t m_filteredHwdecTextureWarnings = 0;
    bool m_seeking = false;
    bool m_eofReached = false;
    bool m_playing = false;
    bool m_muted = false;
    bool m_softwareRenderer = false;
    std::uint64_t m_hwdecContextId = 0;
    bool m_hardwareDecodingEnabled = true;
    bool m_dv7FilterApplied = false;
    bool m_shuttingDown = false;
    bool m_sleepMonitorConnected = false;
    bool m_resumeRecoveryPending = false;
    bool m_resumeRecoveryWasPaused = false;
    bool m_hasSubtitleStyle = false;
    bool m_userChangedSubtitle = false;
    bool m_autoSelectedAddonSubtitle = false;
    QString m_autoSelectedAddonUrl;
    double m_position = 0.0;
    double m_resumeRecoveryPosition = 0.0;
    double m_duration = 0.0;
    double m_bufferedPosition = 0.0;
    int m_cacheBufferingPercent = 0;
    double m_cacheSpeedBytesPerSec = 0.0;
    bool m_hasStreamStats = false;
    QString m_streamDownloadSpeed;
    QString m_streamUploadSpeed;
    int m_streamPeerCount = 0;
    double m_streamProgress = 0.0;
    double m_volume = 100.0;
    int m_volumeMax = 150;
    double m_playbackSpeed = 1.0;
    double m_seekStepSeconds = 10.0;
    double m_shortSeekStepSeconds = 5.0;
    double m_displayRefreshRate = 0.0;
    int m_subtitleBottomMargin = 22;
    QStringList m_audioDeviceIds = {QStringLiteral("auto")};
    QStringList m_audioDeviceLabels = {QStringLiteral("Automatic")};
    QString m_effectiveAudioDevice = QStringLiteral("auto");
    bool m_audioDevicesEnumerated = false;
    bool m_audioDeviceMissing = false;
    bool m_passthroughOverridingSync = false;
    bool m_motionFallbackActive = false;
    bool m_motionSupported = true;
    int m_motionSupportedOverrideForTest = -1;
    bool m_loudnessFilterApplied = false;
    QString m_appliedLoudnessPreset = QStringLiteral("off");
    QString m_shaderNotice;
    QStringList m_appliedAdvancedOptionKeys;
    QHash<QString, QString> m_advancedOptionOriginalValues;
    QString m_aspectRatioOverride = QStringLiteral("auto");
    double m_panscan = 0.0;
    int m_videoRotation = 0;
    double m_audioDelaySecs = 0.0;
    double m_subDelaySecs = 0.0;
    QString m_sessionDeinterlaceOverride;
    bool m_hasSessionDebandOverride = false;
    bool m_sessionDebandOverride = false;
    int m_activeAudioTrackId = -1;
    int m_activeSubtitleTrackId = 0;
    int m_activeSecondarySubtitleTrackId = 0;
    int m_sleepTimerMode = 0;
    bool m_hasNextEpisode = false;
    bool m_skipSegmentVisible = false;
    QString m_activeRenderer;
    QString m_activeHwdec;
    QString m_detectedHwdecChain = QStringLiteral("auto-safe");
    QString m_configuredHwdecChain = QStringLiteral("auto-safe");
    QString m_appliedHwdecChain;
    QString m_fallbackWarning;
    QString m_lastError;
    QString m_statusMessage;
    QString m_diagnosticsExportStatus;
    VideoEngineSettingsState m_videoSettings {};
    QString m_mediaTitle;
    QString m_openingTitle;
    QString m_streamLabel;
    QString m_nextEpisodeTitle;
    QString m_skipSegmentLabel;
    QStringList m_skipSegmentKinds;
    QStringList m_skipSegmentLabels;
    QList<double> m_skipSegmentStarts;
    QList<double> m_skipSegmentEnds;
    QList<double> m_chapterTimes;
    QStringList m_chapterTitles;
    int m_currentChapterIndex = -1;
    QString m_sleepTimerLabel;
    QString m_glRenderer;
    QList<int> m_audioTrackIds;
    QStringList m_audioTrackLabels;
    QList<int> m_embeddedSubtitleIds;
    QStringList m_embeddedSubtitleLabels;
    QList<int> m_subtitleTrackIds;
    QStringList m_subtitleTrackLabels;
    QVector<PlayerSubtitleEntry> m_addonSubtitles;
    QSet<QString> m_requestedAddonUrls;
    QHash<std::uint64_t, std::uint64_t> m_pendingLoadfileRequests;
    QHash<std::uint64_t, QString> m_pendingSubAddRequests;
    QSet<std::uint64_t> m_pendingScreenshotRequests;
    std::uint64_t m_nextSubAddReplyId = 1000;
    QString m_pendingSecondarySubtitleUrl;
    QString m_pendingSecondarySubtitleAddonUrl;
    PlayerSubtitleStyleEntry m_subtitleStyle {};
    int m_targetWidth = 0;
    int m_targetHeight = 0;
    int m_targetBitDepth = 0;

#if defined(Q_OS_LINUX) && defined(STREMIO_HAS_DBUS) && STREMIO_HAS_DBUS
    Q_SLOT
    void onPrepareForSleep(bool goingToSleep);
#elif defined(Q_OS_WIN)
    std::unique_ptr<QAbstractNativeEventFilter> m_windowsPowerFilter;
#endif
};

} // namespace stremio::qt
