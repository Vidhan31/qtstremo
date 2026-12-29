#include "MpvPlayerController.h"

#include "BridgeClient.h"
#include "ControllerUtils.h"
#include "qt_bridge_cxx/lib.h"

#include <QAbstractSocket>
#include <QByteArray>
#include <QClipboard>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QHostAddress>
#include <QJSEngine>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QMutexLocker>
#include <QQmlEngine>
#include <QQuickWindow>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QUrl>
#include <QUrlQuery>

#if defined(Q_OS_LINUX) && defined(STREMIO_HAS_DBUS) && STREMIO_HAS_DBUS
#include <QDBusConnection>
#elif defined(Q_OS_WIN)
#include <QAbstractNativeEventFilter>
#include <QByteArray>
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <functional>
#include <utility>
#include <vector>

#if STREMIO_HAS_LIBMPV
#include <mpv/client.h>
#endif

namespace stremio::qt {

namespace {

Q_LOGGING_CATEGORY(lcMpv, "stremio.mpv")

#if STREMIO_HAS_LIBMPV
enum PropertyId : std::uint64_t {
    kPropPause = 1,
    kPropTimePos = 2,
    kPropDuration = 3,
    kPropEofReached = 4,
    kPropCoreIdle = 5,
    kPropHwdecCurrent = 6,
    kPropMediaTitle = 7,
    kPropPausedForCache = 8,
    kPropVolume = 9,
    kPropMute = 10,
    kPropSpeed = 11,
    kPropAid = 12,
    kPropSid = 13,
    kPropSecondarySid = 14,
    kPropTrackList = 15,
    kPropDemuxerCacheTime = 16,
    kPropCacheBufferingState = 17,
    kPropCacheSpeed = 18,
    kPropSeeking = 19,
    kPropChapterList = 20,
    kPropChapter = 21,
    kPropAudioDeviceList = 22,
};

QString sanitizeMpvLogText(const QString& text) {
    static const QRegularExpression kUrlRe(QStringLiteral(R"([A-Za-z][A-Za-z0-9+.-]*://[^\s<>'"]+)"));
    static const QRegularExpression kLocalPathRe(QStringLiteral(R"((^|[\s"'(=])((?:[A-Za-z]:[\\/]|/)[^\r\n]*))"));
    QString sanitized = text.trimmed();
    sanitized.replace(kUrlRe, QStringLiteral("<redacted-url>"));
    sanitized.replace(kLocalPathRe, QStringLiteral(R"(\1<redacted-path>)"));
    return sanitized;
}

void setOptionOrWarn(mpv_handle* mpv, const char* name, const char* value) {
    const int err = mpv_set_option_string(mpv, name, value);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set libmpv option" << name << ":" << mpv_error_string(err);
    }
}

void setPropertyStringOrWarn(mpv_handle* mpv, const char* name, const char* value) {
    const int err = mpv_set_property_string(mpv, name, value);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set libmpv property" << name << ":" << mpv_error_string(err);
    }
}

bool setPropertyStringChecked(mpv_handle* mpv, const char* name, const char* value) {
    return mpv_set_property_string(mpv, name, value) >= 0;
}

QString sanitizeDeviceLabel(const QString& rawDesc, const QString& fallbackId) {
    const QString cleaned = rawDesc.simplified();
    return cleaned.isEmpty() ? fallbackId.simplified() : cleaned;
}

// Converts CSS-style #RRGGBB / #RRGGBBAA into mpv's #RRGGBB / #AARRGGBB color syntax.
QString toMpvColorHex(const QString& rawHex) {
    QString hex = rawHex.trimmed();
    if (hex.startsWith(QLatin1Char('#'))) {
        hex.remove(0, 1);
    }
    if (hex.size() == 6) {
        return QStringLiteral("#") + hex.toUpper();
    }
    if (hex.size() == 8) {
        return QStringLiteral("#") + hex.mid(6, 2).toUpper() + hex.left(6).toUpper();
    }
    return {};
}
#endif

QString flattenLinesForTitle(const QString& raw) {
    QStringList parts;
    for (const QString& line : raw.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) {
            parts.append(trimmed);
        }
    }
    return parts.join(QStringLiteral(" · "));
}

QString sanitizeChapterTitle(const QString& raw) {
    return raw.simplified();
}

bool ipv4InNetwork(quint32 ip, quint32 network, int prefixLength) {
    const quint32 mask =
        prefixLength <= 0 ? 0U : (0xFFFFFFFFU << static_cast<unsigned>(32 - std::clamp(prefixLength, 0, 32)));
    return (ip & mask) == (network & mask);
}

bool isNonPublicIpv4(quint32 ip) {
    struct Network {
        quint32 network;
        int prefixLength;
    };
    static constexpr Network kNonPublicNetworks[] = {
        {0x00000000U, 8},  // 0.0.0.0/8
        {0x0A000000U, 8},  // 10.0.0.0/8
        {0x64400000U, 10}, // 100.64.0.0/10
        {0x7F000000U, 8},  // 127.0.0.0/8
        {0xA9FE0000U, 16}, // 169.254.0.0/16
        {0xAC100000U, 12}, // 172.16.0.0/12
        {0xC0000000U, 24}, // 192.0.0.0/24
        {0xC0000200U, 24}, // 192.0.2.0/24
        {0xC0586300U, 24}, // 192.88.99.0/24
        {0xC0A80000U, 16}, // 192.168.0.0/16
        {0xC6120000U, 15}, // 198.18.0.0/15
        {0xC6336400U, 24}, // 198.51.100.0/24
        {0xCB007100U, 24}, // 203.0.113.0/24
        {0xE0000000U, 4},  // 224.0.0.0/4
        {0xF0000000U, 4},  // 240.0.0.0/4
    };
    for (const Network& entry : kNonPublicNetworks) {
        if (ipv4InNetwork(ip, entry.network, entry.prefixLength)) {
            return true;
        }
    }
    return false;
}

bool isNonPublicIpv6(const QHostAddress& address) {
    bool mappedOk = false;
    const quint32 mapped = address.toIPv4Address(&mappedOk);
    if (mappedOk) {
        return isNonPublicIpv4(mapped);
    }
    if (address.isLoopback() || address.isNull()) {
        return true;
    }
    const Q_IPV6ADDR segments = address.toIPv6Address();
    bool allZero = true;
    for (const quint8 byte : segments.c) {
        if (byte != 0) {
            allZero = false;
            break;
        }
    }
    if (allZero) {
        return true;
    }
    if ((segments.c[0] & 0xFEU) == 0xFCU) {
        return true; // fc00::/7 unique local
    }
    if (segments.c[0] == 0xFEU && (segments.c[1] & 0xC0U) == 0x80U) {
        return true; // fe80::/10 link local
    }
    if (segments.c[0] == 0xFFU) {
        return true; // ff00::/8 multicast
    }
    if (segments.c[0] == 0x20U && segments.c[1] == 0x01U && segments.c[2] == 0x0DU && segments.c[3] == 0xB8U) {
        return true; // 2001:db8::/32 documentation
    }
    return false;
}

bool hostIsNonPublic(QString host) {
    host = host.trimmed().toLower();
    while (host.endsWith(QLatin1Char('.'))) {
        host.chop(1);
    }
    if (host.isEmpty()) {
        return true;
    }
    if (host.startsWith(QLatin1Char('[')) && host.endsWith(QLatin1Char(']'))) {
        host = host.mid(1, host.size() - 2);
    }
    const QString withoutZone = host.contains(QLatin1Char(':')) && host.contains(QLatin1Char('%'))
                                    ? host.section(QLatin1Char('%'), 0, 0)
                                    : host;
    QHostAddress address;
    if (address.setAddress(withoutZone)) {
        if (address.protocol() == QAbstractSocket::IPv4Protocol) {
            return isNonPublicIpv4(address.toIPv4Address());
        }
        return isNonPublicIpv6(address);
    }
    if (host.contains(QLatin1Char(':'))) {
        // Malformed or zone-scoped IPv6 literal: never treat it as a hostname.
        return true;
    }
    return host == QLatin1String("localhost") || host.endsWith(QLatin1String(".localhost"));
}

bool isPublicHttpUrl(const QString& rawUrl) {
    const QUrl url(rawUrl.trimmed());
    if (!url.isValid() || url.host().isEmpty()) {
        return false;
    }
    const QString scheme = url.scheme().toLower();
    if (scheme != QLatin1String("http") && scheme != QLatin1String("https")) {
        return false;
    }
    return !hostIsNonPublic(url.host());
}

bool sameUrlOrigin(const QUrl& left, const QUrl& right) {
    if (!left.isValid() || !right.isValid()) {
        return false;
    }
    const QString leftScheme = left.scheme().toLower();
    const QString rightScheme = right.scheme().toLower();
    if (leftScheme.isEmpty() || leftScheme != rightScheme) {
        return false;
    }
    if (left.host().isEmpty() || left.host().compare(right.host(), Qt::CaseInsensitive) != 0) {
        return false;
    }
    const int leftDefaultPort = leftScheme == QLatin1String("https") ? 443 : 80;
    const int rightDefaultPort = rightScheme == QLatin1String("https") ? 443 : 80;
    return left.port(leftDefaultPort) == right.port(rightDefaultPort);
}

QString buildProxiedSubtitleUrl(const QString& serverUrl, const QString& subtitleUrl) {
    const QUrl base(serverUrl.trimmed());
    if (!base.isValid() || base.host().isEmpty()) {
        return {};
    }
    const QString scheme = base.scheme().toLower();
    if (scheme != QLatin1String("http") && scheme != QLatin1String("https")) {
        return {};
    }
    if (!isPublicHttpUrl(subtitleUrl)) {
        return {};
    }
    QUrl proxyUrl(base);
    QString basePath = proxyUrl.path();
    while (basePath.endsWith(QLatin1Char('/'))) {
        basePath.chop(1);
    }
    proxyUrl.setPath(basePath + QStringLiteral("/subtitles.vtt"));
    QUrlQuery query;
    query.addQueryItem(QStringLiteral("from"), subtitleUrl.trimmed());
    proxyUrl.setQuery(query);
    return proxyUrl.toString(QUrl::FullyEncoded);
}

constexpr double kChapterRestartThresholdSecs = 3.0;
constexpr double kChapterDedupEpsilonSecs = 0.001;
constexpr double kNextChapterEpsilonSecs = 0.5;

QString firstNonEmptyLine(const QString& raw) {
    for (const QString& line : raw.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) {
            return trimmed;
        }
    }
    return {};
}

QString formatAddonSubtitleLabel(const PlayerSubtitleEntry& sub) {
    QStringList parts;
    const QString trimmedLabel = sub.label.trimmed();
    const QString trimmedLang = sub.lang.trimmed();
    if (!trimmedLabel.isEmpty()) {
        parts.append(trimmedLabel);
    }
    if (!trimmedLang.isEmpty() && !trimmedLabel.contains(trimmedLang, Qt::CaseInsensitive)) {
        parts.append(trimmedLang.toUpper());
    }
    parts.append(QStringLiteral("Addon"));
    return parts.join(QStringLiteral(" • "));
}

#if defined(Q_OS_WIN)
class WindowsPowerEventFilter final : public QAbstractNativeEventFilter {
public:
    WindowsPowerEventFilter(std::function<void()> onSuspend, std::function<void()> onResume)
        : m_onSuspend(std::move(onSuspend))
        , m_onResume(std::move(onResume)) { }

    bool nativeEventFilter(const QByteArray& eventType, void* message, qintptr* /*result*/) override {
        if (eventType != QByteArrayLiteral("windows_generic_MSG") &&
            eventType != QByteArrayLiteral("windows_dispatcher_MSG")) {
            return false;
        }
        const auto* msg = static_cast<const MSG*>(message);
        if (msg != nullptr && msg->message == WM_POWERBROADCAST) {
            if (msg->wParam == PBT_APMSUSPEND && m_onSuspend) {
                m_onSuspend();
            } else if ((msg->wParam == PBT_APMRESUMEAUTOMATIC || msg->wParam == PBT_APMRESUMESUSPEND) && m_onResume) {
                m_onResume();
            }
        }
        return false;
    }

private:
    std::function<void()> m_onSuspend;
    std::function<void()> m_onResume;
};
#endif

} // namespace

MpvPlayerController::MpvPlayerController(QObject* parent)
    : QObject(parent)
    , m_renderBackend(createVideoRenderBackend(this))
    , m_wakeupState(std::make_shared<WakeupState>()) {
    m_wakeupState->controller = this;
    m_rendererStartupTimer.setSingleShot(true);
    m_rendererStartupTimer.setInterval(15000);
    connect(&m_rendererStartupTimer, &QTimer::timeout, this,
            [this]() { failPendingMediaLoad(tr("Timed out waiting for video output.")); });

    if (m_renderBackend != nullptr) {
        connect(m_renderBackend.get(), &VideoRenderBackend::diagnosticsChanged, this,
                &MpvPlayerController::handleBackendDiagnosticsChanged);
        connect(m_renderBackend.get(), &VideoRenderBackend::displayRefreshRateChanged, this, [this](double hz) {
            if (std::abs(m_displayRefreshRate - hz) > 0.001) {
                m_displayRefreshRate = hz;
                syncDisplayFpsOverride();
                emit displayRefreshRateChanged();
            }
        });
        connect(m_renderBackend.get(), &VideoRenderBackend::rendererFallbackOccurred, this,
                &MpvPlayerController::setFallbackWarning);
        connect(m_renderBackend.get(), &VideoRenderBackend::contextInvalidated, this,
                &MpvPlayerController::handleBackendContextInvalidated);
    }
    connectSleepMonitor();
}

MpvPlayerController::~MpvPlayerController() {
    shutdown();
}

MpvPlayerController* MpvPlayerController::create(QQmlEngine* qmlEngine, QJSEngine* jsEngine) {
    Q_UNUSED(qmlEngine);
    Q_UNUSED(jsEngine);
    return new MpvPlayerController();
}

bool MpvPlayerController::debugMediaInputEnabled() const {
#if !defined(NDEBUG)
    return true;
#else
    return qEnvironmentVariableIsSet("STREMIO_DEBUG_PLAYER_INPUT");
#endif
}

bool MpvPlayerController::isAllowedAddonSubtitleUrl(const QString& rawUrl) {
    return isPublicHttpUrl(rawUrl);
}

bool MpvPlayerController::isAllowedPlaybackUrl(const QString& rawUrl, const QString& serverUrl) {
    if (isPublicHttpUrl(rawUrl)) {
        return true;
    }
    const QUrl url(rawUrl.trimmed());
    const QString scheme = url.scheme().toLower();
    if (!url.isValid() || url.host().isEmpty() ||
        (scheme != QLatin1String("http") && scheme != QLatin1String("https"))) {
        return false;
    }
    const QUrl server(serverUrl.trimmed());
    if (!server.isValid() || server.host().isEmpty()) {
        return false;
    }
    return sameUrlOrigin(url, server);
}

bool MpvPlayerController::isAllowedVerifiedLocalUrl(const QString& rawUrl) {
    const QUrl url(rawUrl.trimmed());
    const QString scheme = url.scheme().toLower();
    if (!url.isValid() || scheme != QLatin1String("http") || !url.userInfo().isEmpty()) {
        return false;
    }
    const QString host = url.host().toLower();
    return host == QLatin1String("127.0.0.1") || host == QLatin1String("localhost") || host == QLatin1String("::1") ||
           host.endsWith(QLatin1String(".localhost"));
}

QString MpvPlayerController::proxiedSubtitleUrl(const QString& serverUrl, const QString& subtitleUrl) {
    return buildProxiedSubtitleUrl(serverUrl, subtitleUrl);
}

bool MpvPlayerController::shouldUseFfmpegStream(const QString& url, const QString& serverUrl) {
    const QUrl parsed(url);
    const QString scheme = parsed.scheme().toLower();
    if (scheme != QLatin1String("http") && scheme != QLatin1String("https")) {
        return false;
    }
    const QString host = parsed.host().toLower();
    if (host == QLatin1String("127.0.0.1") || host == QLatin1String("localhost") || host == QLatin1String("::1") ||
        host.endsWith(QLatin1String(".localhost"))) {
        return true;
    }
    if (!serverUrl.isEmpty()) {
        const QUrl server(serverUrl);
        if (server.isValid() && !server.host().isEmpty()) {
            const int targetPort = parsed.port(scheme == QLatin1String("https") ? 443 : 80);
            const QString serverScheme = server.scheme().toLower();
            const int serverPort = server.port(serverScheme == QLatin1String("https") ? 443 : 80);
            if (scheme == serverScheme && host == server.host().toLower() && targetPort == serverPort) {
                return true;
            }
        }
    }
    return false;
}

bool MpvPlayerController::backendAvailable() const {
    return m_renderBackend != nullptr && m_renderBackend->isAvailable();
}

bool MpvPlayerController::active() const {
    return m_active;
}

bool MpvPlayerController::hasMedia() const {
    return m_hasMedia;
}

bool MpvPlayerController::playing() const {
    return m_playing;
}

bool MpvPlayerController::paused() const {
    return m_paused;
}

bool MpvPlayerController::buffering() const {
    return m_buffering;
}

bool MpvPlayerController::seeking() const {
    return m_seeking;
}

bool MpvPlayerController::eofReached() const {
    return m_eofReached;
}

double MpvPlayerController::position() const {
    return m_position;
}

double MpvPlayerController::duration() const {
    return m_duration;
}

double MpvPlayerController::bufferedPosition() const {
    return m_bufferedPosition;
}

int MpvPlayerController::cacheBufferingPercent() const {
    return m_cacheBufferingPercent;
}

double MpvPlayerController::cacheSpeedBytesPerSec() const {
    return m_cacheSpeedBytesPerSec;
}

bool MpvPlayerController::hasStreamStats() const {
    return m_hasStreamStats;
}

QString MpvPlayerController::streamDownloadSpeed() const {
    return m_streamDownloadSpeed;
}

QString MpvPlayerController::streamUploadSpeed() const {
    return m_streamUploadSpeed;
}

int MpvPlayerController::streamPeerCount() const {
    return m_streamPeerCount;
}

double MpvPlayerController::streamProgress() const {
    return m_streamProgress;
}

double MpvPlayerController::volume() const {
    return m_volume;
}

int MpvPlayerController::volumeMax() const {
    return m_volumeMax;
}

bool MpvPlayerController::muted() const {
    return m_muted;
}

QStringList MpvPlayerController::audioDeviceIds() const {
    return m_audioDeviceIds;
}

QStringList MpvPlayerController::audioDeviceLabels() const {
    return m_audioDeviceLabels;
}

QString MpvPlayerController::effectiveAudioDevice() const {
    return m_effectiveAudioDevice;
}

bool MpvPlayerController::audioDeviceMissing() const {
    return m_audioDeviceMissing;
}

bool MpvPlayerController::passthroughOverridingSync() const {
    return m_passthroughOverridingSync;
}

bool MpvPlayerController::motionFallbackActive() const {
    return m_motionFallbackActive;
}

