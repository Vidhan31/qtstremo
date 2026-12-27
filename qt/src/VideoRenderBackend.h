#pragma once

#include <QObject>
#include <QSize>
#include <QString>
#include <QStringList>

#include <atomic>
#include <cstdint>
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
    bool contextCreationFailed = false;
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
inline bool isSoftwareRenderer(const QString& vendor, const QString& renderer) {
    const QString combined = (vendor + QLatin1Char(' ') + renderer).toLower();
    return combined.contains(QLatin1String("llvmpipe")) || combined.contains(QLatin1String("softpipe")) ||
           combined.contains(QLatin1String("swrast")) || combined.contains(QLatin1String("lavapipe")) ||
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
    if (isSoftwareRenderer(vendor, renderer)) {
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
    if (softwareAdapter || isSoftwareRenderer(vendor, renderer)) {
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
            const qsizetype queryStart = trimmed.indexOf(QLatin1Char('?'), schemeEnd + 3);
            const qsizetype fragmentStart = trimmed.indexOf(QLatin1Char('#'), schemeEnd + 3);
            qsizetype suffixStart = -1;
            if (queryStart >= 0 && fragmentStart >= 0) {
                suffixStart = qMin(queryStart, fragmentStart);
            } else {
                suffixStart = queryStart >= 0 ? queryStart : fragmentStart;
            }
            const QString fileTarget = suffixStart >= 0 ? trimmed.left(suffixStart) : trimmed;
            const qsizetype lastSlash = fileTarget.lastIndexOf(QLatin1Char('/'));
            QString cleaned =
                prefix + (lastSlash >= schemeEnd + 3 ? QStringLiteral("file://.../") + fileTarget.mid(lastSlash + 1)
                                                     : QStringLiteral("file://<redacted>"));
            if (queryStart >= 0) {
                cleaned += QStringLiteral("?<redacted>");
            }
            if (fragmentStart >= 0) {
                cleaned += QStringLiteral("#<redacted>");
            }
            return cleaned;
        }
        const qsizetype queryStart = trimmed.indexOf(QLatin1Char('?'), schemeEnd + 3);
        const qsizetype fragmentStart = trimmed.indexOf(QLatin1Char('#'), schemeEnd + 3);
        qsizetype suffixStart = -1;
        if (queryStart >= 0 && fragmentStart >= 0) {
            suffixStart = qMin(queryStart, fragmentStart);
        } else {
            suffixStart = queryStart >= 0 ? queryStart : fragmentStart;
        }
        QString cleaned = suffixStart >= 0 ? trimmed.left(suffixStart) : trimmed;
        const qsizetype pathStart = cleaned.indexOf(QLatin1Char('/'), schemeEnd + 3);
        const qsizetype authorityEnd = pathStart >= 0 ? pathStart : cleaned.size();
        const qsizetype at = cleaned.indexOf(QLatin1Char('@'), schemeEnd + 3);
        if (at >= 0 && at < authorityEnd) {
            cleaned.remove(schemeEnd + 3, at - (schemeEnd + 3) + 1);
        }
        const qsizetype cleanedPathStart = cleaned.indexOf(QLatin1Char('/'), schemeEnd + 3);
        if (cleanedPathStart >= 0) {
            cleaned = cleaned.left(cleanedPathStart) + QStringLiteral("/<redacted>");
        }
        if (queryStart >= 0) {
            cleaned += QStringLiteral("?<redacted>");
        }
        if (fragmentStart >= 0) {
            cleaned += QStringLiteral("#<redacted>");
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

inline QString normalizeMpvOptionKey(const QString& raw) {
    QString key = raw.trimmed().toLower();
    while (true) {
        if (key.startsWith(QLatin1String("--"))) {
            key.remove(0, 2);
        } else if (key.startsWith(QLatin1String("no-"))) {
            key.remove(0, 3);
        } else {
            break;
        }
    }
    return key;
}

inline bool isBlocklistedMpvOption(const QString& rawKey) {
    const QString key = normalizeMpvOptionKey(rawKey);
    if (key.isEmpty()) {
        return true;
    }
    // mpv list-valued options accept action suffixes such as `-append`,
    // `-set`, `-add`, `-pre`, `-clr`, `-del`, `-remove`, and `-toggle`.
    // Apply the app-owned option policy to the underlying option as well.
    QString baseKey = key;
    static const QStringList kListActionSuffixes = {
        QStringLiteral("-append"), QStringLiteral("-remove"), QStringLiteral("-toggle"), QStringLiteral("-set"),
        QStringLiteral("-add"),    QStringLiteral("-pre"),    QStringLiteral("-clr"),    QStringLiteral("-del"),
    };
    for (const QString& suffix : kListActionSuffixes) {
        if (baseKey.endsWith(suffix)) {
            baseKey.chop(suffix.size());
            break;
        }
    }
    if (baseKey.startsWith(QLatin1String("curl-")) || baseKey.startsWith(QLatin1String("tone-mapping-knee-"))) {
        return true;
    }
    static const QStringList kBlocked = {
        QStringLiteral("vo"),
        QStringLiteral("gpu-api"),
        QStringLiteral("gpu-context"),
        QStringLiteral("gpu-sw"),
        QStringLiteral("gpu-debug"),
        QStringLiteral("gpu-dumb-mode"),
        QStringLiteral("wid"),
        QStringLiteral("swapchain-depth"),
        QStringLiteral("video-timing-offset"),
        QStringLiteral("target-prim"),
        QStringLiteral("target-trc"),
        QStringLiteral("target-colorspace-hint"),
        QStringLiteral("opengl-early-flush"),
        QStringLiteral("wayland-edge-pixels-pointer"),
        QStringLiteral("wayland-edge-pixels-resize"),
        QStringLiteral("x11-bypass-compositor"),
        QStringLiteral("win32-raw-pointer"),
        QStringLiteral("icc-profile"),
        QStringLiteral("icc-profile-auto"),
        QStringLiteral("icc-force-contrast"),
        QStringLiteral("video-sync"),
        QStringLiteral("motion-visualize"),
        QStringLiteral("motion-algo"),
        QStringLiteral("scale"),
        QStringLiteral("cscale"),
        QStringLiteral("dscale"),
        QStringLiteral("tscale"),
        QStringLiteral("scale-param1"),
        QStringLiteral("scale-param2"),
        QStringLiteral("cscale-param1"),
        QStringLiteral("cscale-param2"),
        QStringLiteral("dscale-param1"),
        QStringLiteral("dscale-param2"),
        QStringLiteral("tscale-param1"),
        QStringLiteral("tscale-param2"),
        QStringLiteral("tone-mapping-param"),
        QStringLiteral("tone-mapping-mode"),
        QStringLiteral("tone-mapping-max-boost"),
        QStringLiteral("tone-mapping-visualize"),
        QStringLiteral("stream-lavf-o"),
        QStringLiteral("demuxer-lavf-o"),
        QStringLiteral("http-header-fields"),
        QStringLiteral("http-proxy"),
        QStringLiteral("tls-verify"),
        QStringLiteral("tls-ca-file"),
        QStringLiteral("tls-cert-file"),
        QStringLiteral("tls-key-file"),
        QStringLiteral("cookies"),
        QStringLiteral("cookies-file"),
        QStringLiteral("script"),
        QStringLiteral("scripts"),
        QStringLiteral("script-opts"),
        QStringLiteral("load-scripts"),
        QStringLiteral("include"),
        QStringLiteral("config"),
        QStringLiteral("config-dir"),
        QStringLiteral("log-file"),
        QStringLiteral("input-ipc-server"),
        QStringLiteral("input-ipc-client"),
        QStringLiteral("screenshot-dir"),
        QStringLiteral("screenshot-template"),
        QStringLiteral("ao-pcm-file"),
        QStringLiteral("o"),
        QStringLiteral("oc"),
        QStringLiteral("of"),
        QStringLiteral("ovc"),
        QStringLiteral("oac"),
        QStringLiteral("terminal"),
        QStringLiteral("osc"),
        QStringLiteral("osd-level"),
        QStringLiteral("input-default-bindings"),
        QStringLiteral("input-vo-keyboard"),
    };
    return kBlocked.contains(baseKey);
}

struct PlayerEngineDiagnosticsInfo {
    unsigned long clientApiVersion = 0UL;
    QString activeHwdec;
    QString configuredHwdec;
    QString videoSyncMode = QStringLiteral("audio");
    QString effectiveInterpolationMode = QStringLiteral("off");
    QString scalingProfile = QStringLiteral("balanced");
    QString toneMapping = QStringLiteral("auto");
    QString targetPeak = QStringLiteral("auto");
    QString effectiveDebandPreset = QStringLiteral("off");
    QString deinterlaceMode = QStringLiteral("auto");
    QString audioDeviceState = QStringLiteral("auto");
    QString audioChannels = QStringLiteral("auto-safe");
    QString audioLoudnessPreset = QStringLiteral("off");
    QString effectiveSubAssOverride = QStringLiteral("scale");
    QString subHdrPeak = QStringLiteral("auto");
    QString cachePreset = QStringLiteral("balanced");
    QString seekPrecision = QStringLiteral("exact");
    QString screenshotFormat = QStringLiteral("png");
    QStringList activeAdvancedOptionKeys;
    QString fallbackWarning;
    QString lastError;
    QString platformName;
    int volumeMax = 150;
    int activeCustomShaderCount = 0;
    bool hardwareDecodingEnabled = true;
    bool passthroughOverridingSync = false;
    bool motionFallbackActive = false;
    bool dvP7ElFallback = false;
    bool audioPassthroughActive = false;
    bool audioPitchCorrection = true;
    bool subFixTiming = false;
};

inline QString buildRedactedPlayerDiagnostics(const VideoBackendDiagnostics& backend,
                                              const PlayerEngineDiagnosticsInfo& info) {
    const QString apiStr =
        QStringLiteral("%1.%2").arg(info.clientApiVersion >> 16U).arg(info.clientApiVersion & 0xFFFFUL);
    const QString activeRendererStr = rendererName(backend.activeRenderer);
    const QString sizeStr =
        backend.targetPixelSize.isEmpty()
            ? QStringLiteral("unknown")
            : QStringLiteral("%1x%2").arg(backend.targetPixelSize.width()).arg(backend.targetPixelSize.height());
    QStringList lines;
    lines.append(QStringLiteral("Stremio Player & GPU Diagnostics (redacted)"));
    lines.append(QStringLiteral("platform: %1")
                     .arg(info.platformName.isEmpty() ? QStringLiteral("unknown") : info.platformName));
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
                     .arg(info.hardwareDecodingEnabled ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("detected_hwdec_chain: %1")
                     .arg(backend.hwdecChain.isEmpty() ? QStringLiteral("auto-safe") : backend.hwdecChain));
    lines.append(QStringLiteral("configured_hwdec: %1")
                     .arg(info.configuredHwdec.isEmpty() ? QStringLiteral("auto-safe") : info.configuredHwdec));
    lines.append(
        QStringLiteral("active_hwdec: %1").arg(info.activeHwdec.isEmpty() ? QStringLiteral("none") : info.activeHwdec));
    lines.append(QStringLiteral("video_sync: %1").arg(info.videoSyncMode));
    if (info.passthroughOverridingSync) {
        lines.append(QStringLiteral("passthrough_sync_override: active"));
    }
    lines.append(QStringLiteral("interpolation_mode: %1").arg(info.effectiveInterpolationMode));
    if (info.motionFallbackActive) {
        lines.append(QStringLiteral("motion_interpolation_fallback: yes"));
    }
    lines.append(QStringLiteral("dv_p7_el_fallback: %1")
                     .arg(info.dvP7ElFallback ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("scaling_profile: %1").arg(info.scalingProfile));
    lines.append(QStringLiteral("tone_mapping: %1").arg(info.toneMapping));
    lines.append(QStringLiteral("target_peak: %1").arg(info.targetPeak));
    lines.append(QStringLiteral("deband_preset: %1").arg(info.effectiveDebandPreset));
    lines.append(QStringLiteral("deinterlace_mode: %1").arg(info.deinterlaceMode));
    lines.append(QStringLiteral("audio_device: %1").arg(info.audioDeviceState));
    lines.append(QStringLiteral("audio_passthrough: %1")
                     .arg(info.audioPassthroughActive ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("audio_channels: %1").arg(info.audioChannels));
    lines.append(QStringLiteral("audio_loudness_preset: %1").arg(info.audioLoudnessPreset));
    lines.append(QStringLiteral("volume_max: %1").arg(info.volumeMax));
    lines.append(QStringLiteral("audio_pitch_correction: %1")
                     .arg(info.audioPitchCorrection ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("sub_ass_override: %1").arg(info.effectiveSubAssOverride));
    lines.append(QStringLiteral("sub_hdr_peak: %1").arg(info.subHdrPeak));
    lines.append(QStringLiteral("sub_fix_timing: %1")
                     .arg(info.subFixTiming ? QStringLiteral("enabled") : QStringLiteral("disabled")));
    lines.append(QStringLiteral("cache_preset: %1").arg(info.cachePreset));
    lines.append(QStringLiteral("seek_precision: %1").arg(info.seekPrecision));
    lines.append(QStringLiteral("screenshot_format: %1").arg(info.screenshotFormat));
    lines.append(QStringLiteral("custom_shader_count: %1").arg(info.activeCustomShaderCount));
    lines.append(QStringLiteral("advanced_option_keys: %1")
                     .arg(info.activeAdvancedOptionKeys.isEmpty()
                              ? QStringLiteral("none")
                              : info.activeAdvancedOptionKeys.join(QLatin1Char(','))));
    if (!info.fallbackWarning.isEmpty()) {
        lines.append(QStringLiteral("fallback_warning: %1").arg(info.fallbackWarning));
    }
    if (!info.lastError.isEmpty()) {
        lines.append(QStringLiteral("last_error: %1").arg(sanitizeMediaTargetForLog(info.lastError)));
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

    QString renderCounters() const {
        return QStringLiteral("video_draws_with_pending_frame: %1\nvideo_draws_without_pending_frame: %2\n"
                              "video_render_errors: %3\nvideo_hidden_frames_skipped: %4\nvideo_swap_reports: %5")
            .arg(m_drawsWithPendingFrame.load(std::memory_order_relaxed))
            .arg(m_drawsWithoutPendingFrame.load(std::memory_order_relaxed))
            .arg(m_renderErrors.load(std::memory_order_relaxed))
            .arg(m_hiddenFramesSkipped.load(std::memory_order_relaxed))
            .arg(m_swapReports.load(std::memory_order_relaxed));
    }

protected:
    void countRender(bool hadPendingFrame, bool success) {
        auto& draws = hadPendingFrame ? m_drawsWithPendingFrame : m_drawsWithoutPendingFrame;
        draws.fetch_add(1, std::memory_order_relaxed);
        if (!success) {
            m_renderErrors.fetch_add(1, std::memory_order_relaxed);
        }
    }

    std::atomic<std::uint64_t> m_hiddenFramesSkipped {0};
    std::atomic<std::uint64_t> m_swapReports {0};

private:
    std::atomic<std::uint64_t> m_drawsWithPendingFrame {0};
    std::atomic<std::uint64_t> m_drawsWithoutPendingFrame {0};
    std::atomic<std::uint64_t> m_renderErrors {0};

signals:
    void diagnosticsChanged();
    void displayRefreshRateChanged(double refreshRateHz);
    void rendererFallbackOccurred(const QString& reason);
    void hwdecPolicyDetected(const QString& hwdecChain, bool softwareRenderer);
    void contextInvalidated();
};

std::unique_ptr<VideoRenderBackend> createVideoRenderBackend(QObject* parent = nullptr);

} // namespace stremio::qt
