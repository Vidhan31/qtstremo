#pragma once

#include <QObject>
#include <QSize>
#include <QString>
#include <QStringList>

#include <memory>

class QQuickWindow;
struct mpv_handle;

namespace stremio::qt {

enum class VideoRendererPreference {
    GpuNext,
    Gpu,
};

enum class VideoRendererActive {
    None,
    GpuNext,
    Gpu,
};

struct VideoBackendDiagnostics {
    VideoRendererPreference requestedRenderer = VideoRendererPreference::GpuNext;
    VideoRendererActive activeRenderer = VideoRendererActive::None;
    QString fallbackReason;
    QString graphicsApi;
    QString glVendor;
    QString glRenderer;
    QString glVersion;
    bool softwareRenderer = false;
    bool isOpenGles = false;
    int glMajor = 0;
    int glMinor = 0;
    QSize targetPixelSize;
    int targetBitDepth = 0;
    QString hwdecChain;
    double displayRefreshRate = 0.0;
};

struct GlCapabilityInfo {
    bool isOpenGles = false;
    int majorVersion = 0;
    int minorVersion = 0;
    QString vendor;
    QString renderer;
    QString version;
};

// Pure helpers shared between MpvGlRenderBackend, MpvD3D11RenderBackend,
// MpvPlayerController, and headless unit tests. Keeping these free of GPU or
// libmpv handles lets tests exercise vendor detection, fallback chains,
// capability gating, and redaction without a live GPU context.
inline bool isSoftwareOrTranslationRenderer(const QString& vendor, const QString& renderer) {
    const QString combined = (vendor + QLatin1Char(' ') + renderer).toLower();
    return combined.contains(QLatin1String("llvmpipe")) || combined.contains(QLatin1String("softpipe")) ||
           combined.contains(QLatin1String("zink")) || combined.contains(QLatin1String("swrast")) ||
           combined.contains(QLatin1String("microsoft basic render driver")) ||
           combined.contains(QLatin1String("microsoft basic display adapter")) ||
           combined.contains(QLatin1String("d3d11 warp"));
}

inline bool supportsGpuNextOpenGl(const GlCapabilityInfo& info) {
    if (info.isOpenGles) {
        return info.majorVersion >= 3;
    }
    return info.majorVersion > 3 || (info.majorVersion == 3 && info.minorVersion >= 2);
}

inline QString recommendedLinuxHwdecChain(const QString& vendor, const QString& renderer) {
    if (isSoftwareOrTranslationRenderer(vendor, renderer)) {
        return QStringLiteral("no");
    }
    const QString combined = (vendor + QLatin1Char(' ') + renderer).toLower();
    if (combined.contains(QLatin1String("nvidia"))) {
        return QStringLiteral("nvdec,nvdec-copy");
    }
    if (combined.contains(QLatin1String("intel")) || combined.contains(QLatin1String("amd")) ||
        combined.contains(QLatin1String("ati")) || combined.contains(QLatin1String("radeon")) ||
        combined.contains(QLatin1String("radv")) || combined.contains(QLatin1String("iris")) ||
        combined.contains(QLatin1String("mesa"))) {
        return QStringLiteral("vaapi,vaapi-copy");
    }
    return QStringLiteral("auto-safe");
}

inline QString recommendedWindowsHwdecChain(const QString& vendor, const QString& renderer,
                                            bool softwareAdapter = false) {
    if (softwareAdapter || isSoftwareOrTranslationRenderer(vendor, renderer)) {
        return QStringLiteral("no");
    }
    return QStringLiteral("d3d11va,d3d11va-copy");
}

inline bool isBenignNvidiaTextureLog(const QString& prefix, const QString& text) {
    const QString lowered = text.toLower();
    const bool textureCreateNoise =
        lowered.contains(QLatin1String("failed to create texture")) ||
        lowered.contains(QLatin1String("unable to create texture")) ||
        (lowered.contains(QLatin1String("cuda")) && lowered.contains(QLatin1String("interop")) &&
         lowered.contains(QLatin1String("failed")));
    if (!textureCreateNoise) {
        return false;
    }
    const QString pref = prefix.toLower();
    return pref.contains(QLatin1String("hwdec")) || pref.contains(QLatin1String("cuda")) ||
           pref.contains(QLatin1String("vo/libmpv")) || pref.contains(QLatin1String("vo/gpu"));
}

inline QString sanitizeMediaTargetForLog(const QString& target) {
    const QString trimmed = target.trimmed();
    if (trimmed.isEmpty()) {
        return QStringLiteral("<empty>");
    }
    const qsizetype schemeEnd = trimmed.indexOf(QLatin1String("://"));
    if (schemeEnd > 0) {
        qsizetype schemeStart = schemeEnd;
        while (schemeStart > 0) {
            const QChar ch = trimmed[schemeStart - 1];
            if (ch.isLetterOrNumber() || ch == QLatin1Char('+') || ch == QLatin1Char('-') || ch == QLatin1Char('.')) {
                --schemeStart;
            } else {
                break;
            }
        }
        const QString prefix = trimmed.left(schemeStart);
        const QString scheme = trimmed.mid(schemeStart, schemeEnd - schemeStart).toLower();
        if (scheme == QLatin1String("file")) {
            const qsizetype lastSlash = trimmed.lastIndexOf(QLatin1Char('/'));
            return prefix + (lastSlash >= schemeEnd + 3 ? QStringLiteral("file://.../") + trimmed.mid(lastSlash + 1)
                                                        : QStringLiteral("file://<redacted>"));
        }
        qsizetype cut = trimmed.indexOf(QLatin1Char('?'), schemeEnd + 3);
        const qsizetype hash = trimmed.indexOf(QLatin1Char('#'), schemeEnd + 3);
        if (hash >= 0 && (cut < 0 || hash < cut)) {
            cut = hash;
        }
        QString cleaned = cut >= 0 ? trimmed.left(cut) + QStringLiteral("?<redacted>") : trimmed;
        const qsizetype at = cleaned.indexOf(QLatin1Char('@'), schemeEnd + 3);
        const qsizetype pathStart = cleaned.indexOf(QLatin1Char('/'), schemeEnd + 3);
        if (at >= 0 && (pathStart < 0 || at < pathStart)) {
            cleaned.replace(schemeEnd + 3, at - (schemeEnd + 3), QStringLiteral("<redacted>"));
        }
        return cleaned;
    }
    const qsizetype sep = qMax(trimmed.lastIndexOf(QLatin1Char('/')), trimmed.lastIndexOf(QLatin1Char('\\')));
    return sep >= 0 ? QStringLiteral("<path>/") + trimmed.mid(sep + 1) : trimmed;
}

inline QString normalizeVideoRendererName(const QString& raw) {
    return raw.trimmed().toLower() == QLatin1String("gpu") ? QStringLiteral("gpu") : QStringLiteral("gpu-next");
}

inline QString normalizeHwdecOverride(const QString& raw) {
    QString lowered = raw.trimmed().toLower();
    if (lowered == QLatin1String("vaapi") || lowered == QLatin1String("vaapi-copy") ||
        lowered == QLatin1String("nvdec") || lowered == QLatin1String("nvdec-copy") ||
        lowered == QLatin1String("d3d11va") || lowered == QLatin1String("d3d11va-copy")) {
        return lowered;
    }
    if (lowered == QLatin1String("no") || lowered == QLatin1String("off") || lowered == QLatin1String("software") ||
        lowered == QLatin1String("none")) {
        return QStringLiteral("no");
    }
    return QStringLiteral("auto");
}

inline QString effectiveHwdecChain(const QString& overrideMode, const QString& detectedChain, bool softwareRenderer,
                                   bool hardwareDecodingEnabled) {
    if (!hardwareDecodingEnabled || softwareRenderer) {
        return QStringLiteral("no");
    }
    QString normalized = normalizeHwdecOverride(overrideMode);
    if (normalized == QLatin1String("auto")) {
        return detectedChain.isEmpty() ? QStringLiteral("auto-safe") : detectedChain;
    }
    return normalized;
}

inline QString rendererName(VideoRendererActive renderer) {
    switch (renderer) {
        case VideoRendererActive::GpuNext:
            return QStringLiteral("gpu-next");
        case VideoRendererActive::Gpu:
            return QStringLiteral("gpu");
        case VideoRendererActive::None:
            return {};
    }
    return {};
}

inline QString rendererName(VideoRendererPreference renderer) {
    switch (renderer) {
        case VideoRendererPreference::GpuNext:
            return QStringLiteral("gpu-next");
        case VideoRendererPreference::Gpu:
            return QStringLiteral("gpu");
    }
    return QStringLiteral("gpu-next");
}

inline QString buildRedactedPlayerDiagnostics(const VideoBackendDiagnostics& backend, const QString& activeHwdec,
                                              const QString& configuredHwdec, bool hardwareDecodingEnabled,
                                              const QString& videoSyncMode, bool motionInterpolation,
                                              bool dvP7ElFallback, bool batteryScalingProfile,
                                              const QString& fallbackWarning, const QString& lastError,
                                              const QString& platformName, unsigned long clientApiVersion) {
    const QString apiStr = QStringLiteral("%1.%2").arg(clientApiVersion >> 16U).arg(clientApiVersion & 0xFFFFUL);
    const QString activeRendererStr = rendererName(backend.activeRenderer);
    const QString sizeStr =
        backend.targetPixelSize.isEmpty()
            ? QStringLiteral("unknown")
            : QStringLiteral("%1x%2").arg(backend.targetPixelSize.width()).arg(backend.targetPixelSize.height());
    QStringList lines;
    lines.append(QStringLiteral("Stremio Player & GPU Diagnostics (redacted)"));
    lines.append(QStringLiteral("platform: %1").arg(platformName.isEmpty() ? QStringLiteral("unknown") : platformName));
    lines.append(QStringLiteral("libmpv_client_api: %1").arg(apiStr));
    lines.append(QStringLiteral("requested_renderer: %1").arg(rendererName(backend.requestedRenderer)));
    lines.append(QStringLiteral("active_renderer: %1")
                     .arg(activeRendererStr.isEmpty() ? QStringLiteral("inactive") : activeRendererStr));
    if (!backend.graphicsApi.isEmpty()) {
        lines.append(QStringLiteral("graphics_api: %1").arg(backend.graphicsApi));
        lines.append(QStringLiteral("gpu_vendor: %1")
                         .arg(backend.glVendor.isEmpty() ? QStringLiteral("unknown") : backend.glVendor));
        lines.append(QStringLiteral("gpu_renderer: %1")
                         .arg(backend.glRenderer.isEmpty() ? QStringLiteral("unknown") : backend.glRenderer));
        lines.append(QStringLiteral("gpu_version: %1")
                         .arg(backend.glVersion.isEmpty() ? QStringLiteral("unknown") : backend.glVersion));
    } else {
        lines.append(QStringLiteral("gl_api: %1 %2.%3")
                         .arg(backend.isOpenGles ? QStringLiteral("OpenGL ES") : QStringLiteral("OpenGL"))
                         .arg(backend.glMajor)
                         .arg(backend.glMinor));
        lines.append(QStringLiteral("gl_vendor: %1")
                         .arg(backend.glVendor.isEmpty() ? QStringLiteral("unknown") : backend.glVendor));
        lines.append(QStringLiteral("gl_renderer: %1")
                         .arg(backend.glRenderer.isEmpty() ? QStringLiteral("unknown") : backend.glRenderer));
        lines.append(QStringLiteral("gl_version: %1")
                         .arg(backend.glVersion.isEmpty() ? QStringLiteral("unknown") : backend.glVersion));
    }
    lines.append(QStringLiteral("software_renderer: %1")
                     .arg(backend.softwareRenderer ? QStringLiteral("true") : QStringLiteral("false")));
    lines.append(QStringLiteral("target_pixel_size: %1").arg(sizeStr));
    lines.append(QStringLiteral("target_bit_depth: %1").arg(backend.targetBitDepth));
    lines.append(QStringLiteral("display_refresh_hz: %1")
                     .arg(backend.displayRefreshRate > 0.0 ? QString::number(backend.displayRefreshRate, 'f', 2)
                                                           : QStringLiteral("unknown")));
    lines.append(QStringLiteral("hardware_decoding_setting: %1")
                     .arg(hardwareDecodingEnabled ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("detected_hwdec_chain: %1")
                     .arg(backend.hwdecChain.isEmpty() ? QStringLiteral("auto-safe") : backend.hwdecChain));
    lines.append(QStringLiteral("configured_hwdec: %1")
                     .arg(configuredHwdec.isEmpty() ? QStringLiteral("auto-safe") : configuredHwdec));
    lines.append(QStringLiteral("active_hwdec: %1").arg(activeHwdec.isEmpty() ? QStringLiteral("none") : activeHwdec));
    lines.append(QStringLiteral("video_sync: %1").arg(videoSyncMode));
    lines.append(QStringLiteral("motion_interpolation: %1")
                     .arg(motionInterpolation ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("dv_p7_el_fallback: %1")
                     .arg(dvP7ElFallback ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("battery_scaling_profile: %1")
                     .arg(batteryScalingProfile ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    if (!fallbackWarning.isEmpty()) {
        lines.append(QStringLiteral("fallback_warning: %1").arg(fallbackWarning));
    }
    if (!lastError.isEmpty()) {
        lines.append(QStringLiteral("last_error: %1").arg(sanitizeMediaTargetForLog(lastError)));
    }
    return lines.join(QLatin1Char('\n')) + QLatin1Char('\n');
}

// Isolated graphics render backend seam for libmpv Under-QML rendering.
// MpvGlRenderBackend implements Linux OpenGL/EGL (Wayland + X11);
// MpvD3D11RenderBackend implements Windows Direct3D 11 behind this exact
// interface without coupling MpvPlayerController, qt-bridge, client-core, or QML.
class VideoRenderBackend : public QObject {
    Q_OBJECT

public:
    explicit VideoRenderBackend(QObject* parent = nullptr)
        : QObject(parent) { }
    ~VideoRenderBackend() override = default;

    Q_DISABLE_COPY_MOVE(VideoRenderBackend)

    virtual bool isAvailable() const = 0;
    virtual void attachWindow(QQuickWindow* window, mpv_handle* mpv) = 0;
    virtual void setMpvHandle(mpv_handle* mpv) = 0;
    virtual void detachWindow() = 0;
    virtual void setActive(bool active) = 0;
    virtual void setRendererPreference(VideoRendererPreference preference) = 0;
    virtual void requestContextRecreate() = 0;
    virtual VideoBackendDiagnostics diagnostics() const = 0;
    virtual double displayRefreshRate() const = 0;

signals:
    void diagnosticsChanged();
    void displayRefreshRateChanged(double refreshRateHz);
    void rendererFallbackOccurred(const QString& reason);
    void hwdecPolicyDetected(const QString& hwdecChain, bool softwareRenderer);
    void contextInvalidated();
};

std::unique_ptr<VideoRenderBackend> createVideoRenderBackend(QObject* parent = nullptr);

} // namespace stremio::qt