bool MpvPlayerController::debandSuppressedForBattery() const {
    return m_videoSettings.scalingProfile == QLatin1String("battery") &&
           (m_videoSettings.debandPreset == QLatin1String("medium") ||
            m_videoSettings.debandPreset == QLatin1String("high"));
}

bool MpvPlayerController::effectiveAssStylingNoOverride() const {
    return resolveEffectiveSubAssOverride() == QLatin1String("no");
}

QString MpvPlayerController::shaderNotice() const {
    return m_shaderNotice;
}

QString MpvPlayerController::aspectRatioOverride() const {
    return m_aspectRatioOverride;
}

double MpvPlayerController::panscan() const {
    return m_panscan;
}

int MpvPlayerController::videoRotation() const {
    return m_videoRotation;
}

double MpvPlayerController::audioDelaySecs() const {
    return m_audioDelaySecs;
}

double MpvPlayerController::subDelaySecs() const {
    return m_subDelaySecs;
}

QString MpvPlayerController::sessionDeinterlaceOverride() const {
    return m_sessionDeinterlaceOverride;
}

bool MpvPlayerController::hasSessionDebandOverride() const {
    return m_hasSessionDebandOverride;
}

bool MpvPlayerController::sessionDebandActive() const {
    if (m_hasSessionDebandOverride) {
        return m_sessionDebandOverride;
    }
    return resolveEffectiveDebandPreset() != QLatin1String("off");
}

double MpvPlayerController::playbackSpeed() const {
    return m_playbackSpeed;
}

QString MpvPlayerController::activeRenderer() const {
    return m_activeRenderer;
}

QString MpvPlayerController::activeHwdec() const {
    return m_activeHwdec;
}

QString MpvPlayerController::fallbackWarning() const {
    return m_fallbackWarning;
}

QString MpvPlayerController::lastError() const {
    return m_lastError;
}

QString MpvPlayerController::statusMessage() const {
    return m_statusMessage;
}

QString MpvPlayerController::mediaTitle() const {
    return m_mediaTitle;
}

QString MpvPlayerController::openingTitle() const {
    return m_openingTitle;
}

QString MpvPlayerController::streamLabel() const {
    return m_streamLabel;
}

bool MpvPlayerController::hasNextEpisode() const {
    return m_hasNextEpisode;
}

QString MpvPlayerController::nextEpisodeTitle() const {
    return m_nextEpisodeTitle;
}

bool MpvPlayerController::skipSegmentVisible() const {
    return m_skipSegmentVisible;
}

QString MpvPlayerController::skipSegmentLabel() const {
    return m_skipSegmentLabel;
}

QStringList MpvPlayerController::skipSegmentKinds() const {
    return m_skipSegmentKinds;
}

QStringList MpvPlayerController::skipSegmentLabels() const {
    return m_skipSegmentLabels;
}

QList<double> MpvPlayerController::skipSegmentStarts() const {
    return m_skipSegmentStarts;
}

QList<double> MpvPlayerController::skipSegmentEnds() const {
    return m_skipSegmentEnds;
}

int MpvPlayerController::skipSegmentCount() const {
    return static_cast<int>(m_skipSegmentStarts.size());
}

QList<double> MpvPlayerController::chapterTimes() const {
    return m_chapterTimes;
}

QStringList MpvPlayerController::chapterTitles() const {
    return m_chapterTitles;
}

int MpvPlayerController::chapterCount() const {
    return static_cast<int>(m_chapterTimes.size());
}

int MpvPlayerController::currentChapterIndex() const {
    return m_currentChapterIndex;
}

QString MpvPlayerController::sleepTimerLabel() const {
    return m_sleepTimerLabel;
}

int MpvPlayerController::sleepTimerMode() const {
    return m_sleepTimerMode;
}

double MpvPlayerController::seekStepSeconds() const {
    return m_seekStepSeconds;
}

double MpvPlayerController::shortSeekStepSeconds() const {
    return m_shortSeekStepSeconds;
}

int MpvPlayerController::subtitleBottomMargin() const {
    return m_subtitleBottomMargin;
}

QList<int> MpvPlayerController::audioTrackIds() const {
    return m_audioTrackIds;
}

QStringList MpvPlayerController::audioTrackLabels() const {
    return m_audioTrackLabels;
}

int MpvPlayerController::activeAudioTrackId() const {
    return m_activeAudioTrackId;
}

QList<int> MpvPlayerController::subtitleTrackIds() const {
    return m_subtitleTrackIds;
}

QStringList MpvPlayerController::subtitleTrackLabels() const {
    return m_subtitleTrackLabels;
}

int MpvPlayerController::activeSubtitleTrackId() const {
    return m_activeSubtitleTrackId;
}

int MpvPlayerController::activeSecondarySubtitleTrackId() const {
    return m_activeSecondarySubtitleTrackId;
}

double MpvPlayerController::displayRefreshRate() const {
    return m_displayRefreshRate;
}

bool MpvPlayerController::softwareRenderer() const {
    return m_softwareRenderer;
}

QString MpvPlayerController::glRenderer() const {
    return m_glRenderer;
}

int MpvPlayerController::targetWidth() const {
    return m_targetWidth;
}

int MpvPlayerController::targetHeight() const {
    return m_targetHeight;
}

int MpvPlayerController::targetBitDepth() const {
    return m_targetBitDepth;
}

QString MpvPlayerController::diagnosticsExportStatus() const {
    return m_diagnosticsExportStatus;
}

void MpvPlayerController::attachWindow(QQuickWindow* window) {
    if (m_window != nullptr) {
        disconnect(m_window, &QWindow::visibilityChanged, this, &MpvPlayerController::syncMinimizedPause);
    }
    if (m_window != window) {
        m_hwdecContextId = 0;
    }
    m_window = window;
    if (window != nullptr) {
        connect(window, &QWindow::visibilityChanged, this, &MpvPlayerController::syncMinimizedPause);
    }
    syncMinimizedPause();
    if (m_renderBackend != nullptr) {
        m_renderBackend->attachWindow(window, m_mpv);
        m_displayRefreshRate = m_renderBackend->displayRefreshRate();
        emit displayRefreshRateChanged();
    }
    attachMediaControls();
}

void MpvPlayerController::attachMediaControls() {
    if (m_bridge.isNull() || !m_bridge->sessionReady()) {
        return;
    }
    std::uint64_t hwnd = 0;
#if defined(Q_OS_WIN)
    if (m_window != nullptr) {
        hwnd = static_cast<std::uint64_t>(m_window->winId());
    }
#endif
    m_bridge->withActiveSession([hwnd](const auto& session) { session.player_attach_media_controls(hwnd); });
}

void MpvPlayerController::attachBridge(BridgeClient* bridge) {
    if (m_bridge == bridge) {
        return;
    }
    if (m_bridge != nullptr) {
        disconnect(m_bridge, nullptr, this, nullptr);
    }
    m_bridge = bridge;
    if (m_bridge == nullptr) {
        return;
    }

    connect(m_bridge, &BridgeClient::playerOpening, this, &MpvPlayerController::handlePlayerOpening);
    connect(m_bridge, &BridgeClient::playerLoadMedia, this, &MpvPlayerController::handlePlayerLoadMedia);
    connect(m_bridge, &BridgeClient::playerSubtitlesUpdated, this, &MpvPlayerController::handlePlayerSubtitlesUpdated);
    connect(m_bridge, &BridgeClient::playerSubtitleStyleSynced, this,
            &MpvPlayerController::handlePlayerSubtitleStyleSynced);
    connect(m_bridge, &BridgeClient::playerEpisodeSummaryUpdated, this,
            &MpvPlayerController::handlePlayerEpisodeSummaryUpdated);
    connect(m_bridge, &BridgeClient::playerSkipSegmentUpdated, this, &MpvPlayerController::handlePlayerSkipSegment);
    connect(m_bridge, &BridgeClient::playerSkipSegmentsUpdated, this,
            &MpvPlayerController::handlePlayerSkipSegmentsUpdated);
    connect(m_bridge, &BridgeClient::playerSleepTimerLabelUpdated, this,
            &MpvPlayerController::handlePlayerSleepTimerLabel);
    connect(m_bridge, &BridgeClient::playerMediaCommandReceived, this, &MpvPlayerController::handlePlayerMediaCommand);
    connect(m_bridge, &BridgeClient::playerErrorReceived, this, &MpvPlayerController::handlePlayerError);
    connect(m_bridge, &BridgeClient::playerDownloadStateUpdated, this,
            [this](const QString& downloadId, const QString& status, double progress, bool canDownload,
                   bool isLocalPlayback) {
                if (m_downloadId == downloadId && m_downloadStatus == status && m_downloadProgress == progress &&
                    m_canDownloadCurrentStream == canDownload && m_isLocalPlayback == isLocalPlayback) {
                    return;
                }
                m_downloadId = downloadId;
                m_downloadStatus = status;
                m_downloadProgress = progress;
                m_canDownloadCurrentStream = canDownload;
                m_isLocalPlayback = isLocalPlayback;
                emit downloadStateChanged();
            });
    connect(m_bridge, &BridgeClient::playerCloseRequested, this, &MpvPlayerController::handlePlayerCloseRequested);
    connect(m_bridge, &BridgeClient::playerEpisodeFallbackToDetails, this,
            &MpvPlayerController::handlePlayerEpisodeFallback);
    connect(m_bridge, &BridgeClient::streamingStatsUpdated, this, &MpvPlayerController::handleStreamingStatsUpdated);
    connect(m_bridge, &BridgeClient::videoEngineSettingsUpdated, this, &MpvPlayerController::applyVideoEngineSettings);
    connect(m_bridge, &BridgeClient::settingsSynced, this, &MpvPlayerController::handleSettingsSynced);
    connect(m_bridge, &BridgeClient::sessionStateChanged, this, [this]() { attachMediaControls(); });

    attachMediaControls();
    m_bridge->replaySettingsState();
}

void MpvPlayerController::onMpvWakeup(void* ctx) {
    auto* state = static_cast<WakeupState*>(ctx);
    if (state == nullptr || !state->enabled.load(std::memory_order_acquire)) {
        return;
    }
    const QMutexLocker lock(&state->mutex);
    if (!state->enabled.load(std::memory_order_acquire) || state->controller == nullptr) {
        return;
    }
    MpvPlayerController* target = state->controller.data();
    QMetaObject::invokeMethod(target, &MpvPlayerController::drainEvents, Qt::QueuedConnection);
}

bool MpvPlayerController::ensureMpvInitialized() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv != nullptr) {
        return true;
    }
    if (!backendAvailable()) {
        setLastError(QStringLiteral("Video playback backend is not available on this platform yet."));
        return false;
    }

    mpv_handle* handle = mpv_create();
    if (handle == nullptr) {
        setLastError(QStringLiteral("Failed to create libmpv handle."));
        return false;
    }

    // Core Under-QML and SDR playback defaults.
    setOptionOrWarn(handle, "vo", "libmpv");
    setOptionOrWarn(handle, "terminal", "no");
    setOptionOrWarn(handle, "osc", "no");
    setOptionOrWarn(handle, "osd-level", "0");
    setOptionOrWarn(handle, "input-default-bindings", "no");
    setOptionOrWarn(handle, "input-vo-keyboard", "no");
    setOptionOrWarn(handle, "keep-open", "yes");
    setOptionOrWarn(handle, "video-sync", "audio");
    // Paired with MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME = 0 so audio-synced
    // frames are not delivered ~50 ms (default timing_offset) ahead of audio.
    setOptionOrWarn(handle, "video-timing-offset", "0");
    setOptionOrWarn(handle, "hwdec", "auto-safe");
    setOptionOrWarn(handle, "target-colorspace-hint", "no");
    setOptionOrWarn(handle, "dither", "fruit");
    const QString cacheRoot = QStandardPaths::writableLocation(QStandardPaths::CacheLocation);
    if (!cacheRoot.isEmpty()) {
        // libmpv disables the default cache path along with its configuration.
        const QString shaderCacheDir = QDir(cacheRoot).filePath(QStringLiteral("mpv-shaders"));
        if (QDir().mkpath(shaderCacheDir)) {
            setOptionOrWarn(handle, "gpu-shader-cache-dir", shaderCacheDir.toUtf8().constData());
        }
    }
    setOptionOrWarn(handle, "dither-depth", "auto");
    setOptionOrWarn(handle, "hdr-compute-peak", "yes");
    setOptionOrWarn(handle, "allow-delayed-peak-detect", "yes");
    setOptionOrWarn(handle, "sub-auto", "fuzzy");
    setOptionOrWarn(handle, "sub-ass", "yes");
    setOptionOrWarn(handle, "sub-margin-y", QByteArray::number(m_subtitleBottomMargin).constData());
    setOptionOrWarn(handle, "volume-max", QByteArray::number(m_volumeMax).constData());
    setOptionOrWarn(handle, "audio-pitch-correction", "yes");
    setOptionOrWarn(handle, "force-seekable", "yes");
    setOptionOrWarn(handle, "cache", "yes");
    setOptionOrWarn(handle, "demuxer-max-bytes", "134217728");
    setOptionOrWarn(handle, "demuxer-max-back-bytes", "67108864");
    setOptionOrWarn(handle, "demuxer-hysteresis-bytes", "16777216");
    setOptionOrWarn(handle, "demuxer-readahead-secs", "30");
    setOptionOrWarn(handle, "network-timeout", "60");
    setOptionOrWarn(handle, "stream-lavf-o", "reconnect=1,reconnect_streamed=1,reconnect_delay_max=5");

    const int initErr = mpv_initialize(handle);
    if (initErr < 0) {
        setLastError(
            QStringLiteral("Failed to initialize libmpv: %1").arg(QString::fromUtf8(mpv_error_string(initErr))));
        mpv_destroy(handle);
        return false;
    }

    mpv_request_log_messages(handle, "warn");
    mpv_observe_property(handle, kPropPause, "pause", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropTimePos, "time-pos", MPV_FORMAT_DOUBLE);
    mpv_observe_property(handle, kPropDuration, "duration", MPV_FORMAT_DOUBLE);
    mpv_observe_property(handle, kPropEofReached, "eof-reached", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropCoreIdle, "core-idle", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropHwdecCurrent, "hwdec-current", MPV_FORMAT_STRING);
    mpv_observe_property(handle, kPropMediaTitle, "media-title", MPV_FORMAT_STRING);
    mpv_observe_property(handle, kPropPausedForCache, "paused-for-cache", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropDemuxerCacheTime, "demuxer-cache-time", MPV_FORMAT_DOUBLE);
    mpv_observe_property(handle, kPropCacheBufferingState, "cache-buffering-state", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropCacheSpeed, "cache-speed", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropSeeking, "seeking", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropVolume, "volume", MPV_FORMAT_DOUBLE);
    mpv_observe_property(handle, kPropMute, "mute", MPV_FORMAT_FLAG);
    mpv_observe_property(handle, kPropSpeed, "speed", MPV_FORMAT_DOUBLE);
    mpv_observe_property(handle, kPropAid, "aid", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropSid, "sid", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropSecondarySid, "secondary-sid", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropTrackList, "track-list", MPV_FORMAT_NODE);
    mpv_observe_property(handle, kPropChapterList, "chapter-list", MPV_FORMAT_NODE);
    mpv_observe_property(handle, kPropChapter, "chapter", MPV_FORMAT_INT64);
    mpv_observe_property(handle, kPropAudioDeviceList, "audio-device-list", MPV_FORMAT_NODE);

    {
        const QMutexLocker lock(&m_wakeupState->mutex);
        m_wakeupState->controller = this;
        m_wakeupState->enabled.store(true, std::memory_order_release);
    }
    mpv_set_wakeup_callback(handle, &MpvPlayerController::onMpvWakeup, m_wakeupState.get());

    m_mpv = handle;
    m_dv7FilterApplied = false;
    m_loudnessFilterApplied = false;
    m_appliedLoudnessPreset = QStringLiteral("off");
    m_appliedHwdecChain.clear();
    applyEffectiveHwdec();
    restoreRemovedAdvancedMpvOptions();
    applyAudioSettings();
    applySyncAndInterpolation();
    applyHdrAndDeband();
    applyDeinterlace();
    applyScalingProfile();
    applyCacheAndSeekSettings();
    applyScreenshotFormat();
    applyCustomShaders();
    applyAdvancedMpvOptions();
    applyDv7Filter();
    applySessionVideoControls();
    if (m_hasSubtitleStyle) {
        applySubtitleStyle(m_subtitleStyle);
    }
    if (m_renderBackend != nullptr) {
        m_renderBackend->setMpvHandle(m_mpv);
    }
    qCInfo(lcMpv) << "libmpv initialized with Client API" << mpv_client_api_version();
    return true;
#else
    setLastError(QStringLiteral("Video playback backend is not available on this platform yet."));
    return false;
#endif
}

void MpvPlayerController::shutdown() {
    m_shuttingDown = true;
    cancelPendingMediaLoad();
    m_pausedForMinimize = false;
    m_resumeRecoveryPending = false;
    disconnectSleepMonitor();
#if STREMIO_HAS_LIBMPV
    {
        const QMutexLocker lock(&m_wakeupState->mutex);
        m_wakeupState->enabled.store(false, std::memory_order_release);
        m_wakeupState->controller.clear();
    }

    if (m_renderBackend != nullptr) {
        m_renderBackend->setActive(false);
        m_renderBackend->detachWindow();
    }

    if (m_mpv != nullptr) {
        mpv_set_wakeup_callback(m_mpv, nullptr, nullptr);
        mpv_terminate_destroy(m_mpv);
        m_mpv = nullptr;
    }
#else
    if (m_renderBackend != nullptr) {
        m_renderBackend->setActive(false);
        m_renderBackend->detachWindow();
    }
#endif
    m_streamGeneration = 0;
    m_activePlaylistEntryId = 0;
    m_startedPlaylistEntryId = 0;
    m_loadedPlaylistEntryId = 0;
    m_httpHeadersActive = false;
    m_active = false;
    m_hasMedia = false;
    m_fileLoaded = false;
    m_coreIdle = true;
    m_paused = false;
    m_requestedPause = false;
    const bool wasBuffering = m_buffering;
    m_buffering = false;
    if (wasBuffering && !m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_player_buffering(false); });
    }
    m_eofReached = false;
    m_hwdecContextId = 0;
    m_dv7FilterApplied = false;
    m_loudnessFilterApplied = false;
    m_appliedLoudnessPreset = QStringLiteral("off");
    m_appliedHwdecChain.clear();
    m_appliedAdvancedOptionKeys.clear();
    m_advancedOptionOriginalValues.clear();
    resetSessionVideoControlsState();
    m_embeddedSubtitleIds.clear();
    m_embeddedSubtitleLabels.clear();
    m_subtitleTrackIds.clear();
    m_subtitleTrackLabels.clear();
    m_addonSubtitles.clear();
    m_requestedAddonUrls.clear();
    m_pendingLoadfileRequests.clear();
    m_pendingSubAddRequests.clear();
    m_pendingScreenshotRequests.clear();
    m_pendingSecondarySubtitleUrl.clear();
    m_pendingSecondarySubtitleAddonUrl.clear();
    m_userChangedSubtitle = false;
    m_autoSelectedAddonSubtitle = false;
    m_autoSelectedAddonUrl.clear();
    clearChapterState();
    clearSkipSegmentList();
    updatePlayingState();
}

void MpvPlayerController::setActive(bool active) {
    if (!active) {
        cancelPendingMediaLoad();
    }
    if (m_active == active) {
        return;
    }
    m_active = active;
    if (active && backendAvailable()) {
        ensureMpvInitialized();
    }
    if (m_renderBackend != nullptr) {
        m_renderBackend->setActive(active && m_mpv != nullptr);
    }
    emit activeChanged();
}

void MpvPlayerController::loadMedia(const QString& urlOrPath) {
    loadResolvedMedia(urlOrPath, {}, 0.0, {}, 0);
}

void MpvPlayerController::loadResolvedMedia(const QString& urlOrPath, const QVector<PlayerHttpHeaderEntry>& headers,
                                            double startOffsetSecs, const QVector<PlayerSubtitleEntry>& subtitles,
                                            std::uint64_t generation) {
    const QString trimmed = urlOrPath.trimmed();
    if (trimmed.isEmpty()) {
        return;
    }
#if STREMIO_HAS_LIBMPV
    clearError();
    clearStatusMessage();
    if (!ensureMpvInitialized()) {
        return;
    }
    if (m_renderBackend != nullptr && !m_active) {
        m_active = true;
        emit activeChanged();
    }
    if (m_renderBackend != nullptr) {
        m_renderBackend->setActive(true);
    }
    if (m_window != nullptr) {
        const auto output = m_renderBackend->diagnostics();
        if (output.contextId == 0) {
            // Qt may need another render pass before the context is available.
            m_pendingMediaLoad.emplace();
            m_pendingMediaLoad->generation = generation;
            m_pendingMediaLoad->url = trimmed;
            m_pendingMediaLoad->httpHeaders = headers;
            m_pendingMediaLoad->startOffsetSecs = startOffsetSecs;
            m_pendingMediaLoad->subtitles = subtitles;
            m_rendererStartupTimer.start();
            m_window->update();
            return;
        }
        m_detectedHwdecChain = output.hwdecChain;
        m_softwareRenderer = output.softwareRenderer;
    }
    // A newer load can reach the controller before Qt delivers readiness.
    cancelPendingMediaLoad();
    if (!applyEffectiveHwdec()) {
        failMediaLoad(generation, tr("Could not apply the hardware decoding setting."));
        return;
    }

    m_resumeRecoveryPending = false;
    const QUrl parsedMediaUrl(trimmed);
    const bool mediaIsHttps =
        parsedMediaUrl.isValid() && parsedMediaUrl.scheme().compare(QLatin1String("https"), Qt::CaseInsensitive) == 0;
    const QVector<PlayerHttpHeaderEntry> effectiveHeaders = mediaIsHttps ? headers : QVector<PlayerHttpHeaderEntry> {};
    applyHttpHeaders(effectiveHeaders);
    m_httpHeadersActive = !effectiveHeaders.isEmpty();

    if (std::isfinite(startOffsetSecs) && startOffsetSecs > 0.5) {
        const QByteArray startUtf8 = QByteArray::number(startOffsetSecs, 'f', 3);
        setPropertyStringOrWarn(m_mpv, "start", startUtf8.constData());
    } else {
        setPropertyStringOrWarn(m_mpv, "start", "none");
    }

    const bool hasResumeOffset = std::isfinite(startOffsetSecs) && startOffsetSecs > 0.5;
    m_streamGeneration = generation;
    m_activePlaylistEntryId = 0;
    m_startedPlaylistEntryId = 0;
    m_loadedPlaylistEntryId = 0;
    m_fileLoaded = false;
    m_seeking = hasResumeOffset;
    m_bufferedPosition = 0.0;
    m_cacheBufferingPercent = 0;
    m_cacheSpeedBytesPerSec = 0.0;
    m_hasStreamStats = false;
    m_streamDownloadSpeed.clear();
    m_streamUploadSpeed.clear();
    m_streamPeerCount = 0;
    m_streamProgress = 0.0;
    emit bufferStateChanged();
    emit streamStatsChanged();
    m_addonSubtitles = subtitles;
    m_requestedAddonUrls.clear();
    m_pendingSubAddRequests.clear();
    m_pendingSecondarySubtitleUrl.clear();
    m_pendingSecondarySubtitleAddonUrl.clear();
    m_userChangedSubtitle = false;
    m_autoSelectedAddonSubtitle = false;
    m_autoSelectedAddonUrl.clear();
    m_audioTrackIds.clear();
    m_audioTrackLabels.clear();
    m_embeddedSubtitleIds.clear();
    m_embeddedSubtitleLabels.clear();
    m_subtitleTrackIds.clear();
    m_subtitleTrackLabels.clear();
    m_activeAudioTrackId = -1;
    m_activeSubtitleTrackId = 0;
    m_activeSecondarySubtitleTrackId = 0;
    clearChapterState();
    clearSkipSegmentList();
    rebuildSubtitleTrackList();
    emit tracksChanged();

    qCInfo(lcMpv).noquote() << QStringLiteral("loading media: %1 (headers=%2, start=%3s, subs=%4)")
                                   .arg(sanitizeMediaTargetForLog(trimmed))
                                   .arg(effectiveHeaders.size())
                                   .arg(startOffsetSecs > 0.5 ? startOffsetSecs : 0.0, 0, 'f', 1)
                                   .arg(subtitles.size());

    // Route local streaming server HTTP(S) URLs through FFmpeg's stream_lavf
    // backend: libmpv's stream_curl stalls for 30s per retry without re-sending
    // Range requests after a seek disconnect against the local server. Remote
    // HTTP(S) streams stay on stream_curl to preserve HTTP/2 and HTTP/3 seeking.
    const QString serverUrl = m_bridge.isNull() ? QString() : m_bridge->serverUrl();
    const QString loadTarget =
        shouldUseFfmpegStream(trimmed, serverUrl) ? QStringLiteral("ffmpeg://") + trimmed : trimmed;
    const bool pauseForMinimize = shouldPauseForMinimizedWindow();
    m_pausedForMinimize = requestPause(pauseForMinimize) && pauseForMinimize;

    const QByteArray targetUtf8 = loadTarget.toUtf8();
    const char* cmd[] = {"loadfile", targetUtf8.constData(), "replace", nullptr};
    const std::uint64_t loadfileReplyId = m_nextSubAddReplyId++;
    m_pendingLoadfileRequests.insert(loadfileReplyId, generation);
    const int err = mpv_command_async(m_mpv, loadfileReplyId, cmd);
    if (err < 0) {
        m_pendingLoadfileRequests.remove(loadfileReplyId);
        const QString message =
            QStringLiteral("Failed to load media: %1").arg(QString::fromUtf8(mpv_error_string(err)));
        setLastError(message);
        if (generation > 0 && !m_bridge.isNull()) {
            dispatchString(m_bridge, message, [generation](const auto& session, rust::Str text) {
                session.player_report_error(generation, text);
            });
        }
        return;
    }

    m_hasMedia = true;
    m_eofReached = false;
    m_paused = m_pausedForMinimize;
    if (m_pausedForMinimize) {
        // A replacement may inherit pause=yes without a property change event.
        reportPauseToBridge(true);
    }
    const bool wasBuffering = m_buffering;
    m_buffering = false;
    if (wasBuffering && !m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_player_buffering(false); });
    }
    m_position = std::max(0.0, startOffsetSecs);
    m_duration = 0.0;
    emit mediaStateChanged();
    emit positionChanged();
    emit durationChanged();
    emit bufferStateChanged();
    emit playbackStateChanged();
    updatePlayingState();
#else
    Q_UNUSED(headers);
    Q_UNUSED(startOffsetSecs);
    Q_UNUSED(subtitles);
    Q_UNUSED(generation);
    qCWarning(lcMpv).noquote()
        << QStringLiteral("ignoring loadMedia without libmpv backend: %1").arg(sanitizeMediaTargetForLog(trimmed));
    setLastError(QStringLiteral("Video playback backend is not available on this platform yet."));
#endif
}

void MpvPlayerController::applyHttpHeaders(const QVector<PlayerHttpHeaderEntry>& headers) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (headers.isEmpty()) {
        mpv_node_list emptyList {};
        emptyList.num = 0;
        emptyList.values = nullptr;
        emptyList.keys = nullptr;
        mpv_node emptyNode {};
        emptyNode.format = MPV_FORMAT_NODE_ARRAY;
        emptyNode.u.list = &emptyList;
        const int err = mpv_set_property(m_mpv, "http-header-fields", MPV_FORMAT_NODE, &emptyNode);
        if (err < 0) {
            qCWarning(lcMpv) << "failed to clear http-header-fields:" << mpv_error_string(err);
        }
        return;
    }

    std::vector<QByteArray> encoded;
    encoded.reserve(static_cast<std::size_t>(headers.size()));
    for (const auto& header : headers) {
        encoded.push_back(QStringLiteral("%1: %2").arg(header.name, header.value).toUtf8());
    }
    std::vector<mpv_node> values(encoded.size());
    for (std::size_t i = 0; i < encoded.size(); ++i) {
        values[i].format = MPV_FORMAT_STRING;
        // mpv reads strings synchronously inside mpv_set_property without mutating them.
        values[i].u.string = const_cast<char*>(encoded[i].constData());
    }
    mpv_node_list list {};
    list.num = static_cast<int>(values.size());
    list.values = values.data();
    list.keys = nullptr;
    mpv_node arrayNode {};
    arrayNode.format = MPV_FORMAT_NODE_ARRAY;
    arrayNode.u.list = &list;
    const int err = mpv_set_property(m_mpv, "http-header-fields", MPV_FORMAT_NODE, &arrayNode);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set http-header-fields:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(headers);
#endif
}

void MpvPlayerController::applySubtitleStyle(const PlayerSubtitleStyleEntry& style) {
    const int previousPromptSeconds = nextEpisodePromptSeconds();
    m_subtitleStyle = style;
    m_hasSubtitleStyle = true;
    const double nextSeek = style.seekStepSeconds > 0.0F ? static_cast<double>(style.seekStepSeconds) : 10.0;
    const double nextShortSeek =
        style.shortSeekStepSeconds > 0.0F ? static_cast<double>(style.shortSeekStepSeconds) : 5.0;
    if (std::abs(m_seekStepSeconds - nextSeek) > 0.001 || std::abs(m_shortSeekStepSeconds - nextShortSeek) > 0.001 ||
        previousPromptSeconds != nextEpisodePromptSeconds()) {
        m_seekStepSeconds = nextSeek;
        m_shortSeekStepSeconds = nextShortSeek;
        emit preferencesChanged();
    }

#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (!style.audioLanguage.isEmpty()) {
        const QByteArray alang = style.audioLanguage.toUtf8();
        setPropertyStringOrWarn(m_mpv, "alang", alang.constData());
    }
    if (!style.language.isEmpty()) {
        const QByteArray slang = style.language.toUtf8();
        setPropertyStringOrWarn(m_mpv, "slang", slang.constData());
    }
    setPropertyStringOrWarn(m_mpv, "sub-auto", style.autoSelect ? "fuzzy" : "no");
    if (!style.font.isEmpty()) {
        const QByteArray font = style.font.toUtf8();
        setPropertyStringOrWarn(m_mpv, "sub-font", font.constData());
    }
    const double fontSize = std::clamp(55.0 * (static_cast<double>(style.sizePercent) / 100.0), 20.0, 120.0);
    setPropertyStringOrWarn(m_mpv, "sub-font-size", QByteArray::number(fontSize, 'f', 1).constData());
    setPropertyStringOrWarn(m_mpv, "sub-bold", style.bold ? "yes" : "no");
    const int subPos = std::clamp(100 - style.offsetPercent, 0, 100);
    setPropertyStringOrWarn(m_mpv, "sub-pos", QByteArray::number(subPos).constData());
    const QString assOverride = resolveEffectiveSubAssOverride();
    setPropertyStringOrWarn(m_mpv, "sub-ass-override", assOverride.toUtf8().constData());
    setPropertyStringChecked(
        m_mpv, "secondary-sub-scale",
        QByteArray::number(std::clamp(static_cast<double>(m_videoSettings.secondarySubScale), 0.5, 2.0), 'f', 2)
            .constData());
    setPropertyStringChecked(
        m_mpv, "secondary-sub-pos",
        QByteArray::number(std::clamp(static_cast<int>(m_videoSettings.secondarySubPos), 0, 100)).constData());
    setPropertyStringChecked(m_mpv, "sub-fix-timing", m_videoSettings.subFixTiming ? "yes" : "no");

    if (const QString color = toMpvColorHex(style.textColorHex); !color.isEmpty()) {
        setPropertyStringOrWarn(m_mpv, "sub-color", color.toUtf8().constData());
    }
    if (const QString bgColor = toMpvColorHex(style.backgroundColorHex); !bgColor.isEmpty()) {
        setPropertyStringOrWarn(m_mpv, "sub-back-color", bgColor.toUtf8().constData());
    }
    if (const QString outlineColor = toMpvColorHex(style.outlineColorHex); !outlineColor.isEmpty()) {
        setPropertyStringOrWarn(m_mpv, "sub-border-color", outlineColor.toUtf8().constData());
    }
#endif
}

int MpvPlayerController::nextEpisodePromptSeconds() const {
    return m_hasSubtitleStyle ? static_cast<int>(std::min(m_subtitleStyle.nextVideoPopupSeconds, 300U)) : 0;
}

void MpvPlayerController::rebuildSubtitleTrackList() {
    QList<int> nextSubIds = m_embeddedSubtitleIds;
    QStringList nextSubLabels = m_embeddedSubtitleLabels;

    for (qsizetype i = 0; i < m_addonSubtitles.size(); ++i) {
        const PlayerSubtitleEntry& sub = m_addonSubtitles[i];
        if (sub.url.isEmpty() || m_requestedAddonUrls.contains(sub.url)) {
            continue;
        }
        nextSubIds.append(-static_cast<int>(i + 1));
        nextSubLabels.append(formatAddonSubtitleLabel(sub));
    }

    if (m_subtitleTrackIds != nextSubIds || m_subtitleTrackLabels != nextSubLabels) {
        m_subtitleTrackIds = std::move(nextSubIds);
        m_subtitleTrackLabels = std::move(nextSubLabels);
        emit tracksChanged();
    }
}

QString MpvPlayerController::loadAddonSubtitle(const PlayerSubtitleEntry& sub, bool selectAsPrimary) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr || sub.url.isEmpty() || m_requestedAddonUrls.contains(sub.url)) {
        return {};
    }
    const QString serverUrl = m_bridge.isNull() ? QString() : m_bridge->serverUrl();
    const bool urlAllowed = sub.isLocal ? isAllowedVerifiedLocalUrl(sub.url) : isPublicHttpUrl(sub.url);
    if (!urlAllowed) {
        qCWarning(lcMpv).noquote() << QStringLiteral("refusing addon subtitle with disallowed URL: %1")
                                          .arg(sanitizeMediaTargetForLog(sub.url));
        return {};
    }
    QString playbackUrl = (!sub.isLocal && m_httpHeadersActive) ? proxiedSubtitleUrl(serverUrl, sub.url) : sub.url;
    if (playbackUrl.isEmpty()) {
        qCWarning(lcMpv).noquote() << QStringLiteral(
                                          "refusing addon subtitle without a valid streaming server proxy: %1")
                                          .arg(sanitizeMediaTargetForLog(sub.url));
        setStatusMessage(QStringLiteral("Could not load subtitle track."));
        return {};
    }
    const QByteArray urlUtf8 = playbackUrl.toUtf8();
    const QByteArray labelUtf8 = sub.label.toUtf8();
    const QByteArray langUtf8 = sub.lang.toUtf8();
    const char* flag = selectAsPrimary ? "select" : "auto";
    const char* cmd[] = {
        "sub-add", urlUtf8.constData(), flag, labelUtf8.constData(), langUtf8.constData(), nullptr,
    };
    const std::uint64_t replyId = m_nextSubAddReplyId++;
    const int err = mpv_command_async(m_mpv, replyId, cmd);
    if (err < 0) {
        qCWarning(lcMpv).noquote() << QStringLiteral("failed to attach subtitle %1: %2")
                                          .arg(sanitizeMediaTargetForLog(playbackUrl),
                                               QString::fromUtf8(mpv_error_string(err)));
        setStatusMessage(QStringLiteral("Could not load subtitle track."));
        return {};
    }
    m_requestedAddonUrls.insert(sub.url);
    m_pendingSubAddRequests.insert(replyId, sub.url);
    rebuildSubtitleTrackList();
    return playbackUrl;
#else
    Q_UNUSED(sub);
    Q_UNUSED(selectAsPrimary);
    return {};
#endif
}

void MpvPlayerController::maybeAutoLoadPreferredAddonSubtitle() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr || !m_fileLoaded || !m_hasSubtitleStyle || !m_subtitleStyle.autoSelect ||
        m_userChangedSubtitle || m_autoSelectedAddonSubtitle || m_activeSubtitleTrackId > 0) {
        return;
    }
    const QString preferredLang = m_subtitleStyle.language.trimmed();
    if (preferredLang.isEmpty()) {
        return;
    }
    const QString serverUrl = m_bridge.isNull() ? QString() : m_bridge->serverUrl();
    for (const auto& sub : m_addonSubtitles) {
        const bool urlAllowed = sub.isLocal ? isAllowedVerifiedLocalUrl(sub.url) : isPublicHttpUrl(sub.url);
        if (sub.url.isEmpty() || m_requestedAddonUrls.contains(sub.url) || !urlAllowed) {
            continue;
        }
        if (sub.lang.trimmed().compare(preferredLang, Qt::CaseInsensitive) == 0) {
            m_autoSelectedAddonSubtitle = true;
            m_autoSelectedAddonUrl = sub.url;
            loadAddonSubtitle(sub, true);
            if (!m_requestedAddonUrls.contains(sub.url)) {
                // Synchronous failure inside loadAddonSubtitle: allow a later
                // attempt instead of leaving auto-selection latched.
                m_autoSelectedAddonSubtitle = false;
                m_autoSelectedAddonUrl.clear();
            }
            break;
        }
    }
#endif
}

void MpvPlayerController::updateTrackList(const void* mpvNodePtr) {
#if STREMIO_HAS_LIBMPV
    const auto* root = static_cast<const mpv_node*>(mpvNodePtr);
    if (root == nullptr || root->format != MPV_FORMAT_NODE_ARRAY || root->u.list == nullptr) {
        return;
    }

    QList<int> nextAudioIds;
    QStringList nextAudioLabels;
    QList<int> nextSubIds;
    QStringList nextSubLabels;
    int pendingSecondaryResolvedId = -1;

    const mpv_node_list* array = root->u.list;
    for (int i = 0; i < array->num; ++i) {
        const mpv_node& entry = array->values[i];
        if (entry.format != MPV_FORMAT_NODE_MAP || entry.u.list == nullptr) {
            continue;
        }
        QString type;
        int id = -1;
        QString title;
        QString lang;
        QString codec;
        QString externalFilename;
        bool external = false;

        const mpv_node_list* map = entry.u.list;
        for (int j = 0; j < map->num; ++j) {
            const char* key = map->keys[j];
            const mpv_node& val = map->values[j];
            if (key == nullptr) {
                continue;
            }
            if (std::strcmp(key, "type") == 0 && val.format == MPV_FORMAT_STRING && val.u.string != nullptr) {
                type = QString::fromUtf8(val.u.string);
            } else if (std::strcmp(key, "id") == 0 && val.format == MPV_FORMAT_INT64) {
                id = static_cast<int>(val.u.int64);
            } else if (std::strcmp(key, "title") == 0 && val.format == MPV_FORMAT_STRING && val.u.string != nullptr) {
                title = QString::fromUtf8(val.u.string);
            } else if (std::strcmp(key, "lang") == 0 && val.format == MPV_FORMAT_STRING && val.u.string != nullptr) {
                lang = QString::fromUtf8(val.u.string);
            } else if (std::strcmp(key, "codec") == 0 && val.format == MPV_FORMAT_STRING && val.u.string != nullptr) {
                codec = QString::fromUtf8(val.u.string);
            } else if (std::strcmp(key, "external-filename") == 0 && val.format == MPV_FORMAT_STRING &&
                       val.u.string != nullptr) {
                externalFilename = QString::fromUtf8(val.u.string);
            } else if (std::strcmp(key, "external") == 0 && val.format == MPV_FORMAT_FLAG) {
                external = val.u.flag != 0;
            }
        }

        if (id < 0 || (type != QLatin1String("audio") && type != QLatin1String("sub"))) {
            continue;
        }

        QStringList parts;
        if (!title.trimmed().isEmpty()) {
            parts.append(title.trimmed());
        }
        if (!lang.trimmed().isEmpty() && !title.contains(lang, Qt::CaseInsensitive)) {
            parts.append(lang.trimmed().toUpper());
        }
        if (type == QLatin1String("audio") && !codec.trimmed().isEmpty()) {
            parts.append(codec.trimmed().toUpper());
        }
        if (external && type == QLatin1String("sub")) {
            parts.append(QStringLiteral("Addon"));
        }
        const QString label = parts.isEmpty() ? QStringLiteral("Track %1").arg(id) : parts.join(QStringLiteral(" • "));

        if (type == QLatin1String("audio")) {
            nextAudioIds.append(id);
            nextAudioLabels.append(label);
        } else {
            nextSubIds.append(id);
            nextSubLabels.append(label);
            if (!m_pendingSecondarySubtitleUrl.isEmpty() && externalFilename == m_pendingSecondarySubtitleUrl) {
                pendingSecondaryResolvedId = id;
            }
        }
    }

    bool audioChanged = false;
    if (m_audioTrackIds != nextAudioIds || m_audioTrackLabels != nextAudioLabels) {
        m_audioTrackIds = std::move(nextAudioIds);
        m_audioTrackLabels = std::move(nextAudioLabels);
        audioChanged = true;
    }
    m_embeddedSubtitleIds = std::move(nextSubIds);
    m_embeddedSubtitleLabels = std::move(nextSubLabels);
    rebuildSubtitleTrackList();
    if (audioChanged) {
        emit tracksChanged();
    }
    if (pendingSecondaryResolvedId > 0) {
        m_pendingSecondarySubtitleUrl.clear();
        m_pendingSecondarySubtitleAddonUrl.clear();
        selectSecondarySubtitleTrack(pendingSecondaryResolvedId);
    }
#else
    Q_UNUSED(mpvNodePtr);
#endif
}

void MpvPlayerController::updateAudioDeviceList(const void* mpvNodePtr) {
#if STREMIO_HAS_LIBMPV
    const auto* root = static_cast<const mpv_node*>(mpvNodePtr);
    if (root == nullptr || root->format != MPV_FORMAT_NODE_ARRAY || root->u.list == nullptr) {
        return;
    }

    QStringList nextIds;
    QStringList nextLabels;
    QSet<QString> seenIds;

    const mpv_node_list* array = root->u.list;
    for (int i = 0; i < array->num; ++i) {
        const mpv_node& entry = array->values[i];
        if (entry.format != MPV_FORMAT_NODE_MAP || entry.u.list == nullptr) {
            continue;
        }
        QString name;
        QString description;
        const mpv_node_list* map = entry.u.list;
        for (int j = 0; j < map->num; ++j) {
            const char* key = map->keys[j];
            const mpv_node& val = map->values[j];
            if (key == nullptr || val.format != MPV_FORMAT_STRING || val.u.string == nullptr) {
                continue;
            }
            if (std::strcmp(key, "name") == 0) {
                name = QString::fromUtf8(val.u.string).trimmed();
            } else if (std::strcmp(key, "description") == 0) {
                description = QString::fromUtf8(val.u.string);
            }
        }
        if (name.isEmpty() || seenIds.contains(name)) {
            continue;
        }
        seenIds.insert(name);
        nextIds.append(name);
        nextLabels.append(name == QLatin1String("auto") ? tr("Automatic") : sanitizeDeviceLabel(description, name));
    }

    if (!seenIds.contains(QStringLiteral("auto"))) {
        nextIds.prepend(QStringLiteral("auto"));
        nextLabels.prepend(tr("Automatic"));
    }

    const QString saved = m_videoSettings.audioDevice.trimmed().isEmpty() ? QStringLiteral("auto")
                                                                          : m_videoSettings.audioDevice.trimmed();
    const bool savedMissing = saved != QLatin1String("auto") && !seenIds.contains(saved);
    const QString nextEffective = savedMissing ? QStringLiteral("auto") : saved;

    const bool listChanged = (m_audioDeviceIds != nextIds || m_audioDeviceLabels != nextLabels);
    const bool effectiveChanged = (m_effectiveAudioDevice != nextEffective || m_audioDeviceMissing != savedMissing);

    m_audioDevicesEnumerated = true;
    m_audioDeviceIds = std::move(nextIds);
    m_audioDeviceLabels = std::move(nextLabels);
    m_effectiveAudioDevice = nextEffective;
    m_audioDeviceMissing = savedMissing;

    if (effectiveChanged && m_mpv != nullptr) {
        setPropertyStringOrWarn(m_mpv, "audio-device", m_effectiveAudioDevice.toUtf8().constData());
        if (m_audioDeviceMissing) {
            setStatusMessage(tr("Saved audio device unavailable; using automatic output."));
        }
    }
    if (listChanged || effectiveChanged) {
        emit audioDevicesChanged();
    }
#else
    Q_UNUSED(mpvNodePtr);
#endif
}

void MpvPlayerController::updateChapterList(const void* mpvNodePtr) {
#if STREMIO_HAS_LIBMPV
    const auto* root = static_cast<const mpv_node*>(mpvNodePtr);
    if (root == nullptr || root->format != MPV_FORMAT_NODE_ARRAY || root->u.list == nullptr) {
        return;
    }

    struct RawChapter {
        double time = 0.0;
        QString title;
    };

    std::vector<RawChapter> parsed;
    const mpv_node_list* array = root->u.list;
    parsed.reserve(static_cast<std::size_t>(std::max(0, array->num)));
    for (int i = 0; i < array->num; ++i) {
        const mpv_node& entry = array->values[i];
        if (entry.format != MPV_FORMAT_NODE_MAP || entry.u.list == nullptr) {
            continue;
        }
        bool hasValidTime = false;
        double time = 0.0;
        QString title;

        const mpv_node_list* map = entry.u.list;
        for (int j = 0; j < map->num; ++j) {
            const char* key = map->keys[j];
            const mpv_node& val = map->values[j];
            if (key == nullptr) {
                continue;
            }
            if (std::strcmp(key, "time") == 0) {
                if (val.format == MPV_FORMAT_DOUBLE && std::isfinite(val.u.double_) && val.u.double_ >= 0.0) {
                    time = val.u.double_;
                    hasValidTime = true;
                } else if (val.format == MPV_FORMAT_INT64 && val.u.int64 >= 0) {
                    time = static_cast<double>(val.u.int64);
                    hasValidTime = true;
                }
            } else if (std::strcmp(key, "title") == 0 && val.format == MPV_FORMAT_STRING && val.u.string != nullptr) {
                title = sanitizeChapterTitle(QString::fromUtf8(val.u.string));
            }
        }
        if (!hasValidTime) {
            continue;
        }
        parsed.push_back(RawChapter {.time = time, .title = std::move(title)});
    }

    std::stable_sort(parsed.begin(), parsed.end(),
                     [](const RawChapter& a, const RawChapter& b) { return a.time < b.time; });

    QList<double> nextTimes;
    QStringList nextTitles;
    nextTimes.reserve(static_cast<qsizetype>(parsed.size()));
    nextTitles.reserve(static_cast<qsizetype>(parsed.size()));
    for (const RawChapter& chapter : parsed) {
        if (!nextTimes.isEmpty() && std::abs(chapter.time - nextTimes.last()) < kChapterDedupEpsilonSecs) {
            if (nextTitles.last().isEmpty() && !chapter.title.isEmpty()) {
                nextTitles.last() = chapter.title;
            }
            continue;
        }
        nextTimes.append(chapter.time);
        nextTitles.append(chapter.title);
    }
    for (qsizetype i = 0; i < nextTitles.size(); ++i) {
        if (nextTitles[i].isEmpty()) {
            nextTitles[i] = tr("Chapter %1").arg(i + 1);
        }
    }

    if (m_chapterTimes != nextTimes || m_chapterTitles != nextTitles) {
        m_chapterTimes = std::move(nextTimes);
        m_chapterTitles = std::move(nextTitles);
        emit chaptersChanged();
    }
    syncCurrentChapterFromPosition();
#else
    Q_UNUSED(mpvNodePtr);
#endif
}

void MpvPlayerController::clearChapterState() {
    const bool hadChapters = !m_chapterTimes.isEmpty() || !m_chapterTitles.isEmpty();
    const bool hadIndex = m_currentChapterIndex != -1;
    m_chapterTimes.clear();
    m_chapterTitles.clear();
    m_currentChapterIndex = -1;
    if (hadChapters) {
        emit chaptersChanged();
    }
    if (hadIndex) {
        emit currentChapterChanged();
    }
}

void MpvPlayerController::clearSkipSegmentList() {
    const bool hadSegments = !m_skipSegmentStarts.isEmpty() || !m_skipSegmentEnds.isEmpty() ||
                             !m_skipSegmentKinds.isEmpty() || !m_skipSegmentLabels.isEmpty();
    m_skipSegmentKinds.clear();
    m_skipSegmentLabels.clear();
    m_skipSegmentStarts.clear();
    m_skipSegmentEnds.clear();
    if (hadSegments) {
        emit skipSegmentsChanged();
    }
}

int MpvPlayerController::chapterIndexAt(double seconds) const {
    if (m_chapterTimes.isEmpty() || !std::isfinite(seconds) || seconds < 0.0) {
        return -1;
    }
    int resolved = -1;
    for (qsizetype i = 0; i < m_chapterTimes.size(); ++i) {
        if (m_chapterTimes[i] <= seconds + kChapterDedupEpsilonSecs) {
            resolved = static_cast<int>(i);
        } else {
            break;
        }
    }
    return resolved;
}

void MpvPlayerController::syncCurrentChapterFromPosition() {
    const int nextIdx = chapterIndexAt(m_position);
    if (m_currentChapterIndex != nextIdx) {
        m_currentChapterIndex = nextIdx;
        emit currentChapterChanged();
    }
}

void MpvPlayerController::stop() {
    const bool hadBridgeStream =
        m_streamGeneration > 0 || (m_pendingMediaLoad.has_value() && m_pendingMediaLoad->generation > 0);
    cancelPendingMediaLoad();
    m_pausedForMinimize = false;
    m_streamGeneration = 0;
    m_activePlaylistEntryId = 0;
    m_startedPlaylistEntryId = 0;
    m_loadedPlaylistEntryId = 0;
    m_httpHeadersActive = false;
    m_pendingLoadfileRequests.clear();
    m_resumeRecoveryPending = false;

#if STREMIO_HAS_LIBMPV
    if (m_mpv != nullptr) {
        const char* cmd[] = {"stop", nullptr};
        mpv_command_async(m_mpv, 0, cmd);
    }
#endif
    if (hadBridgeStream && !m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.player_report_unload(); });
    }

    m_hasMedia = false;
    m_fileLoaded = false;
    m_eofReached = false;
    m_paused = false;
    m_requestedPause = false;
    const bool wasBuffering = m_buffering;
    m_buffering = false;
    if (wasBuffering && !m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_player_buffering(false); });
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_player_buffering(false); });
    }
    m_downloadId.clear();
    m_downloadStatus.clear();
    m_downloadProgress = 0.0;
    m_canDownloadCurrentStream = false;
    m_isLocalPlayback = false;
    emit downloadStateChanged();
    m_seeking = false;
    m_coreIdle = true;
    m_position = 0.0;
    m_duration = 0.0;
    m_bufferedPosition = 0.0;
    m_cacheBufferingPercent = 0;
    m_cacheSpeedBytesPerSec = 0.0;
    m_hasStreamStats = false;
    m_streamDownloadSpeed.clear();
    m_streamUploadSpeed.clear();
    m_streamPeerCount = 0;
    m_streamProgress = 0.0;
    m_mediaTitle.clear();
    m_openingTitle.clear();
    m_streamLabel.clear();
    m_activeHwdec.clear();
    m_skipSegmentVisible = false;
    m_skipSegmentLabel.clear();
    m_hasNextEpisode = false;
    m_nextEpisodeTitle.clear();
    m_sleepTimerLabel.clear();
    m_sleepTimerMode = 0;
    m_addonSubtitles.clear();
    m_requestedAddonUrls.clear();
    m_pendingSubAddRequests.clear();
    m_pendingSecondarySubtitleUrl.clear();
    m_pendingSecondarySubtitleAddonUrl.clear();
    m_userChangedSubtitle = false;
    m_autoSelectedAddonSubtitle = false;
    m_autoSelectedAddonUrl.clear();
    m_audioTrackIds.clear();
    m_audioTrackLabels.clear();
    m_embeddedSubtitleIds.clear();
    m_embeddedSubtitleLabels.clear();
    m_subtitleTrackIds.clear();
    m_subtitleTrackLabels.clear();
    m_activeAudioTrackId = -1;
    m_activeSubtitleTrackId = 0;
    m_activeSecondarySubtitleTrackId = 0;
    clearChapterState();
    clearSkipSegmentList();
    resetSessionVideoControls();
    emit mediaStateChanged();
    emit positionChanged();
    emit durationChanged();
    emit bufferStateChanged();
    emit streamStatsChanged();
    emit diagnosticsChanged();
    emit skipSegmentChanged();
    emit episodeStateChanged();
    emit sleepTimerChanged();
    emit tracksChanged();
    updatePlayingState();
}

void MpvPlayerController::togglePause() {
    if (m_eofReached) {
        seekAbsolute(0.0);
        setPaused(false);
        return;
    }
    setPaused(!m_paused);
}

void MpvPlayerController::setPaused(bool paused) {
    if (m_hasMedia && requestPause(paused)) {
        m_pausedForMinimize = false;
    }
}

bool MpvPlayerController::requestPause(bool paused) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return false;
    }
    int flag = paused ? 1 : 0;
    const int err = mpv_set_property_async(m_mpv, 0, "pause", MPV_FORMAT_FLAG, &flag);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set pause state:" << mpv_error_string(err);
        return false;
    }
    m_requestedPause = paused;
    return true;
#else
    Q_UNUSED(paused);
    return false;
#endif
}

bool MpvPlayerController::shouldPauseForMinimizedWindow() const {
    return m_pauseOnMinimize && m_window != nullptr && m_window->visibility() == QWindow::Minimized;
}

void MpvPlayerController::syncMinimizedPause() {
    if (m_shuttingDown || !m_hasMedia || m_eofReached) {
        return;
    }
    if (shouldPauseForMinimizedWindow()) {
        if (!m_paused && !m_requestedPause && !m_pausedForMinimize) {
            m_pausedForMinimize = requestPause(true);
        }
    } else if (m_pausedForMinimize && requestPause(false)) {
        m_pausedForMinimize = false;
    }
}

void MpvPlayerController::seekAbsolute(double seconds) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr || !m_hasMedia || !std::isfinite(seconds)) {
        return;
    }
    const double clamped = std::max(0.0, m_duration > 0.0 ? std::min(seconds, m_duration) : seconds);
    const QByteArray posStr = QByteArray::number(clamped, 'f', 3);
    const bool wasEof = m_eofReached;
    const char* cmd[] = {"seek", posStr.constData(), "absolute", nullptr};
    const int err = mpv_command_async(m_mpv, 0, cmd);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to seek:" << mpv_error_string(err);
        return;
    }
    if (std::abs(m_position - clamped) >= 0.05) {
        m_position = clamped;
        emit positionChanged();
        syncCurrentChapterFromPosition();
    }
    if (!m_seeking) {
        m_seeking = true;
        emit playbackStateChanged();
    }
    if (wasEof) {
        setPaused(false);
    }
    if (m_streamGeneration > 0 && !m_bridge.isNull()) {
        const std::uint64_t gen = m_streamGeneration;
        const double dur = m_duration;
        m_bridge->withActiveSession(
            [gen, clamped, dur](const auto& session) { session.player_report_seek(gen, clamped, dur); });
    }
#else
    Q_UNUSED(seconds);
#endif
}

void MpvPlayerController::seekRelative(double deltaSeconds) {
    if (!std::isfinite(deltaSeconds)) {
        return;
    }
    seekAbsolute(m_position + deltaSeconds);
}

void MpvPlayerController::setVolume(double percent) {
    if (!std::isfinite(percent)) {
        return;
    }
    const double upper = static_cast<double>(std::max(100, m_volumeMax));
    const double clamped = std::clamp(percent, 0.0, upper);
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    double val = clamped;
    const int err = mpv_set_property_async(m_mpv, 0, "volume", MPV_FORMAT_DOUBLE, &val);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set volume:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(clamped);
#endif
}

void MpvPlayerController::setAspectRatioOverride(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    QString normalized = QStringLiteral("auto");
    if (lowered == QLatin1String("16:9") || lowered == QLatin1String("21:9") || lowered == QLatin1String("4:3") ||
        lowered == QLatin1String("stretch")) {
        normalized = lowered;
    }
    if (m_aspectRatioOverride != normalized) {
        m_aspectRatioOverride = std::move(normalized);
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::setPanscan(double amount) {
    if (!std::isfinite(amount)) {
        return;
    }
    const double clamped = std::clamp(amount, 0.0, 1.0);
    if (std::abs(m_panscan - clamped) > 0.001) {
        m_panscan = clamped;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::setVideoRotation(int degrees) {
    int normalized = ((degrees % 360) + 360) % 360;
    if (normalized != 0 && normalized != 90 && normalized != 180 && normalized != 270) {
        normalized = 0;
    }
    if (m_videoRotation != normalized) {
        m_videoRotation = normalized;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::stepAudioDelay(double deltaSeconds) {
    if (!std::isfinite(deltaSeconds)) {
        return;
    }
    const double next = std::clamp(m_audioDelaySecs + deltaSeconds, -10.0, 10.0);
    if (std::abs(m_audioDelaySecs - next) > 0.001) {
        m_audioDelaySecs = next;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::resetAudioDelay() {
    if (std::abs(m_audioDelaySecs) > 0.001) {
        m_audioDelaySecs = 0.0;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::stepSubDelay(double deltaSeconds) {
    if (!std::isfinite(deltaSeconds)) {
        return;
    }
    const double next = std::clamp(m_subDelaySecs + deltaSeconds, -30.0, 30.0);
    if (std::abs(m_subDelaySecs - next) > 0.001) {
        m_subDelaySecs = next;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::resetSubDelay() {
    if (std::abs(m_subDelaySecs) > 0.001) {
        m_subDelaySecs = 0.0;
        applySessionVideoControls();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::setSessionDeinterlaceOverride(const QString& mode) {
    const QString lowered = mode.trimmed().toLower();
    QString normalized;
    if (lowered == QLatin1String("auto") || lowered == QLatin1String("yes") || lowered == QLatin1String("no")) {
        normalized = lowered;
    }
    if (m_sessionDeinterlaceOverride != normalized) {
        m_sessionDeinterlaceOverride = std::move(normalized);
        applyDeinterlace();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::setSessionDebandEnabled(bool enabled) {
    if (!m_hasSessionDebandOverride || m_sessionDebandOverride != enabled) {
        m_hasSessionDebandOverride = true;
        m_sessionDebandOverride = enabled;
        applyHdrAndDeband();
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::resetSessionVideoControls() {
    resetSessionVideoControlsState();
    applySessionVideoControls();
    applyDeinterlace();
    applyHdrAndDeband();
    applyAdvancedMpvOptions();
}

void MpvPlayerController::resetSessionVideoControlsState() {
    const bool changed = m_aspectRatioOverride != QLatin1String("auto") || std::abs(m_panscan) > 0.001 ||
                         m_videoRotation != 0 || std::abs(m_audioDelaySecs) > 0.001 ||
                         std::abs(m_subDelaySecs) > 0.001 || !m_sessionDeinterlaceOverride.isEmpty() ||
                         m_hasSessionDebandOverride;
    m_aspectRatioOverride = QStringLiteral("auto");
    m_panscan = 0.0;
    m_videoRotation = 0;
    m_audioDelaySecs = 0.0;
    m_subDelaySecs = 0.0;
    m_sessionDeinterlaceOverride.clear();
    m_hasSessionDebandOverride = false;
    m_sessionDebandOverride = false;
    if (changed) {
        emit sessionControlsChanged();
    }
}

void MpvPlayerController::toggleMute() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    int flag = m_muted ? 0 : 1;
    const int err = mpv_set_property_async(m_mpv, 0, "mute", MPV_FORMAT_FLAG, &flag);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to toggle mute:" << mpv_error_string(err);
    }
#endif
}

void MpvPlayerController::setPlaybackSpeed(double speed) {
    if (!std::isfinite(speed)) {
        return;
    }
    const double clamped = std::clamp(speed, 0.25, 4.0);
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    double val = clamped;
    const int err = mpv_set_property_async(m_mpv, 0, "speed", MPV_FORMAT_DOUBLE, &val);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to set playback speed:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(clamped);
#endif
}

void MpvPlayerController::selectAudioTrack(int trackId) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr || trackId <= 0) {
        return;
    }
    std::int64_t val = trackId;
    const int err = mpv_set_property_async(m_mpv, 0, "aid", MPV_FORMAT_INT64, &val);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to select audio track:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(trackId);
#endif
}

void MpvPlayerController::selectSubtitleTrack(int trackId) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    m_userChangedSubtitle = true;
    if (trackId == 0) {
        setPropertyStringOrWarn(m_mpv, "sid", "no");
        return;
    }
    if (trackId < 0) {
        const qsizetype idx = static_cast<qsizetype>(-trackId) - 1;
        if (idx >= 0 && idx < m_addonSubtitles.size()) {
            loadAddonSubtitle(m_addonSubtitles[idx], true);
        }
        return;
    }
    std::int64_t val = trackId;
    const int err = mpv_set_property_async(m_mpv, 0, "sid", MPV_FORMAT_INT64, &val);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to select subtitle track:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(trackId);
#endif
}

void MpvPlayerController::selectSecondarySubtitleTrack(int trackId) {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (trackId == 0) {
        m_pendingSecondarySubtitleUrl.clear();
        m_pendingSecondarySubtitleAddonUrl.clear();
        setPropertyStringOrWarn(m_mpv, "secondary-sid", "no");
        return;
    }
    if (trackId < 0) {
        const qsizetype idx = static_cast<qsizetype>(-trackId) - 1;
        if (idx >= 0 && idx < m_addonSubtitles.size()) {
            const PlayerSubtitleEntry& sub = m_addonSubtitles[idx];
            if (!m_requestedAddonUrls.contains(sub.url)) {
                const QString loadedUrl = loadAddonSubtitle(sub, false);
                if (!loadedUrl.isEmpty()) {
                    m_pendingSecondarySubtitleUrl = loadedUrl;
                    m_pendingSecondarySubtitleAddonUrl = sub.url;
                }
            }
        }
        return;
    }
    m_pendingSecondarySubtitleUrl.clear();
    m_pendingSecondarySubtitleAddonUrl.clear();
    std::int64_t val = trackId;
    const int err = mpv_set_property_async(m_mpv, 0, "secondary-sid", MPV_FORMAT_INT64, &val);
    if (err < 0) {
        qCWarning(lcMpv) << "failed to select secondary subtitle track:" << mpv_error_string(err);
    }
#else
    Q_UNUSED(trackId);
#endif
}

void MpvPlayerController::setSubtitleBottomMargin(int margin) {
    const int clamped = std::clamp(margin, 22, 160);
    if (m_subtitleBottomMargin == clamped) {
        return;
    }
    m_subtitleBottomMargin = clamped;
#if STREMIO_HAS_LIBMPV
    if (m_mpv != nullptr) {
        std::int64_t val = clamped;
        mpv_set_property_async(m_mpv, 0, "sub-margin-y", MPV_FORMAT_INT64, &val);
    }
#endif
    emit subtitleMarginChanged();
}

void MpvPlayerController::skipActiveSegment() {
    if (m_bridge.isNull()) {
        return;
    }
    double endSecs = -1.0;
    m_bridge->withActiveSession([&endSecs](const auto& session) { endSecs = session.player_skip_active_segment(); });
    if (endSecs >= 0.0) {
        seekAbsolute(endSecs);
    }
}

bool MpvPlayerController::previousChapter() {
    if (m_chapterTimes.isEmpty()) {
        return false;
    }
    const int cur = chapterIndexAt(m_position);
    int targetIdx = 0;
    if (cur <= 0) {
        targetIdx = 0;
    } else if (m_position - m_chapterTimes[cur] > kChapterRestartThresholdSecs) {
        targetIdx = cur;
    } else {
        targetIdx = cur - 1;
    }
    const double targetTime = m_chapterTimes[targetIdx];
    seekAbsolute(targetTime);
    if (m_currentChapterIndex != targetIdx) {
        m_currentChapterIndex = targetIdx;
        emit currentChapterChanged();
    }
    emit chapterNavigated(targetIdx, m_chapterTitles.value(targetIdx));
    return true;
}

bool MpvPlayerController::nextChapter() {
    if (m_chapterTimes.isEmpty()) {
        return false;
    }
    int targetIdx = -1;
    for (qsizetype i = 0; i < m_chapterTimes.size(); ++i) {
        if (m_chapterTimes[i] > m_position + kNextChapterEpsilonSecs) {
            targetIdx = static_cast<int>(i);
            break;
        }
    }
    if (targetIdx < 0) {
        return false;
    }
    const double targetTime = m_chapterTimes[targetIdx];
    seekAbsolute(targetTime);
    if (m_currentChapterIndex != targetIdx) {
        m_currentChapterIndex = targetIdx;
        emit currentChapterChanged();
    }
    emit chapterNavigated(targetIdx, m_chapterTitles.value(targetIdx));
    return true;
}

QString MpvPlayerController::chapterTitleAt(double seconds) const {
    const int idx = chapterIndexAt(seconds);
    if (idx < 0 || idx >= m_chapterTitles.size()) {
        return {};
    }
    return m_chapterTitles[idx];
}

QString MpvPlayerController::skipSegmentKindAt(double seconds) const {
    if (!std::isfinite(seconds) || seconds < 0.0) {
        return {};
    }
    for (qsizetype i = 0; i < m_skipSegmentStarts.size(); ++i) {
        if (seconds >= m_skipSegmentStarts[i] && seconds < m_skipSegmentEnds[i]) {
            return m_skipSegmentKinds.value(i);
        }
    }
    return {};
}

QString MpvPlayerController::skipSegmentLabelAt(double seconds) const {
    if (!std::isfinite(seconds) || seconds < 0.0) {
        return {};
    }
    for (qsizetype i = 0; i < m_skipSegmentStarts.size(); ++i) {
        if (seconds >= m_skipSegmentStarts[i] && seconds < m_skipSegmentEnds[i]) {
            return m_skipSegmentLabels.value(i);
        }
    }
    return {};
}

void MpvPlayerController::playNextEpisode() {
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.player_play_next_episode(); });
    }
}

void MpvPlayerController::setSleepMode(int modeValue) {
    m_sleepTimerMode = modeValue;
    emit sleepTimerChanged();
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([modeValue](const auto& session) { session.player_set_sleep_mode(modeValue); });
    }
}

void MpvPlayerController::captureFrame() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr || !m_hasMedia || m_bridge.isNull()) {
        return;
    }
    QString capturePath;
    QString errorMsg;
    const bool ok = m_bridge->withActiveSession([&capturePath, &errorMsg](const auto& session) {
        try {
            const rust::String path = session.player_prepare_capture_path();
            capturePath = QString::fromUtf8(path.data(), static_cast<qsizetype>(path.size()));
        } catch (const std::exception& ex) {
            errorMsg = QString::fromUtf8(ex.what());
        }
    });
    if (!ok || capturePath.isEmpty()) {
        setStatusMessage(errorMsg.isEmpty() ? QStringLiteral("Could not prepare frame capture path.") : errorMsg);
        return;
    }
    const QByteArray pathUtf8 = capturePath.toUtf8();
    const std::uint64_t replyId = m_nextSubAddReplyId++;
    m_pendingScreenshotRequests.insert(replyId);
    const char* cmd[] = {"screenshot-to-file", pathUtf8.constData(), "video", nullptr};
    const int err = mpv_command_async(m_mpv, replyId, cmd);
    if (err < 0) {
        m_pendingScreenshotRequests.remove(replyId);
        setStatusMessage(QStringLiteral("Frame capture failed: %1").arg(QString::fromUtf8(mpv_error_string(err))));
        return;
    }
#endif
}

void MpvPlayerController::switchRenderer(const QString& renderer) {
    const QString lowered = renderer.trimmed().toLower();
    if (lowered != QLatin1String("gpu-next") && lowered != QLatin1String("gpu")) {
        qCWarning(lcMpv) << "ignoring unknown renderer name:" << renderer;
        return;
    }
    m_videoSettings.videoRenderer = lowered;
    applyRendererPreferenceFromSettings(lowered);
    if (!m_bridge.isNull() && m_bridge->sessionReady()) {
        dispatchString(m_bridge, lowered,
                       [](const auto& session, rust::Str name) { session.settings_change_video_renderer(name); });
    }
}

void MpvPlayerController::applyRendererPreferenceFromSettings(const QString& renderer) {
    if (m_renderBackend == nullptr) {
        return;
    }
    const QString normalized = normalizeVideoRendererName(renderer);
    if (rendererName(m_renderBackend->diagnostics().requestedRenderer) != normalized) {
        m_hwdecContextId = 0;
    }
    if (normalized == QLatin1String("gpu-next")) {
        setFallbackWarning(QString());
        m_renderBackend->setRendererPreference(VideoRendererPreference::GpuNext);
    } else {
        setFallbackWarning(
            QStringLiteral("Legacy gpu renderer active (Dolby Vision Profile 5 tone-mapping is unavailable)."));
        m_renderBackend->setRendererPreference(VideoRendererPreference::Gpu);
    }
}

QString MpvPlayerController::diagnosticSummary() const {
    const VideoBackendDiagnostics backend =
        m_renderBackend != nullptr ? m_renderBackend->diagnostics() : VideoBackendDiagnostics {};
    const bool passthroughActive = !resolveEffectiveAudioSpdif().isEmpty();
    const bool useDisplayResample = !passthroughActive && m_videoSettings.displayResampleSync;
    const QString syncMode = useDisplayResample ? QStringLiteral("display-resample") : QStringLiteral("audio");
    QString effectiveInterp = QStringLiteral("off");
    if (useDisplayResample) {
        if (m_videoSettings.interpolationMode == QLatin1String("blend")) {
            effectiveInterp = QStringLiteral("blend");
        } else if (m_videoSettings.interpolationMode == QLatin1String("motion")) {
            effectiveInterp = m_motionFallbackActive ? QStringLiteral("blend") : QStringLiteral("motion");
        }
    }
    const QString platform = qGuiApp != nullptr ? qGuiApp->platformName() : QString();
    unsigned long apiVersion = 0UL;
#if STREMIO_HAS_LIBMPV
    apiVersion = mpv_client_api_version();
#endif
    const PlayerEngineDiagnosticsInfo info {
        .clientApiVersion = apiVersion,
        .activeHwdec = m_activeHwdec,
        .configuredHwdec = m_configuredHwdecChain,
        .videoSyncMode = syncMode,
        .effectiveInterpolationMode = effectiveInterp,
        .scalingProfile = m_videoSettings.scalingProfile,
        .toneMapping = m_videoSettings.toneMapping,
        .targetPeak = m_videoSettings.targetPeak,
        .effectiveDebandPreset = resolveEffectiveDebandPreset(),
        .deinterlaceMode = m_videoSettings.deinterlaceMode,
        .audioDeviceState =
            m_effectiveAudioDevice == QLatin1String("auto") ? QStringLiteral("auto") : QStringLiteral("custom"),
        .audioChannels = m_videoSettings.audioChannels,
        .audioLoudnessPreset = m_videoSettings.audioLoudnessPreset,
        .effectiveSubAssOverride = resolveEffectiveSubAssOverride(),
        .subHdrPeak = m_videoSettings.subHdrPeak,
        .cachePreset = m_videoSettings.cachePreset,
        .seekPrecision = m_videoSettings.seekPrecision,
        .screenshotFormat = m_videoSettings.screenshotFormat,
        .activeAdvancedOptionKeys = m_appliedAdvancedOptionKeys,
        .fallbackWarning = m_fallbackWarning,
        .lastError = m_lastError,
        .platformName = platform,
        .volumeMax = m_volumeMax,
        .activeCustomShaderCount = static_cast<int>(m_videoSettings.customShaderPaths.size()),
        .hardwareDecodingEnabled = m_hardwareDecodingEnabled,
        .passthroughOverridingSync = m_passthroughOverridingSync,
        .motionFallbackActive = m_motionFallbackActive,
        .dvP7ElFallback = m_videoSettings.dvP7ElFallback,
        .audioPassthroughActive = passthroughActive,
        .audioPitchCorrection = m_videoSettings.audioPitchCorrection,
        .subFixTiming = m_videoSettings.subFixTiming,
    };
    QString summary = buildRedactedPlayerDiagnostics(backend, info);
    summary += QStringLiteral("\ncache_pause_events: %1\nfiltered_hwdec_texture_warnings: %2")
                   .arg(m_cachePauseEvents)
                   .arg(m_filteredHwdecTextureWarnings);
    if (m_renderBackend != nullptr) {
        summary += QLatin1Char('\n') + m_renderBackend->renderCounters();
    }
#if STREMIO_HAS_LIBMPV
    if (m_mpv != nullptr) {
        // Only query fixed, non-sensitive properties when exporting a snapshot.
        const auto appendProperty = [this, &summary](const char* name) {
            char* value = mpv_get_property_string(m_mpv, name);
            summary +=
                QStringLiteral("\n%1: %2")
                    .arg(QString::fromLatin1(name), value != nullptr ? sanitizeMpvLogText(QString::fromUtf8(value))
                                                                     : QStringLiteral("unavailable"));
            mpv_free(value);
        };
        for (const char* name : {"mpv-version", "display-sync-active", "estimated-display-fps", "avsync",
                                 "frame-drop-count", "decoder-frame-drop-count", "vo-delayed-frame-count",
                                 "mistimed-frame-count", "vsync-jitter", "paused-for-cache"}) {
            appendProperty(name);
        }
    }
#endif
    return summary;
}

void MpvPlayerController::copyDiagnostics() {
    if (QClipboard* clipboard = QGuiApplication::clipboard(); clipboard != nullptr) {
        clipboard->setText(diagnosticSummary());
        setDiagnosticsExportStatus(QStringLiteral("Copied redacted player diagnostics to clipboard."));
    } else {
        setDiagnosticsExportStatus(QStringLiteral("Clipboard is unavailable."));
    }
}

void MpvPlayerController::exportDiagnostics() {
    if (m_bridge.isNull() || !m_bridge->sessionReady()) {
        setDiagnosticsExportStatus(QStringLiteral("Session is not ready to export diagnostics."));
        return;
    }
    const QString snapshot = diagnosticSummary();
    QString exportedPath;
    QString errorMsg;
    const bool ok = m_bridge->withActiveSession([&snapshot, &exportedPath, &errorMsg](const auto& session) {
        try {
            const std::string utf8 = snapshot.toStdString();
            const rust::String path = session.player_export_diagnostics(rust::Str(utf8.data(), utf8.size()));
            exportedPath = QString::fromUtf8(path.data(), static_cast<qsizetype>(path.size()));
        } catch (const std::exception& ex) {
            errorMsg = QString::fromUtf8(ex.what());
        }
    });
    if (!ok || exportedPath.isEmpty()) {
        setDiagnosticsExportStatus(errorMsg.isEmpty() ? QStringLiteral("Could not export diagnostics.") : errorMsg);
        return;
    }
    const QString fileName = QFileInfo(exportedPath).fileName();
    setDiagnosticsExportStatus(QStringLiteral("Saved %1 to logs folder.").arg(fileName));
}

void MpvPlayerController::clearError() {
    setLastError(QString());
}

void MpvPlayerController::clearStatusMessage() {
    setStatusMessage(QString());
}

void MpvPlayerController::clearDiagnosticsExportStatus() {
    setDiagnosticsExportStatus(QString());
}

bool MpvPlayerController::applyEffectiveHwdec() {
    const QString effective = effectiveHwdecChain(m_videoSettings.hwdecOverride, m_detectedHwdecChain,
                                                  m_softwareRenderer, m_hardwareDecodingEnabled);
    const bool changed = m_configuredHwdecChain != effective;
    m_configuredHwdecChain = effective;
#if STREMIO_HAS_LIBMPV
    if (m_mpv != nullptr && m_appliedHwdecChain != effective) {
        const QByteArray utf8 = effective.toUtf8();
        if (!setPropertyStringChecked(m_mpv, "hwdec", utf8.constData())) {
            qCWarning(lcMpv) << "failed to apply hardware decoder policy";
            return false;
        }
        m_appliedHwdecChain = effective;
        qCInfo(lcMpv).noquote() << QStringLiteral("applied hwdec policy: %1 (override=%2, sw_gl=%3, hw_setting=%4)")
                                       .arg(effective, m_videoSettings.hwdecOverride,
                                            m_softwareRenderer ? QStringLiteral("true") : QStringLiteral("false"),
                                            m_hardwareDecodingEnabled ? QStringLiteral("true")
                                                                      : QStringLiteral("false"));
    }
#endif
    if (changed) {
        emit diagnosticsChanged();
    }
    return true;
}

QString MpvPlayerController::resolveEffectiveSubAssOverride() const {
    QString mode = m_videoSettings.subAssOverride.trimmed().toLower();
    if (mode == QLatin1String("no") || mode == QLatin1String("scale") || mode == QLatin1String("force") ||
        mode == QLatin1String("strip")) {
        return mode;
    }
    return m_subtitleStyle.assStyling ? QStringLiteral("no") : QStringLiteral("scale");
}

QString MpvPlayerController::resolveEffectiveAudioSpdif() const {
    if (!m_videoSettings.audioPassthroughEnabled || m_videoSettings.audioPassthroughCodecs.isEmpty()) {
        return {};
    }
    QStringList valid;
    for (const QString& codec : m_videoSettings.audioPassthroughCodecs) {
        const QString lowered = codec.trimmed().toLower();
        if ((lowered == QLatin1String("ac3") || lowered == QLatin1String("eac3") || lowered == QLatin1String("dts") ||
             lowered == QLatin1String("dts-hd") || lowered == QLatin1String("truehd")) &&
            !valid.contains(lowered)) {
            valid.append(lowered);
        }
    }
    return valid.join(QLatin1Char(','));
}

QString MpvPlayerController::resolveEffectiveDebandPreset() const {
    QString raw = m_videoSettings.debandPreset.trimmed().toLower();
    if (m_videoSettings.scalingProfile == QLatin1String("battery") &&
        (raw == QLatin1String("medium") || raw == QLatin1String("high"))) {
        return QStringLiteral("low");
    }
    if (raw == QLatin1String("low") || raw == QLatin1String("medium") || raw == QLatin1String("high")) {
        return raw;
    }
    return QStringLiteral("off");
}

void MpvPlayerController::applyVideoEngineSettings(const VideoEngineSettingsState& state) {
    const bool rendererChanged =
        normalizeVideoRendererName(m_videoSettings.videoRenderer) != normalizeVideoRendererName(state.videoRenderer);
    m_videoSettings = state;
    const int nextVolMax = state.volumeMax == 100 ? 100 : (state.volumeMax == 200 ? 200 : 150);
    m_volumeMax = nextVolMax;
    if (rendererChanged || m_activeRenderer.isEmpty()) {
        applyRendererPreferenceFromSettings(state.videoRenderer);
    }
    applyEffectiveHwdec();
    restoreRemovedAdvancedMpvOptions();
    applyAudioSettings();
    applySyncAndInterpolation();
    applyHdrAndDeband();
    applyDeinterlace();
    applyScalingProfile();
    applyCacheAndSeekSettings();
    applyScreenshotFormat();
    applyCustomShaders();
    applyAdvancedMpvOptions();
    applyDv7Filter();
    if (m_hasSubtitleStyle) {
        applySubtitleStyle(m_subtitleStyle);
    }
    emit videoEngineStateChanged();
    emit diagnosticsChanged();
}

void MpvPlayerController::applyAudioSettings() {
    const QString spdif = resolveEffectiveAudioSpdif();
    const bool savedMissing = m_videoSettings.audioDevice != QLatin1String("auto") && m_audioDevicesEnumerated &&
                              !m_audioDeviceIds.contains(m_videoSettings.audioDevice);
    const QString nextEffectiveDevice =
        savedMissing || m_videoSettings.audioDevice.isEmpty() ? QStringLiteral("auto") : m_videoSettings.audioDevice;
    const bool deviceStateChanged =
        m_effectiveAudioDevice != nextEffectiveDevice || m_audioDeviceMissing != savedMissing;
    m_audioDeviceMissing = savedMissing;
    m_effectiveAudioDevice = nextEffectiveDevice;
    if (deviceStateChanged) {
        emit audioDevicesChanged();
    }

#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    setPropertyStringOrWarn(m_mpv, "audio-device", m_effectiveAudioDevice.toUtf8().constData());
    setPropertyStringOrWarn(m_mpv, "audio-spdif", spdif.toUtf8().constData());
    setPropertyStringOrWarn(m_mpv, "audio-channels", m_videoSettings.audioChannels.toUtf8().constData());
    setPropertyStringOrWarn(m_mpv, "audio-normalize-downmix", m_videoSettings.audioNormalizeDownmix ? "yes" : "no");
    setPropertyStringOrWarn(m_mpv, "volume-max", QByteArray::number(m_volumeMax).constData());
    setPropertyStringOrWarn(m_mpv, "audio-pitch-correction", m_videoSettings.audioPitchCorrection ? "yes" : "no");
    if (m_volume > static_cast<double>(m_volumeMax)) {
        setVolume(static_cast<double>(m_volumeMax));
    }

    const QString nextLoudness = m_videoSettings.audioLoudnessPreset.trimmed().toLower();
    const QString targetApplied = spdif.isEmpty() ? nextLoudness : QStringLiteral("off");
    if (targetApplied != m_appliedLoudnessPreset) {
        if (m_loudnessFilterApplied) {
            const char* removeCmd[] = {"af", "remove", "@stremio-norm", nullptr};
            mpv_command_async(m_mpv, 0, removeCmd);
            m_loudnessFilterApplied = false;
        }
        const char* filterSpec = nullptr;
        if (targetApplied == QLatin1String("night")) {
            filterSpec = "@stremio-norm:lavfi=[dynaudnorm=f=150:g=15]";
        } else if (targetApplied == QLatin1String("broadcast")) {
            filterSpec = "@stremio-norm:lavfi=[loudnorm=I=-16:TP=-1.5:LRA=11]";
        }
        if (filterSpec != nullptr) {
            const char* addCmd[] = {"af", "add", filterSpec, nullptr};
            if (mpv_command_async(m_mpv, 0, addCmd) >= 0) {
                m_loudnessFilterApplied = true;
            }
        }
        m_appliedLoudnessPreset = targetApplied;
    }
#endif
}

void MpvPlayerController::applySyncAndInterpolation() {
    const bool passthroughActive = !resolveEffectiveAudioSpdif().isEmpty();
    m_passthroughOverridingSync = passthroughActive;
    const bool useDisplayResample = !passthroughActive && m_videoSettings.displayResampleSync;
    const QString mode = m_videoSettings.interpolationMode.trimmed().toLower();
    const bool wantsMotion = useDisplayResample && mode == QLatin1String("motion");
    const bool wantsBlend = useDisplayResample && mode == QLatin1String("blend");
    const bool motionCanRun =
        m_motionSupportedOverrideForTest >= 0 ? (m_motionSupportedOverrideForTest != 0) : m_motionSupported;
    m_motionFallbackActive = wantsMotion && !motionCanRun;

#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    setPropertyStringOrWarn(m_mpv, "video-sync", useDisplayResample ? "display-resample" : "audio");
    syncDisplayFpsOverride();
    if (wantsBlend) {
        setPropertyStringOrWarn(m_mpv, "tscale", "oversample");
        setPropertyStringOrWarn(m_mpv, "interpolation", "yes");
    } else if (wantsMotion) {
        if (!motionCanRun || !setPropertyStringChecked(m_mpv, "interpolation", "motion")) {
            m_motionSupported = false;
            m_motionFallbackActive = true;
            setPropertyStringOrWarn(m_mpv, "tscale", "oversample");
            setPropertyStringOrWarn(m_mpv, "interpolation", "yes");
        } else {
            const float strength = std::clamp(m_videoSettings.motionStrength, -1.0F, 1.0F);
            setPropertyStringChecked(m_mpv, "motion-strength", QByteArray::number(strength, 'f', 2).constData());
        }
    } else {
        setPropertyStringOrWarn(m_mpv, "interpolation", "no");
    }
#endif
}

void MpvPlayerController::syncDisplayFpsOverride() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (!m_passthroughOverridingSync && m_videoSettings.displayResampleSync && m_displayRefreshRate > 1.0) {
        const QByteArray hzStr = QByteArray::number(m_displayRefreshRate, 'f', 3);
        setPropertyStringOrWarn(m_mpv, "display-fps-override", hzStr.constData());
    } else {
        setPropertyStringOrWarn(m_mpv, "display-fps-override", "0");
    }
#endif
}

void MpvPlayerController::applyHdrAndDeband() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    setPropertyStringOrWarn(m_mpv, "tone-mapping", m_videoSettings.toneMapping.toUtf8().constData());
    const char* targetPeakValue = "auto";
    if (m_videoSettings.targetPeak == QLatin1String("bright")) {
        targetPeakValue = "400";
    } else if (m_videoSettings.targetPeak == QLatin1String("standard")) {
        targetPeakValue = "203";
    } else if (m_videoSettings.targetPeak == QLatin1String("dark")) {
        targetPeakValue = "100";
    }
    setPropertyStringOrWarn(m_mpv, "target-peak", targetPeakValue);
    // Auto restores the upstream reference white for image subtitles.
    const QByteArray imageSubtitlePeak =
        m_videoSettings.subHdrPeak == QLatin1String("auto") ? QByteArray("1000") : m_videoSettings.subHdrPeak.toUtf8();
    setPropertyStringOrWarn(m_mpv, "image-subs-hdr-peak", imageSubtitlePeak.constData());

    QString effectiveDeband = resolveEffectiveDebandPreset();
    if (m_hasSessionDebandOverride) {
        effectiveDeband = m_sessionDebandOverride
                              ? (effectiveDeband == QLatin1String("off") ? QStringLiteral("low") : effectiveDeband)
                              : QStringLiteral("off");
    }
    if (effectiveDeband == QLatin1String("low")) {
        setPropertyStringOrWarn(m_mpv, "deband", "yes");
        setPropertyStringOrWarn(m_mpv, "deband-iterations", "1");
        setPropertyStringOrWarn(m_mpv, "deband-threshold", "35");
        setPropertyStringOrWarn(m_mpv, "deband-range", "16");
        setPropertyStringOrWarn(m_mpv, "deband-grain", "24");
    } else if (effectiveDeband == QLatin1String("medium")) {
        setPropertyStringOrWarn(m_mpv, "deband", "yes");
        setPropertyStringOrWarn(m_mpv, "deband-iterations", "2");
        setPropertyStringOrWarn(m_mpv, "deband-threshold", "48");
        setPropertyStringOrWarn(m_mpv, "deband-range", "16");
        setPropertyStringOrWarn(m_mpv, "deband-grain", "32");
    } else if (effectiveDeband == QLatin1String("high")) {
        setPropertyStringOrWarn(m_mpv, "deband", "yes");
        setPropertyStringOrWarn(m_mpv, "deband-iterations", "4");
        setPropertyStringOrWarn(m_mpv, "deband-threshold", "64");
        setPropertyStringOrWarn(m_mpv, "deband-range", "20");
        setPropertyStringOrWarn(m_mpv, "deband-grain", "48");
    } else {
        setPropertyStringOrWarn(m_mpv, "deband", "no");
    }
#endif
}

void MpvPlayerController::applyDeinterlace() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    const QString effective =
        m_sessionDeinterlaceOverride.isEmpty()
            ? (m_videoSettings.deinterlaceMode == QLatin1String("off") ? QStringLiteral("no") : QStringLiteral("auto"))
            : m_sessionDeinterlaceOverride;
    setPropertyStringOrWarn(m_mpv, "deinterlace", effective.toUtf8().constData());
#endif
}

void MpvPlayerController::applyScalingProfile() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    setPropertyStringOrWarn(m_mpv, "scale-antiring",
                            m_videoSettings.scalingProfile == QLatin1String("high-quality") ? "0.6" : "0");
    if (m_videoSettings.scalingProfile == QLatin1String("battery")) {
        // Lighter scaling while preserving dithering and HDR/DV tone-mapping.
        setPropertyStringOrWarn(m_mpv, "scale", "bilinear");
        setPropertyStringOrWarn(m_mpv, "dscale", "bilinear");
        setPropertyStringOrWarn(m_mpv, "cscale", "bilinear");
        setPropertyStringOrWarn(m_mpv, "correct-downscaling", "no");
        setPropertyStringOrWarn(m_mpv, "linear-downscaling", "no");
        setPropertyStringOrWarn(m_mpv, "sigmoid-upscaling", "no");
    } else if (m_videoSettings.scalingProfile == QLatin1String("high-quality")) {
        if (!setPropertyStringChecked(m_mpv, "scale", "ewa_lanczossharp")) {
            setPropertyStringOrWarn(m_mpv, "scale", "lanczos");
        }
        setPropertyStringOrWarn(m_mpv, "dscale", "mitchell");
        if (!setPropertyStringChecked(m_mpv, "cscale", "ewa_lanczossharp")) {
            setPropertyStringOrWarn(m_mpv, "cscale", "lanczos");
        }
        setPropertyStringOrWarn(m_mpv, "correct-downscaling", "yes");
        setPropertyStringOrWarn(m_mpv, "linear-downscaling", "yes");
        setPropertyStringOrWarn(m_mpv, "sigmoid-upscaling", "yes");
    } else {
        setPropertyStringOrWarn(m_mpv, "scale", "lanczos");
        setPropertyStringOrWarn(m_mpv, "dscale", "hermite");
        setPropertyStringOrWarn(m_mpv, "cscale", "lanczos");
        setPropertyStringOrWarn(m_mpv, "correct-downscaling", "yes");
        setPropertyStringOrWarn(m_mpv, "linear-downscaling", "yes");
        setPropertyStringOrWarn(m_mpv, "sigmoid-upscaling", "yes");
    }
#endif
}

void MpvPlayerController::applyCacheAndSeekSettings() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    const char* maxBytes = "134217728";
    const char* backBytes = "67108864";
    const char* hystBytes = "16777216";
    const char* readahead = "30";
    const char* refillSeconds = "5";
    if (m_videoSettings.cachePreset == QLatin1String("low")) {
        maxBytes = "33554432";
        backBytes = "16777216";
        hystBytes = "0";
        readahead = "5";
        refillSeconds = "0";
    } else if (m_videoSettings.cachePreset == QLatin1String("large")) {
        maxBytes = "536870912";
        backBytes = "157286400";
        hystBytes = "67108864";
        readahead = "120";
    }
    setPropertyStringOrWarn(m_mpv, "demuxer-max-bytes", maxBytes);
    setPropertyStringOrWarn(m_mpv, "demuxer-max-back-bytes", backBytes);
    setPropertyStringChecked(m_mpv, "demuxer-hysteresis-bytes", hystBytes);
    setPropertyStringOrWarn(m_mpv, "demuxer-hysteresis-secs", refillSeconds);
    setPropertyStringChecked(m_mpv, "demuxer-readahead-secs", readahead);
    setPropertyStringOrWarn(m_mpv, "hr-seek",
                            m_videoSettings.seekPrecision == QLatin1String("keyframe") ? "no" : "yes");
#endif
}

void MpvPlayerController::applyScreenshotFormat() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    const QString fmt = m_videoSettings.screenshotFormat.trimmed().toLower();
    const char* value = (fmt == QLatin1String("webp")) ? "webp" : ((fmt == QLatin1String("jxl")) ? "jxl" : "png");
    setPropertyStringOrWarn(m_mpv, "screenshot-format", value);
#endif
}

void MpvPlayerController::applyCustomShaders() {
    m_shaderNotice.clear();
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    QStringList existing;
    int missingCount = 0;
    for (const QString& rawPath : m_videoSettings.customShaderPaths) {
        const QString trimmed = rawPath.trimmed();
        if (trimmed.isEmpty()) {
            continue;
        }
        const QFileInfo info(trimmed);
        if (info.exists() && info.isFile()) {
            existing.append(QDir::toNativeSeparators(info.absoluteFilePath()));
        } else {
            ++missingCount;
        }
    }
    if (existing.isEmpty()) {
        setPropertyStringOrWarn(m_mpv, "glsl-shaders", "");
        if (missingCount > 0) {
            m_shaderNotice = tr("%1 configured shader file(s) could not be found.").arg(missingCount);
        }
        return;
    }
    const QChar sep =
#if defined(Q_OS_WIN)
        QLatin1Char(';');
#else
        QLatin1Char(':');
#endif
    const QByteArray joined = existing.join(sep).toUtf8();
    if (!setPropertyStringChecked(m_mpv, "glsl-shaders", joined.constData())) {
        qCWarning(lcMpv).noquote()
            << QStringLiteral("failed to apply custom glsl-shaders (count=%1)").arg(existing.size());
#if defined(Q_OS_WIN)
        m_shaderNotice =
            tr("Custom shaders could not be loaded (Direct3D 11 may hit constant-buffer limits on complex shaders).");
#else
        m_shaderNotice = tr("Custom shaders could not be loaded.");
#endif
    } else if (missingCount > 0) {
        m_shaderNotice = tr("%1 configured shader file(s) could not be found.").arg(missingCount);
    }
#if defined(Q_OS_WIN)
    if (m_shaderNotice.isEmpty() && !existing.isEmpty()) {
        m_shaderNotice = tr("Note: complex custom shaders may hit Direct3D 11 constant-buffer limits.");
    }
#endif
#endif
}

void MpvPlayerController::restoreRemovedAdvancedMpvOptions() {
    QSet<QString> nextKeys;
    for (const QString& entry : m_videoSettings.advancedMpvOptions) {
        const qsizetype eq = entry.indexOf(QLatin1Char('='));
        if (eq <= 0) {
            continue;
        }
        const QString key = entry.left(eq).trimmed().toLower();
        if (!isBlocklistedMpvOption(key)) {
            nextKeys.insert(key);
        }
    }

    // Restore underlying values for previously applied keys that are no longer
    // present in the new set before built-in settings reapply. Retain any key
    // whose cleanup fails so we retry on subsequent updates.
    QStringList retainedKeys;
    for (const QString& prevKey : std::as_const(m_appliedAdvancedOptionKeys)) {
        if (nextKeys.contains(prevKey)) {
            retainedKeys.append(prevKey);
            continue;
        }
        const auto origIt = m_advancedOptionOriginalValues.find(prevKey);
#if STREMIO_HAS_LIBMPV
        if (m_mpv != nullptr && origIt != m_advancedOptionOriginalValues.end()) {
            const QByteArray keyUtf8 = prevKey.toUtf8();
            const QByteArray valUtf8 = origIt.value().toUtf8();
            if (!setPropertyStringChecked(m_mpv, keyUtf8.constData(), valUtf8.constData())) {
                qCWarning(lcMpv).noquote() << QStringLiteral("failed to restore advanced mpv option: %1").arg(prevKey);
                retainedKeys.append(prevKey);
                continue;
            }
        }
#endif
        if (origIt != m_advancedOptionOriginalValues.end()) {
            m_advancedOptionOriginalValues.erase(origIt);
        }
    }
    m_appliedAdvancedOptionKeys = retainedKeys;
}

void MpvPlayerController::applyAdvancedMpvOptions() {
    restoreRemovedAdvancedMpvOptions();

    QStringList appliedKeys = m_appliedAdvancedOptionKeys;
#if STREMIO_HAS_LIBMPV
    bool filterChainReplaced = false;
#endif
    for (const QString& entry : m_videoSettings.advancedMpvOptions) {
        const qsizetype eq = entry.indexOf(QLatin1Char('='));
        if (eq <= 0) {
            continue;
        }
        const QString key = entry.left(eq).trimmed().toLower();
        const QString value = entry.mid(eq + 1).trimmed();
        // Defense-in-depth blocklist check immediately before libmpv receives any option.
        if (isBlocklistedMpvOption(key)) {
            qCWarning(lcMpv).noquote() << QStringLiteral("refusing blocklisted advanced mpv option: %1").arg(key);
            continue;
        }
#if STREMIO_HAS_LIBMPV
        if (m_mpv != nullptr) {
            const QByteArray keyUtf8 = key.toUtf8();
            if (!m_advancedOptionOriginalValues.contains(key)) {
                if (char* existing = mpv_get_property_string(m_mpv, keyUtf8.constData())) {
                    m_advancedOptionOriginalValues.insert(key, QString::fromUtf8(existing));
                    mpv_free(existing);
                }
            }
            if (!setPropertyStringChecked(m_mpv, keyUtf8.constData(), value.toUtf8().constData())) {
                qCWarning(lcMpv).noquote() << QStringLiteral("failed to apply advanced mpv option: %1").arg(key);
                continue;
            }
            filterChainReplaced = filterChainReplaced || key == QLatin1String("vf");
        }
#else
        Q_UNUSED(value);
#endif
        if (!appliedKeys.contains(key)) {
            appliedKeys.append(key);
        }
    }
    m_appliedAdvancedOptionKeys = appliedKeys;
#if STREMIO_HAS_LIBMPV
    if (filterChainReplaced) {
        m_dv7FilterApplied = false;
        applyDv7Filter();
    }
#endif
}

void MpvPlayerController::applySessionVideoControls() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (m_aspectRatioOverride == QLatin1String("stretch")) {
        setPropertyStringOrWarn(m_mpv, "keepaspect", "no");
        setPropertyStringOrWarn(m_mpv, "video-aspect-override", "no");
    } else if (m_aspectRatioOverride == QLatin1String("auto")) {
        setPropertyStringOrWarn(m_mpv, "keepaspect", "yes");
        setPropertyStringOrWarn(m_mpv, "video-aspect-override", "no");
    } else {
        setPropertyStringOrWarn(m_mpv, "keepaspect", "yes");
        setPropertyStringOrWarn(m_mpv, "video-aspect-override", m_aspectRatioOverride.toUtf8().constData());
    }
    setPropertyStringOrWarn(m_mpv, "panscan", QByteArray::number(m_panscan, 'f', 2).constData());
    setPropertyStringOrWarn(m_mpv, "video-rotate", QByteArray::number(m_videoRotation).constData());
    setPropertyStringOrWarn(m_mpv, "audio-delay", QByteArray::number(m_audioDelaySecs, 'f', 3).constData());
    setPropertyStringOrWarn(m_mpv, "sub-delay", QByteArray::number(m_subDelaySecs, 'f', 3).constData());
#endif
}

void MpvPlayerController::applyDv7Filter() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    if (m_videoSettings.dvP7ElFallback && !m_dv7FilterApplied) {
        const char* cmd[] = {"vf", "add", "@dv7el:format=enhancement-layer=no", nullptr};
        const int err = mpv_command_async(m_mpv, 0, cmd);
        if (err < 0) {
            qCWarning(lcMpv) << "failed to enable DV7 EL fallback filter:" << mpv_error_string(err);
        } else {
            m_dv7FilterApplied = true;
        }
    } else if (!m_videoSettings.dvP7ElFallback && m_dv7FilterApplied) {
        const char* cmd[] = {"vf", "remove", "@dv7el", nullptr};
        const int err = mpv_command_async(m_mpv, 0, cmd);
        if (err < 0) {
            qCWarning(lcMpv) << "failed to remove DV7 EL fallback filter:" << mpv_error_string(err);
        } else {
            m_dv7FilterApplied = false;
        }
    }
#endif
}

void MpvPlayerController::handleSettingsSynced(const SettingsSyncState& state) {
    m_pauseOnMinimize = state.pauseOnMinimize;
    syncMinimizedPause();
    if (m_hardwareDecodingEnabled != state.hardwareAcceleration) {
        m_hardwareDecodingEnabled = state.hardwareAcceleration;
        applyEffectiveHwdec();
    }
}

void MpvPlayerController::handleBackendContextInvalidated() {
    m_hwdecContextId = 0;
    if (m_shuttingDown || !m_active || !m_hasMedia) {
        return;
    }
    saveResumeRecoverySnapshot();
}

void MpvPlayerController::saveResumeRecoverySnapshot() {
    if (m_shuttingDown || !m_hasMedia || m_resumeRecoveryPending) {
        return;
    }
    m_resumeRecoveryPending = true;
    m_resumeRecoveryPosition = m_position;
    m_resumeRecoveryWasPaused = (m_paused || m_requestedPause) && !m_pausedForMinimize;
    qCInfo(lcMpv).noquote() << QStringLiteral("saved playback state for context recovery (pos=%1s, paused=%2)")
                                   .arg(m_resumeRecoveryPosition, 0, 'f', 1)
                                   .arg(m_resumeRecoveryWasPaused ? QStringLiteral("true") : QStringLiteral("false"));
}

void MpvPlayerController::tryRestoreAfterContextRecovery(VideoRendererActive activeRenderer) {
    if (!m_resumeRecoveryPending || activeRenderer == VideoRendererActive::None || m_shuttingDown) {
        return;
    }
    m_resumeRecoveryPending = false;
    if (!m_hasMedia || m_mpv == nullptr) {
        return;
    }
    if (m_resumeRecoveryPosition > 0.5) {
        seekAbsolute(m_resumeRecoveryPosition);
    }
    requestPause(m_resumeRecoveryWasPaused || m_pausedForMinimize);
    setStatusMessage(QStringLiteral("Recovered video output after display reset."));
}

void MpvPlayerController::setDiagnosticsExportStatus(const QString& status) {
    if (m_diagnosticsExportStatus != status) {
        m_diagnosticsExportStatus = status;
        emit diagnosticsExportStatusChanged();
    }
}

QString MpvPlayerController::downloadId() const {
    return m_downloadId;
}

QString MpvPlayerController::downloadStatus() const {
    return m_downloadStatus;
}

double MpvPlayerController::downloadProgress() const {
    return m_downloadProgress;
}

bool MpvPlayerController::canDownloadCurrentStream() const {
    return m_canDownloadCurrentStream;
}

bool MpvPlayerController::isLocalPlayback() const {
    return m_isLocalPlayback;
}

void MpvPlayerController::downloadCurrentStream() {
    if (m_bridge.isNull()) {
        return;
    }
    m_bridge->withActiveSession([](const auto& session) { session.downloads_add_current_player_stream(); });
}

void MpvPlayerController::handleSystemSuspending() {
    if (m_shuttingDown) {
        return;
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_system_sleep(); });
    }
    if (!m_active || !m_hasMedia) {
        return;
    }
    saveResumeRecoverySnapshot();
    if (!m_paused) {
        requestPause(true);
    }
}

void MpvPlayerController::handleSystemResuming() {
    if (m_shuttingDown) {
        return;
    }
    if (!m_bridge.isNull()) {
        m_bridge->withActiveSession([](const auto& session) { session.downloads_notify_system_wake(); });
    }
    if (!m_active || !m_hasMedia || m_renderBackend == nullptr) {
        return;
    }
    qCInfo(lcMpv) << "system resumed from sleep; recreating libmpv render context";
    m_hwdecContextId = 0;
    m_renderBackend->requestContextRecreate();
}

void MpvPlayerController::connectSleepMonitor() {
#if defined(Q_OS_LINUX) && defined(STREMIO_HAS_DBUS) && STREMIO_HAS_DBUS
    if (m_sleepMonitorConnected) {
        return;
    }
    m_sleepMonitorConnected = QDBusConnection::systemBus().connect(
        QStringLiteral("org.freedesktop.login1"), QStringLiteral("/org/freedesktop/login1"),
        QStringLiteral("org.freedesktop.login1.Manager"), QStringLiteral("PrepareForSleep"), this,
        SLOT(onPrepareForSleep(bool)));
#elif defined(Q_OS_WIN)
    if (m_sleepMonitorConnected || QGuiApplication::instance() == nullptr) {
        return;
    }
    m_windowsPowerFilter = std::make_unique<WindowsPowerEventFilter>([this]() { handleSystemSuspending(); },
                                                                     [this]() { handleSystemResuming(); });
    QGuiApplication::instance()->installNativeEventFilter(m_windowsPowerFilter.get());
    m_sleepMonitorConnected = true;
#endif
}

void MpvPlayerController::disconnectSleepMonitor() {
#if defined(Q_OS_LINUX) && defined(STREMIO_HAS_DBUS) && STREMIO_HAS_DBUS
    if (!m_sleepMonitorConnected) {
        return;
    }
    QDBusConnection::systemBus().disconnect(QStringLiteral("org.freedesktop.login1"),
                                            QStringLiteral("/org/freedesktop/login1"),
                                            QStringLiteral("org.freedesktop.login1.Manager"),
                                            QStringLiteral("PrepareForSleep"), this, SLOT(onPrepareForSleep(bool)));
    m_sleepMonitorConnected = false;
#elif defined(Q_OS_WIN)
    if (!m_sleepMonitorConnected) {
        return;
    }
    if (QGuiApplication::instance() != nullptr && m_windowsPowerFilter != nullptr) {
        QGuiApplication::instance()->removeNativeEventFilter(m_windowsPowerFilter.get());
    }
    m_windowsPowerFilter.reset();
    m_sleepMonitorConnected = false;
#endif
}

#if defined(Q_OS_LINUX) && defined(STREMIO_HAS_DBUS) && STREMIO_HAS_DBUS
void MpvPlayerController::onPrepareForSleep(bool goingToSleep) {
    if (m_shuttingDown) {
        return;
    }
    if (goingToSleep) {
        handleSystemSuspending();
    } else {
        handleSystemResuming();
    }
}
#endif

void MpvPlayerController::handleBackendDiagnosticsChanged() {
    if (m_shuttingDown || m_renderBackend == nullptr) {
        return;
    }
    const VideoBackendDiagnostics diag = m_renderBackend->diagnostics();
    m_activeRenderer = rendererName(diag.activeRenderer);
    m_softwareRenderer = diag.softwareRenderer;
    m_glRenderer = diag.glRenderer;
    m_targetWidth = diag.targetPixelSize.width();
    m_targetHeight = diag.targetPixelSize.height();
    m_targetBitDepth = diag.targetBitDepth;
    if (diag.contextCreationFailed) {
        failPendingMediaLoad(diag.fallbackReason);
    } else if (diag.contextId != 0 && diag.contextId != m_hwdecContextId) {
        // The queued signal carries no decoder policy. Read the policy and ID
        // together from the currently published context.
        m_hwdecContextId = diag.contextId;
        m_detectedHwdecChain = diag.hwdecChain;
        if (m_pendingMediaLoad.has_value()) {
            const auto load = std::move(*m_pendingMediaLoad);
            cancelPendingMediaLoad();
            loadResolvedMedia(load.url, load.httpHeaders, load.startOffsetSecs, load.subtitles, load.generation);
        } else if (applyEffectiveHwdec()) {
            tryRestoreAfterContextRecovery(diag.activeRenderer);
        }
    }
    emit diagnosticsChanged();
}

void MpvPlayerController::failMediaLoad(std::uint64_t generation, const QString& message) {
    setLastError(message);
    if (generation > 0 && !m_bridge.isNull()) {
        dispatchString(m_bridge, message, [generation](const auto& session, rust::Str text) {
            session.player_report_error(generation, text);
        });
    }
}

void MpvPlayerController::cancelPendingMediaLoad() {
    m_pendingMediaLoad.reset();
    m_rendererStartupTimer.stop();
}

void MpvPlayerController::failPendingMediaLoad(const QString& message) {
    if (m_pendingMediaLoad.has_value()) {
        const auto generation = m_pendingMediaLoad->generation;
        cancelPendingMediaLoad();
        failMediaLoad(generation, message);
    }
}

void MpvPlayerController::handlePlayerOpening(const PlayerOpeningEntry& data) {
    cancelPendingMediaLoad();
    clearError();
    clearStatusMessage();
    m_openingTitle = flattenLinesForTitle(data.title);
    m_streamLabel = firstNonEmptyLine(data.streamName);
    m_skipSegmentVisible = false;
    m_skipSegmentLabel.clear();
    clearChapterState();
    clearSkipSegmentList();
    resetSessionVideoControls();
    emit mediaStateChanged();
    emit skipSegmentChanged();
}

void MpvPlayerController::handlePlayerLoadMedia(const PlayerLoadMediaEntry& data) {
    const QString serverUrl = m_bridge.isNull() ? QString() : m_bridge->serverUrl();
    const bool urlAllowed =
        data.isLocal ? isAllowedVerifiedLocalUrl(data.url) : isAllowedPlaybackUrl(data.url, serverUrl);
    if (!urlAllowed) {
        cancelPendingMediaLoad();
        qCWarning(lcMpv).noquote()
            << QStringLiteral("refusing addon media with disallowed URL: %1").arg(sanitizeMediaTargetForLog(data.url));
        setLastError(QStringLiteral("This stream URL scheme is not allowed in the built-in player."));
        return;
    }
    if (!data.title.isEmpty()) {
        m_openingTitle = flattenLinesForTitle(data.title);
    }
    if (!data.streamLabel.isEmpty()) {
        m_streamLabel = firstNonEmptyLine(data.streamLabel);
    }
    emit mediaStateChanged();
    loadResolvedMedia(data.url, data.httpHeaders, data.startOffsetSecs, data.subtitles, data.generation);
}

void MpvPlayerController::handlePlayerSubtitlesUpdated(const QVector<PlayerSubtitleEntry>& subtitles) {
    if (m_pendingMediaLoad.has_value()) {
        m_pendingMediaLoad->subtitles = subtitles;
        return;
    }
    m_addonSubtitles = subtitles;
    rebuildSubtitleTrackList();
    maybeAutoLoadPreferredAddonSubtitle();
}

void MpvPlayerController::handlePlayerSubtitleStyleSynced(const PlayerSubtitleStyleEntry& data) {
    applySubtitleStyle(data);
    maybeAutoLoadPreferredAddonSubtitle();
}

void MpvPlayerController::handlePlayerEpisodeSummaryUpdated(const PlayerEpisodeSummaryEntry& data) {
    if (m_hasNextEpisode != data.hasNextEpisode || m_nextEpisodeTitle != data.nextEpisodeTitle) {
        m_hasNextEpisode = data.hasNextEpisode;
        m_nextEpisodeTitle = data.nextEpisodeTitle;
        emit episodeStateChanged();
    }
}

void MpvPlayerController::handlePlayerSkipSegment(bool visible, const QString& label) {
    if (m_skipSegmentVisible != visible || m_skipSegmentLabel != label) {
        m_skipSegmentVisible = visible;
        m_skipSegmentLabel = label;
        emit skipSegmentChanged();
    }
}

void MpvPlayerController::handlePlayerSkipSegmentsUpdated(const QVector<PlayerSkipSegmentEntry>& segments) {
    QStringList nextKinds;
    QStringList nextLabels;
    QList<double> nextStarts;
    QList<double> nextEnds;
    nextKinds.reserve(segments.size());
    nextLabels.reserve(segments.size());
    nextStarts.reserve(segments.size());
    nextEnds.reserve(segments.size());
    for (const auto& segment : segments) {
        if (!std::isfinite(segment.startSecs) || !std::isfinite(segment.endSecs)) {
            continue;
        }
        const double startSecs = std::max(0.0, segment.startSecs);
        const double endSecs = segment.endSecs;
        if (endSecs <= startSecs) {
            continue;
        }
        nextKinds.append(segment.kind);
        nextLabels.append(segment.label.simplified());
        nextStarts.append(startSecs);
        nextEnds.append(endSecs);
    }
    if (m_skipSegmentKinds != nextKinds || m_skipSegmentLabels != nextLabels || m_skipSegmentStarts != nextStarts ||
        m_skipSegmentEnds != nextEnds) {
        m_skipSegmentKinds = std::move(nextKinds);
        m_skipSegmentLabels = std::move(nextLabels);
        m_skipSegmentStarts = std::move(nextStarts);
        m_skipSegmentEnds = std::move(nextEnds);
        emit skipSegmentsChanged();
    }
}

void MpvPlayerController::handlePlayerSleepTimerLabel(const QString& label) {
    if (m_sleepTimerLabel != label) {
        m_sleepTimerLabel = label;
        if (label.isEmpty()) {
            m_sleepTimerMode = 0;
        }
        emit sleepTimerChanged();
    }
}

void MpvPlayerController::handlePlayerMediaCommand(const QString& command, double value) {
    if (command == QLatin1String("play")) {
        setPaused(false);
    } else if (command == QLatin1String("pause")) {
        setPaused(true);
    } else if (command == QLatin1String("toggle-pause")) {
        togglePause();
    } else if (command == QLatin1String("stop")) {
        emit closeRequested();
    } else if (command == QLatin1String("next")) {
        playNextEpisode();
    } else if (command == QLatin1String("seek-relative")) {
        seekRelative(value);
    } else if (command == QLatin1String("seek-absolute")) {
        seekAbsolute(value);
    }
}

void MpvPlayerController::handlePlayerError(const QString& message) {
    cancelPendingMediaLoad();
    setLastError(message);
}

void MpvPlayerController::handlePlayerCloseRequested(bool clearDetailsStreamView) {
    Q_UNUSED(clearDetailsStreamView);
    emit closeRequested();
}

void MpvPlayerController::handlePlayerEpisodeFallback(int episodeIdx, bool clearEpisodeSelector) {
    Q_UNUSED(episodeIdx);
    Q_UNUSED(clearEpisodeSelector);
    setStatusMessage(QStringLiteral("Choose a stream for the next episode."));
}

void MpvPlayerController::handleStreamingStatsUpdated(bool available, const QString& downloadSpeed,
                                                      const QString& uploadSpeed, int peerCount,
                                                      double streamProgress) {
    const double clampedProgress =
        available && std::isfinite(streamProgress) ? std::clamp(streamProgress, 0.0, 100.0) : 0.0;
    const int clampedPeers = available ? std::max(0, peerCount) : 0;
    const QString nextDownloadSpeed = available ? downloadSpeed : QString();
    const QString nextUploadSpeed = available ? uploadSpeed : QString();
    const bool changed = m_hasStreamStats != available || m_streamDownloadSpeed != nextDownloadSpeed ||
                         m_streamUploadSpeed != nextUploadSpeed || m_streamPeerCount != clampedPeers ||
                         std::abs(m_streamProgress - clampedProgress) >= 0.1;
    if (!changed) {
        return;
    }
    m_hasStreamStats = available;
    m_streamDownloadSpeed = nextDownloadSpeed;
    m_streamUploadSpeed = nextUploadSpeed;
    m_streamPeerCount = clampedPeers;
    m_streamProgress = clampedProgress;
    emit streamStatsChanged();
}

void MpvPlayerController::updatePlayingState() {
    const bool nextPlaying = m_hasMedia && !m_paused && !m_eofReached && !m_coreIdle;
    if (m_playing != nextPlaying) {
        m_playing = nextPlaying;
        emit playbackStateChanged();
    }
}

void MpvPlayerController::setLastError(const QString& error) {
    if (m_lastError != error) {
        m_lastError = error;
        emit errorChanged();
    }
}

void MpvPlayerController::setStatusMessage(const QString& message) {
    if (m_statusMessage != message) {
        m_statusMessage = message;
        emit statusMessageChanged();
    }
}

void MpvPlayerController::setFallbackWarning(const QString& warning) {
    if (m_fallbackWarning != warning) {
        m_fallbackWarning = warning;
        emit diagnosticsChanged();
    }
}

bool MpvPlayerController::isCurrentPlaylistEntryLoaded() const {
    return m_fileLoaded && m_activePlaylistEntryId > 0 && m_startedPlaylistEntryId == m_activePlaylistEntryId &&
           m_loadedPlaylistEntryId == m_activePlaylistEntryId;
}

void MpvPlayerController::reconcilePlaylistEntryLoaded() {
    if (m_activePlaylistEntryId <= 0 || m_startedPlaylistEntryId != m_activePlaylistEntryId ||
        m_loadedPlaylistEntryId != m_activePlaylistEntryId) {
        return;
    }
    if (!m_fileLoaded) {
        m_fileLoaded = true;
        maybeAutoLoadPreferredAddonSubtitle();
    }
}

void MpvPlayerController::reportPauseToBridge(bool paused) {
    if (m_streamGeneration > 0 && !m_bridge.isNull()) {
        const auto generation = m_streamGeneration;
        m_bridge->withActiveSession(
            [generation, paused](const auto& session) { session.player_report_paused(generation, paused); });
    }
}

void MpvPlayerController::reportPositionToBridge() {
    if (isCurrentPlaylistEntryLoaded() && m_streamGeneration > 0 && !m_bridge.isNull()) {
        const std::uint64_t gen = m_streamGeneration;
        const double pos = m_position;
        const double dur = m_duration;
        m_bridge->withActiveSession(
            [gen, pos, dur](const auto& session) { session.player_report_position(gen, pos, dur); });
    }
}

void MpvPlayerController::drainEvents() {
#if STREMIO_HAS_LIBMPV
    if (m_mpv == nullptr) {
        return;
    }
    while (m_mpv != nullptr) {
        const mpv_event* event = mpv_wait_event(m_mpv, 0.0);
        if (event == nullptr || event->event_id == MPV_EVENT_NONE) {
            break;
        }
        switch (event->event_id) {
            case MPV_EVENT_START_FILE: {
                const auto* startFile = static_cast<const mpv_event_start_file*>(event->data);
                if (startFile == nullptr || startFile->playlist_entry_id <= 0) {
                    break;
                }
                m_startedPlaylistEntryId = startFile->playlist_entry_id;
                m_loadedPlaylistEntryId = 0;
                m_fileLoaded = false;
                break;
            }
            case MPV_EVENT_FILE_LOADED:
                if (m_startedPlaylistEntryId <= 0) {
                    break;
                }
                m_loadedPlaylistEntryId = m_startedPlaylistEntryId;
                reconcilePlaylistEntryLoaded();
                break;
            case MPV_EVENT_PLAYBACK_RESTART:
                if (m_seeking) {
                    m_seeking = false;
                    emit playbackStateChanged();
                }
                break;
            case MPV_EVENT_COMMAND_REPLY: {
                const auto loadIt = m_pendingLoadfileRequests.find(event->reply_userdata);
                if (loadIt != m_pendingLoadfileRequests.end()) {
                    const std::uint64_t gen = loadIt.value();
                    m_pendingLoadfileRequests.erase(loadIt);
                    if (gen == m_streamGeneration) {
                        if (event->error < 0) {
                            const QString message = QStringLiteral("Failed to load media: %1")
                                                        .arg(QString::fromUtf8(mpv_error_string(event->error)));
                            setLastError(message);
                            if (gen > 0 && !m_bridge.isNull()) {
                                dispatchString(m_bridge, message, [gen](const auto& session, rust::Str text) {
                                    session.player_report_error(gen, text);
                                });
                            }
                        } else if (event->data != nullptr) {
                            const auto* cmdReply = static_cast<const mpv_event_command*>(event->data);
                            if (cmdReply->result.format == MPV_FORMAT_NODE_MAP && cmdReply->result.u.list != nullptr) {
                                const mpv_node_list* map = cmdReply->result.u.list;
                                for (int i = 0; i < map->num; ++i) {
                                    if (map->keys[i] != nullptr &&
                                        std::strcmp(map->keys[i], "playlist_entry_id") == 0 &&
                                        map->values[i].format == MPV_FORMAT_INT64) {
                                        m_activePlaylistEntryId = map->values[i].u.int64;
                                        reconcilePlaylistEntryLoaded();
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
                if (m_pendingScreenshotRequests.remove(event->reply_userdata)) {
                    if (event->error < 0) {
                        setStatusMessage(QStringLiteral("Frame capture failed: %1")
                                             .arg(QString::fromUtf8(mpv_error_string(event->error))));
                    } else {
                        setStatusMessage(QStringLiteral("Saved screenshot to Captures."));
                    }
                    break;
                }
                const auto it = m_pendingSubAddRequests.find(event->reply_userdata);
                if (it != m_pendingSubAddRequests.end()) {
                    const QString subUrl = std::move(it.value());
                    m_pendingSubAddRequests.erase(it);
                    const bool wasAutoSelected = m_autoSelectedAddonUrl == subUrl;
                    if (wasAutoSelected) {
                        m_autoSelectedAddonUrl.clear();
                        if (event->error < 0) {
                            m_autoSelectedAddonSubtitle = false;
                        }
                    }
                    if (event->error < 0) {
                        m_requestedAddonUrls.remove(subUrl);
                        if (m_pendingSecondarySubtitleAddonUrl == subUrl || m_pendingSecondarySubtitleUrl == subUrl) {
                            m_pendingSecondarySubtitleUrl.clear();
                            m_pendingSecondarySubtitleAddonUrl.clear();
                        }
                        rebuildSubtitleTrackList();
                        setStatusMessage(QStringLiteral("Could not load subtitle track."));
                    }
                }
                break;
            }
            case MPV_EVENT_PROPERTY_CHANGE: {
                auto* prop = static_cast<mpv_event_property*>(event->data);
                if (prop == nullptr) {
                    break;
                }
                switch (event->reply_userdata) {
                    case kPropPause:
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            const bool nextPaused = *static_cast<int*>(prop->data) != 0;
                            if (m_paused != nextPaused) {
                                m_paused = nextPaused;
                                emit playbackStateChanged();
                                updatePlayingState();
                            }
                            reportPauseToBridge(nextPaused);
                        }
                        break;
                    case kPropTimePos:
                        if (!isCurrentPlaylistEntryLoaded()) {
                            break;
                        }
                        if (prop->format == MPV_FORMAT_DOUBLE && prop->data != nullptr) {
                            const double nextPos = *static_cast<double*>(prop->data);
                            // Ignore transient 0s reports while a resume/initial seek is still landing.
                            if (m_seeking && nextPos < 0.5 && m_position > 1.0) {
                                break;
                            }
                            if (std::isfinite(nextPos) && std::abs(m_position - nextPos) >= 0.05) {
                                m_position = nextPos;
                                emit positionChanged();
                                syncCurrentChapterFromPosition();
                                reportPositionToBridge();
                            }
                        }
                        break;
                    case kPropDuration:
                        if (prop->format == MPV_FORMAT_DOUBLE && prop->data != nullptr) {
                            const double nextDur = *static_cast<double*>(prop->data);
                            if (std::isfinite(nextDur) && std::abs(m_duration - nextDur) >= 0.05) {
                                m_duration = nextDur;
                                emit durationChanged();
                            }
                        }
                        break;
                    case kPropEofReached:
                        if (!isCurrentPlaylistEntryLoaded()) {
                            break;
                        }
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            const bool nextEof = *static_cast<int*>(prop->data) != 0;
                            if (m_eofReached != nextEof) {
                                const bool enteredEof = !m_eofReached && nextEof;
                                m_eofReached = nextEof;
                                emit playbackStateChanged();
                                updatePlayingState();
                                if (enteredEof && isCurrentPlaylistEntryLoaded() && m_streamGeneration > 0 &&
                                    !m_bridge.isNull()) {
                                    const std::uint64_t gen = m_streamGeneration;
                                    m_bridge->withActiveSession(
                                        [gen](const auto& session) { session.player_report_ended(gen); });
                                }
                            }
                        }
                        break;
                    case kPropCoreIdle:
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            m_coreIdle = *static_cast<int*>(prop->data) != 0;
                            updatePlayingState();
                        }
                        break;
                    case kPropPausedForCache:
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            const bool nextBuffering = *static_cast<int*>(prop->data) != 0;
                            if (m_buffering != nextBuffering) {
                                m_buffering = nextBuffering;
                                if (nextBuffering && m_hasMedia) {
                                    ++m_cachePauseEvents;
                                }
                                if (!m_bridge.isNull()) {
                                    m_bridge->withActiveSession([nextBuffering](const auto& session) {
                                        session.downloads_notify_player_buffering(nextBuffering);
                                    });
                                }
                                emit playbackStateChanged();
                            }
                        }
                        break;
                    case kPropDemuxerCacheTime:
                        if (prop->format == MPV_FORMAT_DOUBLE && prop->data != nullptr) {
                            const double nextBuf = *static_cast<double*>(prop->data);
                            if (std::isfinite(nextBuf) && nextBuf >= 0.0 &&
                                std::abs(m_bufferedPosition - nextBuf) >= 0.25) {
                                m_bufferedPosition = nextBuf;
                                emit bufferStateChanged();
                            }
                        }
                        break;
                    case kPropCacheBufferingState:
                        if (prop->format == MPV_FORMAT_INT64 && prop->data != nullptr) {
                            const int nextPct =
                                std::clamp(static_cast<int>(*static_cast<std::int64_t*>(prop->data)), 0, 100);
                            if (m_cacheBufferingPercent != nextPct) {
                                m_cacheBufferingPercent = nextPct;
                                emit bufferStateChanged();
                            }
                        }
                        break;
                    case kPropCacheSpeed:
                        if (prop->format == MPV_FORMAT_INT64 && prop->data != nullptr) {
                            const double nextSpeed =
                                std::max(0.0, static_cast<double>(*static_cast<std::int64_t*>(prop->data)));
                            if (std::abs(m_cacheSpeedBytesPerSec - nextSpeed) >= 1024.0 ||
                                (nextSpeed == 0.0 && m_cacheSpeedBytesPerSec != 0.0)) {
                                m_cacheSpeedBytesPerSec = nextSpeed;
                                emit bufferStateChanged();
                            }
                        }
                        break;
                    case kPropSeeking:
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            const bool nextSeeking = *static_cast<int*>(prop->data) != 0;
                            if (m_seeking != nextSeeking) {
                                m_seeking = nextSeeking;
                                emit playbackStateChanged();
                            }
                        }
                        break;
                    case kPropVolume:
                        if (prop->format == MPV_FORMAT_DOUBLE && prop->data != nullptr) {
                            const double nextVol = *static_cast<double*>(prop->data);
                            if (std::isfinite(nextVol) && std::abs(m_volume - nextVol) >= 0.5) {
                                m_volume = nextVol;
                                emit audioStateChanged();
                            }
                        }
                        break;
                    case kPropMute:
                        if (prop->format == MPV_FORMAT_FLAG && prop->data != nullptr) {
                            const bool nextMuted = *static_cast<int*>(prop->data) != 0;
                            if (m_muted != nextMuted) {
                                m_muted = nextMuted;
                                emit audioStateChanged();
                            }
                        }
                        break;
                    case kPropSpeed:
                        if (prop->format == MPV_FORMAT_DOUBLE && prop->data != nullptr) {
                            const double nextSpeed = *static_cast<double*>(prop->data);
                            if (std::isfinite(nextSpeed) && std::abs(m_playbackSpeed - nextSpeed) >= 0.01) {
                                m_playbackSpeed = nextSpeed;
                                emit playbackStateChanged();
                            }
                        }
                        break;
                    case kPropAid:
                        if (prop->format == MPV_FORMAT_INT64 && prop->data != nullptr) {
                            const int nextAid = static_cast<int>(*static_cast<std::int64_t*>(prop->data));
                            if (m_activeAudioTrackId != nextAid) {
                                m_activeAudioTrackId = nextAid;
                                emit tracksChanged();
                            }
                        }
                        break;
                    case kPropSid: {
                        const int nextSid = (prop->format == MPV_FORMAT_INT64 && prop->data != nullptr)
                                                ? static_cast<int>(*static_cast<std::int64_t*>(prop->data))
                                                : 0;
                        if (m_activeSubtitleTrackId != nextSid) {
                            m_activeSubtitleTrackId = nextSid;
                            emit tracksChanged();
                        }
                        break;
                    }
                    case kPropSecondarySid: {
                        const int nextSecSid = (prop->format == MPV_FORMAT_INT64 && prop->data != nullptr)
                                                   ? static_cast<int>(*static_cast<std::int64_t*>(prop->data))
                                                   : 0;
                        if (m_activeSecondarySubtitleTrackId != nextSecSid) {
                            m_activeSecondarySubtitleTrackId = nextSecSid;
                            emit tracksChanged();
                        }
                        break;
                    }
                    case kPropTrackList:
                        if (prop->format == MPV_FORMAT_NODE && prop->data != nullptr) {
                            updateTrackList(prop->data);
                        }
                        break;
                    case kPropChapterList:
                        if (prop->format == MPV_FORMAT_NODE && prop->data != nullptr) {
                            updateChapterList(prop->data);
                        }
                        break;
                    case kPropChapter:
                        syncCurrentChapterFromPosition();
                        break;
                    case kPropAudioDeviceList:
                        if (prop->format == MPV_FORMAT_NODE && prop->data != nullptr) {
                            updateAudioDeviceList(prop->data);
                        }
                        break;
                    case kPropHwdecCurrent: {
                        const QString nextHwdec = (prop->format == MPV_FORMAT_STRING && prop->data != nullptr &&
                                                   *static_cast<char**>(prop->data) != nullptr)
                                                      ? QString::fromUtf8(*static_cast<char**>(prop->data))
                                                      : QString();
                        if (m_activeHwdec != nextHwdec) {
                            m_activeHwdec = nextHwdec;
                            emit diagnosticsChanged();
                        }
                        break;
                    }
                    case kPropMediaTitle: {
                        const QString nextTitle = (prop->format == MPV_FORMAT_STRING && prop->data != nullptr &&
                                                   *static_cast<char**>(prop->data) != nullptr)
                                                      ? QString::fromUtf8(*static_cast<char**>(prop->data))
                                                      : QString();
                        if (m_mediaTitle != nextTitle) {
                            m_mediaTitle = nextTitle;
                            emit mediaStateChanged();
                        }
                        break;
                    }
                    default:
                        break;
                }
                break;
            }
            case MPV_EVENT_END_FILE: {
                auto* endFile = static_cast<mpv_event_end_file*>(event->data);
                if (endFile == nullptr) {
                    break;
                }
                if (endFile->reason == MPV_END_FILE_REASON_REDIRECT) {
                    if (m_activePlaylistEntryId > 0 && endFile->playlist_entry_id == m_activePlaylistEntryId &&
                        endFile->playlist_insert_num_entries > 0) {
                        m_activePlaylistEntryId = endFile->playlist_insert_id;
                        m_startedPlaylistEntryId = 0;
                        m_loadedPlaylistEntryId = 0;
                        m_fileLoaded = false;
                    }
                    break;
                }
                if (m_activePlaylistEntryId <= 0 || endFile->playlist_entry_id != m_activePlaylistEntryId) {
                    break;
                }
                if (endFile->reason == MPV_END_FILE_REASON_ERROR) {
                    const QString message =
                        QStringLiteral("Playback error: %1").arg(QString::fromUtf8(mpv_error_string(endFile->error)));
                    setLastError(message);
                    if (m_streamGeneration > 0 && !m_bridge.isNull()) {
                        const std::uint64_t gen = m_streamGeneration;
                        dispatchString(m_bridge, message, [gen](const auto& session, rust::Str text) {
                            session.player_report_error(gen, text);
                        });
                    }
                }
                m_fileLoaded = false;
                m_startedPlaylistEntryId = 0;
                m_loadedPlaylistEntryId = 0;
                break;
            }
            case MPV_EVENT_LOG_MESSAGE: {
                auto* msg = static_cast<mpv_event_log_message*>(event->data);
                if (msg == nullptr || msg->text == nullptr || msg->prefix == nullptr) {
                    break;
                }
                const QString prefix = QString::fromUtf8(msg->prefix);
                const QString text = sanitizeMpvLogText(QString::fromUtf8(msg->text));
                if (isBenignNvidiaTextureLog(prefix, text)) {
                    ++m_filteredHwdecTextureWarnings;
                    break;
                }
                if (text.isEmpty()) {
                    break;
                }
                if (msg->log_level <= MPV_LOG_LEVEL_ERROR) {
                    qCWarning(lcMpv).noquote() << QStringLiteral("[%1] %2").arg(prefix, text);
                } else {
                    qCInfo(lcMpv).noquote() << QStringLiteral("[%1] %2").arg(prefix, text);
                }
                break;
            }
            default:
                break;
        }
    }
#endif
}

} // namespace stremio::qt
