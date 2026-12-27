#include "MpvGlRenderBackend.h"

#include <QGuiApplication>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QMutexLocker>
#include <QOpenGLContext>
#include <QQuickOpenGLUtils>
#include <QQuickWindow>
#include <QSurfaceFormat>

#include <cstdint>
#include <utility>

#include <mpv/client.h>
#include <mpv/render.h>
#include <mpv/render_gl.h>
#include <rhi/qrhi.h>

namespace stremio::qt {

namespace {

Q_LOGGING_CATEGORY(lcMpvGl, "stremio.mpv.gl")

constexpr unsigned int kGlVendor = 0x1F00;
constexpr unsigned int kGlRenderer = 0x1F01;
constexpr unsigned int kGlVersion = 0x1F02;
constexpr unsigned int kGlMajorVersion = 0x821B;
constexpr unsigned int kGlMinorVersion = 0x821C;
constexpr unsigned int kGlFramebuffer = 0x8D40;
constexpr unsigned int kGlFramebufferBinding = 0x8CA6;
constexpr unsigned int kGlBackLeft = 0x0402;
constexpr unsigned int kGlBack = 0x0405;
constexpr unsigned int kGlColorAttachment0 = 0x8CE0;
constexpr unsigned int kGlFramebufferAttachmentRedSize = 0x8212;

using GlGetStringFn = const unsigned char* (*)(unsigned int);
using GlGetIntegervFn = void (*)(unsigned int, int*);
using GlGetErrorFn = unsigned int (*)();
using GlGetFbAttachmentParamFn = void (*)(unsigned int, unsigned int, unsigned int, int*);

template <typename Fn> Fn resolveGlFn(QOpenGLContext* glCtx, const char* name) {
    if (glCtx == nullptr) {
        return nullptr;
    }
    return reinterpret_cast<Fn>(glCtx->getProcAddress(name));
}

GlCapabilityInfo queryGlCapabilities(QOpenGLContext* glCtx) {
    GlCapabilityInfo info;
    if (glCtx == nullptr) {
        return info;
    }

    const QSurfaceFormat fmt = glCtx->format();
    info.isOpenGles = glCtx->isOpenGLES();
    info.majorVersion = fmt.majorVersion();
    info.minorVersion = fmt.minorVersion();

    if (const auto getString = resolveGlFn<GlGetStringFn>(glCtx, "glGetString")) {
        if (const unsigned char* vendor = getString(kGlVendor)) {
            info.vendor = QString::fromUtf8(reinterpret_cast<const char*>(vendor));
        }
        if (const unsigned char* renderer = getString(kGlRenderer)) {
            info.renderer = QString::fromUtf8(reinterpret_cast<const char*>(renderer));
        }
        if (const unsigned char* version = getString(kGlVersion)) {
            info.version = QString::fromUtf8(reinterpret_cast<const char*>(version));
        }
    }

    if (const auto getIntegerv = resolveGlFn<GlGetIntegervFn>(glCtx, "glGetIntegerv")) {
        int major = 0;
        int minor = 0;
        getIntegerv(kGlMajorVersion, &major);
        getIntegerv(kGlMinorVersion, &minor);
        if (const auto getError = resolveGlFn<GlGetErrorFn>(glCtx, "glGetError")) {
            while (getError() != 0U) {
                // Consume errors if GL_MAJOR_VERSION/MINOR_VERSION is unsupported.
            }
        }
        if (major > 0) {
            info.majorVersion = major;
            info.minorVersion = minor;
        }
    }

    return info;
}

int queryBoundFboId(GlGetIntegervFn getIntegerv) {
    if (getIntegerv == nullptr) {
        return 0;
    }
    int fboId = 0;
    getIntegerv(kGlFramebufferBinding, &fboId);
    return fboId;
}

int queryTargetBitDepth(QOpenGLContext* glCtx, int fboId, GlGetFbAttachmentParamFn getFbParam, GlGetErrorFn getError,
                        int fmtRedBits) {
    if (glCtx != nullptr && getFbParam != nullptr) {
        int redBits = 0;
        unsigned int attachment = kGlColorAttachment0;
        if (fboId == 0) {
            attachment = glCtx->isOpenGLES() ? kGlBack : kGlBackLeft;
        }
        getFbParam(kGlFramebuffer, attachment, kGlFramebufferAttachmentRedSize, &redBits);
        unsigned int err = 0U;
        if (getError != nullptr) {
            while (const unsigned int next = getError()) {
                err = next;
            }
        }
        if (err == 0U && redBits > 0) {
            return redBits;
        }
    }
    return fmtRedBits > 0 ? fmtRedBits : 8;
}

const char* mpvRendererString(VideoRendererPreference renderer) {
    return renderer == VideoRendererPreference::Gpu ? MPV_RENDER_RENDERER_GPU : MPV_RENDER_RENDERER_GPU_NEXT;
}

} // namespace

MpvGlRenderBackend::MpvGlRenderBackend(QObject* parent)
    : VideoRenderBackend(parent)
    , m_callbackState(std::make_shared<UpdateCallbackState>()) { }

MpvGlRenderBackend::~MpvGlRenderBackend() {
    detachWindowImpl();
}

bool MpvGlRenderBackend::isAvailable() const {
    return true;
}

void MpvGlRenderBackend::attachWindow(QQuickWindow* window, mpv_handle* mpv) {
    if (m_window == window) {
        setMpvHandle(mpv);
        return;
    }
    detachWindow();
    if (window == nullptr) {
        return;
    }

    void* waylandDisplay = nullptr;
    void* x11Display = nullptr;
    if (qGuiApp != nullptr) {
        if (auto* waylandApp = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>()) {
            waylandDisplay = waylandApp->display();
        }
        if (waylandDisplay == nullptr) {
            if (auto* x11App = qGuiApp->nativeInterface<QNativeInterface::QX11Application>()) {
                x11Display = x11App->display();
            }
        }
    }

    m_window = window;
    {
        const QMutexLocker lock(&m_stateMutex);
        m_mpv = mpv;
        m_waylandDisplay = waylandDisplay;
        m_x11Display = x11Display;
    }
    {
        const QMutexLocker lock(&m_callbackState->mutex);
        m_callbackState->window = window;
        m_callbackState->enabled.store(true, std::memory_order_release);
    }

    connect(window, &QQuickWindow::beforeRenderPassRecording, this, &MpvGlRenderBackend::onBeforeRenderPassRecording,
            Qt::DirectConnection);
    connect(window, &QQuickWindow::frameSwapped, this, &MpvGlRenderBackend::onFrameSwapped, Qt::DirectConnection);
    connect(window, &QQuickWindow::sceneGraphInvalidated, this, &MpvGlRenderBackend::onSceneGraphInvalidated,
            Qt::DirectConnection);
    connect(window, &QQuickWindow::sceneGraphError, this, &MpvGlRenderBackend::onSceneGraphError);
    connect(window, &QWindow::screenChanged, this, &MpvGlRenderBackend::onScreenChanged);
    updateScreenConnection(window->screen());
}

void MpvGlRenderBackend::setMpvHandle(mpv_handle* mpv) {
    const mpv_handle* previous = nullptr;
    {
        const QMutexLocker lock(&m_stateMutex);
        previous = m_mpv;
        m_mpv = mpv;
    }
    if (previous != mpv) {
        m_recreateRequested.store(true, std::memory_order_release);
        if (m_window != nullptr) {
            m_window->update();
        }
    }
}

void MpvGlRenderBackend::detachWindow() {
    detachWindowImpl();
}

void MpvGlRenderBackend::detachWindowImpl() {
    {
        const QMutexLocker lock(&m_callbackState->mutex);
        m_callbackState->enabled.store(false, std::memory_order_release);
        m_callbackState->window.clear();
    }

    if (m_window != nullptr) {
        disconnect(m_window, nullptr, this, nullptr);
        m_window.clear();
    }
    updateScreenConnection(nullptr);
    updateGlContextConnection(nullptr);

    {
        const QMutexLocker lock(&m_stateMutex);
        m_mpv = nullptr;
    }
    m_active.store(false, std::memory_order_release);
    m_renderedNewFrame.store(false, std::memory_order_release);

    // If the window was already destroyed (normal shutdown path in main.cpp),
    // sceneGraphInvalidated already freed m_renderCtx on the render thread.
    if (m_renderCtx != nullptr) {
        qCWarning(lcMpvGl) << "detachWindow called while render context is still alive; clearing update callback";
        mpv_render_context_set_update_callback(m_renderCtx, nullptr, nullptr);
        if (QOpenGLContext::currentContext() != nullptr) {
            mpv_render_context_free(m_renderCtx);
            m_renderCtx = nullptr;
            m_renderCtxMpv = nullptr;
        }
    }
}

void MpvGlRenderBackend::setActive(bool active) {
    const bool previous = m_active.exchange(active, std::memory_order_acq_rel);
    if (previous != active && m_window != nullptr) {
        m_window->update();
    }
}

void MpvGlRenderBackend::setRendererPreference(VideoRendererPreference preference) {
    {
        const QMutexLocker lock(&m_stateMutex);
        if (m_requestedRenderer == preference && m_diagnostics.activeRenderer != VideoRendererActive::None) {
            return;
        }
        m_requestedRenderer = preference;
        m_diagnostics.requestedRenderer = preference;
    }
    m_recreateRequested.store(true, std::memory_order_release);
    if (m_window != nullptr) {
        m_window->update();
    }
}

void MpvGlRenderBackend::requestContextRecreate() {
    m_recreateRequested.store(true, std::memory_order_release);
    m_targetDepthDirty.store(true, std::memory_order_release);
    QQuickWindow* target = m_window.data();
    if (target != nullptr) {
        QMetaObject::invokeMethod(target, &QQuickWindow::update, Qt::QueuedConnection);
    }
}

VideoBackendDiagnostics MpvGlRenderBackend::diagnostics() const {
    const QMutexLocker lock(&m_stateMutex);
    return m_diagnostics;
}

double MpvGlRenderBackend::displayRefreshRate() const {
    const QMutexLocker lock(&m_stateMutex);
    return m_displayRefreshRate;
}

void MpvGlRenderBackend::updateGlContextConnection(QOpenGLContext* glCtx) {
    if (m_boundGlContext == glCtx) {
        if (glCtx == nullptr) {
            m_glProcs = {};
            m_targetDepthCache = {};
            m_targetDepthDirty.store(true, std::memory_order_release);
        }
        return;
    }
    if (m_boundGlContext != nullptr) {
        disconnect(m_boundGlContext, nullptr, this, nullptr);
    }
    m_boundGlContext = glCtx;
    m_glProcs = {};
    m_targetDepthCache = {};
    m_targetDepthDirty.store(true, std::memory_order_release);
    if (m_boundGlContext != nullptr) {
        m_glProcs.getIntegerv = resolveGlFn<GlProcTable::GetIntegervFn>(m_boundGlContext, "glGetIntegerv");
        m_glProcs.getFbParam =
            resolveGlFn<GlProcTable::GetFbAttachmentParamFn>(m_boundGlContext, "glGetFramebufferAttachmentParameteriv");
        m_glProcs.getError = resolveGlFn<GlProcTable::GetErrorFn>(m_boundGlContext, "glGetError");
        connect(m_boundGlContext, &QOpenGLContext::aboutToBeDestroyed, this,
                &MpvGlRenderBackend::onGlContextAboutToBeDestroyed, Qt::DirectConnection);
        // The underlying OpenGL context changed (e.g., driver reset or resume):
        // recreate mpv_render_context against the new context before drawing.
        if (m_renderCtx != nullptr) {
            m_recreateRequested.store(true, std::memory_order_release);
        }
    }
}

void MpvGlRenderBackend::onGlContextAboutToBeDestroyed() {
    if (m_renderCtx == nullptr) {
        updateGlContextConnection(nullptr);
        return;
    }
    if (m_boundGlContext != nullptr && QOpenGLContext::currentContext() == m_boundGlContext) {
        destroyRenderContextOnRenderThread(true);
    } else {
        mpv_render_context_set_update_callback(m_renderCtx, nullptr, nullptr);
        QMetaObject::invokeMethod(this, [this]() { emit contextInvalidated(); }, Qt::QueuedConnection);
    }
    updateGlContextConnection(nullptr);
}

void MpvGlRenderBackend::onSceneGraphError(QQuickWindow::SceneGraphError error, const QString& message) {
    qCWarning(lcMpvGl).noquote() << QStringLiteral("scene graph error (%1): %2")
                                        .arg(static_cast<int>(error))
                                        .arg(sanitizeMediaTargetForLog(message));
    m_recreateRequested.store(true, std::memory_order_release);
    m_targetDepthDirty.store(true, std::memory_order_release);
    auto next = diagnostics();
    next.activeRenderer = VideoRendererActive::None;
    next.contextCreationFailed = true;
    next.fallbackReason = tr("Qt could not prepare the video output.");
    updateDiagnostics(next);
    emit contextInvalidated();
}

void MpvGlRenderBackend::onScreenChanged(QScreen* screen) {
    m_targetDepthDirty.store(true, std::memory_order_release);
    updateScreenConnection(screen);
}

void MpvGlRenderBackend::onRefreshRateChanged(qreal nextHz) {
    {
        const QMutexLocker lock(&m_stateMutex);
        m_displayRefreshRate = nextHz;
        m_diagnostics.displayRefreshRate = nextHz;
    }
    emit displayRefreshRateChanged(nextHz);
    emit diagnosticsChanged();
}

void MpvGlRenderBackend::updateScreenConnection(QScreen* screen) {
    if (m_screen == screen) {
        return;
    }
    if (m_screen != nullptr) {
        disconnect(m_screen, nullptr, this, nullptr);
    }
    m_screen = screen;

    double hz = 0.0;
    if (m_screen != nullptr) {
        hz = m_screen->refreshRate();
        connect(m_screen, &QScreen::refreshRateChanged, this, &MpvGlRenderBackend::onRefreshRateChanged);
    }

    bool changed = false;
    {
        const QMutexLocker lock(&m_stateMutex);
        if (m_displayRefreshRate != hz) {
            m_displayRefreshRate = hz;
            m_diagnostics.displayRefreshRate = hz;
            changed = true;
        }
    }
    if (changed) {
        emit displayRefreshRateChanged(hz);
        emit diagnosticsChanged();
    }
}

void* MpvGlRenderBackend::getProcAddress(void* /*ctx*/, const char* name) {
    const QOpenGLContext* glCtx = QOpenGLContext::currentContext();
    if (glCtx == nullptr || name == nullptr) {
        return nullptr;
    }
    const QFunctionPointer fn = glCtx->getProcAddress(name);
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wpedantic"
#endif
    void* addr = reinterpret_cast<void*>(fn);
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
    return addr;
}

void MpvGlRenderBackend::onMpvUpdate(void* ctx) {
    auto* state = static_cast<UpdateCallbackState*>(ctx);
    if (state == nullptr || !state->enabled.load(std::memory_order_acquire)) {
        return;
    }
    if (state->pendingUpdate.exchange(true, std::memory_order_acq_rel)) {
        return;
    }
    const QMutexLocker lock(&state->mutex);
    if (!state->enabled.load(std::memory_order_acquire) || state->window == nullptr) {
        return;
    }
    QQuickWindow* targetWindow = state->window.data();
    QMetaObject::invokeMethod(targetWindow, &QQuickWindow::update, Qt::QueuedConnection);
}

void MpvGlRenderBackend::destroyRenderContextOnRenderThread(bool emitInvalidated) {
    if (m_renderCtx == nullptr) {
        return;
    }
    mpv_render_context_set_update_callback(m_renderCtx, nullptr, nullptr);
    mpv_render_context_free(m_renderCtx);
    m_renderCtx = nullptr;
    m_renderCtxMpv = nullptr;
    m_lastRenderError = 0;
    m_renderedNewFrame.store(false, std::memory_order_release);
    m_targetDepthDirty.store(true, std::memory_order_release);

    {
        const QMutexLocker lock(&m_stateMutex);
        m_diagnostics.activeRenderer = VideoRendererActive::None;
    }
    QMetaObject::invokeMethod(
        this,
        [this, emitInvalidated]() {
            emit diagnosticsChanged();
            if (emitInvalidated) {
                emit contextInvalidated();
            }
        },
        Qt::QueuedConnection);
}

bool MpvGlRenderBackend::createRenderContextWithRenderer(mpv_handle* mpv, VideoRendererPreference renderer,
                                                         int* outError) {
    mpv_opengl_init_params glInitParams {};
    glInitParams.get_proc_address = &MpvGlRenderBackend::getProcAddress;
    glInitParams.get_proc_address_ctx = nullptr;

    // Explicitly keep ADVANCED_CONTROL disabled (0) so libmpv never deadlocks
    // Qt's render thread on unexposed/hidden transitions or teardown.
    int advancedControl = 0;

    mpv_render_param params[6] {};
    int idx = 0;
    params[idx++] = {.type = MPV_RENDER_PARAM_API_TYPE, .data = const_cast<char*>(MPV_RENDER_API_TYPE_OPENGL)};
    params[idx++] = {.type = MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, .data = &glInitParams};
    params[idx++] = {.type = MPV_RENDER_PARAM_RENDERER, .data = const_cast<char*>(mpvRendererString(renderer))};
    params[idx++] = {.type = MPV_RENDER_PARAM_ADVANCED_CONTROL, .data = &advancedControl};

    void* waylandDisplay = nullptr;
    void* x11Display = nullptr;
    {
        const QMutexLocker lock(&m_stateMutex);
        waylandDisplay = m_waylandDisplay;
        x11Display = m_x11Display;
    }
    if (waylandDisplay != nullptr) {
        params[idx++] = {.type = MPV_RENDER_PARAM_WL_DISPLAY, .data = waylandDisplay};
    } else if (x11Display != nullptr) {
        params[idx++] = {.type = MPV_RENDER_PARAM_X11_DISPLAY, .data = x11Display};
    }
    params[idx] = {.type = MPV_RENDER_PARAM_INVALID, .data = nullptr};

    const int err = mpv_render_context_create(&m_renderCtx, mpv, params);
    if (outError != nullptr) {
        *outError = err;
    }
    if (err < 0) {
        m_renderCtx = nullptr;
        return false;
    }

    m_renderCtxMpv = mpv;
    mpv_render_context_set_update_callback(m_renderCtx, &MpvGlRenderBackend::onMpvUpdate, m_callbackState.get());
    return true;
}

bool MpvGlRenderBackend::ensureRenderContextOnRenderThread(mpv_handle* mpv) {
    if (m_renderCtx != nullptr && m_renderCtxMpv == mpv && !m_recreateRequested.load(std::memory_order_acquire)) {
        return true;
    }

    if (m_renderCtx != nullptr) {
        destroyRenderContextOnRenderThread(false);
    }
    m_recreateRequested.store(false, std::memory_order_release);

    if (mpv == nullptr) {
        return false;
    }
    QOpenGLContext* glCtx = QOpenGLContext::currentContext();
    if (glCtx == nullptr) {
        return false;
    }

    const GlCapabilityInfo glInfo = queryGlCapabilities(glCtx);
    const bool swRenderer = isSoftwareRenderer(glInfo.vendor, glInfo.renderer);
    const QString hwdecChain = recommendedLinuxHwdecChain(glInfo.vendor, glInfo.renderer);

    VideoRendererPreference requested = VideoRendererPreference::GpuNext;
    {
        const QMutexLocker lock(&m_stateMutex);
        requested = m_requestedRenderer;
    }

    VideoBackendDiagnostics next;
    next.requestedRenderer = requested;
    next.glVendor = glInfo.vendor;
    next.glRenderer = glInfo.renderer;
    next.glVersion = glInfo.version;
    next.softwareRenderer = swRenderer;
    next.isOpenGles = glInfo.isOpenGles;
    next.glMajor = glInfo.majorVersion;
    next.glMinor = glInfo.minorVersion;
    next.hwdecChain = hwdecChain;
    next.displayRefreshRate = displayRefreshRate();

    QString fallbackReason;
    VideoRendererPreference attempt = requested;
    if (attempt == VideoRendererPreference::GpuNext && !supportsGpuNextOpenGl(glInfo)) {
        fallbackReason = QStringLiteral("OpenGL %1.%2 (%3) does not meet gpu-next minimum; falling back to legacy gpu "
                                        "(Dolby Vision Profile 5 tone-mapping is unavailable on legacy gpu).")
                             .arg(glInfo.majorVersion)
                             .arg(glInfo.minorVersion)
                             .arg(glInfo.isOpenGles ? QStringLiteral("GLES") : QStringLiteral("Desktop"));
        attempt = VideoRendererPreference::Gpu;
        qCWarning(lcMpvGl).noquote() << fallbackReason;
    }

    int err = 0;
    bool ok = createRenderContextWithRenderer(mpv, attempt, &err);
    if (!ok && attempt == VideoRendererPreference::GpuNext) {
        fallbackReason = QStringLiteral("gpu-next render context init failed (%1); falling back to legacy gpu "
                                        "(Dolby Vision Profile 5 tone-mapping is unavailable on legacy gpu).")
                             .arg(QString::fromUtf8(mpv_error_string(err)));
        qCWarning(lcMpvGl).noquote() << fallbackReason;
        attempt = VideoRendererPreference::Gpu;
        ok = createRenderContextWithRenderer(mpv, attempt, &err);
    }

    if (!ok) {
        qCCritical(lcMpvGl) << "failed to create libmpv OpenGL render context:" << mpv_error_string(err);
        next.activeRenderer = VideoRendererActive::None;
        next.contextCreationFailed = true;
        next.fallbackReason =
            QStringLiteral("Failed to create libmpv render context: %1").arg(QString::fromUtf8(mpv_error_string(err)));
        updateDiagnostics(next);
        emitFallbackIfNeeded(next.fallbackReason);
        return false;
    }

    next.activeRenderer =
        attempt == VideoRendererPreference::Gpu ? VideoRendererActive::Gpu : VideoRendererActive::GpuNext;
    next.fallbackReason = fallbackReason;
    if (attempt == VideoRendererPreference::Gpu && fallbackReason.isEmpty()) {
        next.fallbackReason =
            QStringLiteral("Legacy gpu renderer active (Dolby Vision Profile 5 tone-mapping is unavailable).");
    }

    qCInfo(lcMpvGl).noquote() << QStringLiteral("libmpv GL render context ready: renderer=%1 gl=%2 (%3) hwdec=%4")
                                     .arg(rendererName(next.activeRenderer), glInfo.version, glInfo.renderer,
                                          hwdecChain);

    updateDiagnostics(next);
    QMetaObject::invokeMethod(
        this,
        [this, hwdecChain, swRenderer]() {
            if (!m_recreateRequested.load(std::memory_order_acquire)) {
                emit hwdecPolicyDetected(hwdecChain, swRenderer);
            }
        },
        Qt::QueuedConnection);
    if (!fallbackReason.isEmpty()) {
        emitFallbackIfNeeded(fallbackReason);
    }
    return true;
}

void MpvGlRenderBackend::updateDiagnostics(const VideoBackendDiagnostics& next) {
    {
        const QMutexLocker lock(&m_stateMutex);
        m_diagnostics = next;
    }
    QMetaObject::invokeMethod(this, [this]() { emit diagnosticsChanged(); }, Qt::QueuedConnection);
}

void MpvGlRenderBackend::emitFallbackIfNeeded(const QString& reason) {
    bool shouldEmit = false;
    {
        const QMutexLocker lock(&m_stateMutex);
        if (m_lastFallbackReason != reason) {
            m_lastFallbackReason = reason;
            shouldEmit = true;
        }
    }
    if (shouldEmit) {
        QMetaObject::invokeMethod(
            this, [this, reason]() { emit rendererFallbackOccurred(reason); }, Qt::QueuedConnection);
    }
}

void MpvGlRenderBackend::onBeforeRenderPassRecording() {
    QQuickWindow* window = m_window.data();
    if (window == nullptr) {
        return;
    }

    mpv_handle* mpv = nullptr;
    {
        const QMutexLocker lock(&m_stateMutex);
        mpv = m_mpv;
    }

    const bool active = m_active.load(std::memory_order_acquire);
    const bool exposed =
        window->isExposed() && window->isVisible() && !window->windowStates().testFlag(Qt::WindowMinimized);
    if (!active || mpv == nullptr) {
        if (m_renderCtx != nullptr && m_callbackState->pendingUpdate.exchange(false, std::memory_order_acq_rel)) {
            mpv_render_context_update(m_renderCtx);
        }
        return;
    }

    const QRhiSwapChain* swapChain = window->swapChain();
    const QSize pixelSize = swapChain != nullptr ? swapChain->currentPixelSize() : QSize();
    if (!exposed || pixelSize.isEmpty()) {
        if (m_renderCtx != nullptr && m_callbackState->pendingUpdate.exchange(false, std::memory_order_acq_rel)) {
            const uint64_t updateFlags = mpv_render_context_update(m_renderCtx);
            if ((updateFlags & MPV_RENDER_UPDATE_FRAME) != 0U && QOpenGLContext::currentContext() != nullptr) {
                int skip = 1;
                int block = 0;
                mpv_render_param skipParams[] = {
                    {.type = MPV_RENDER_PARAM_SKIP_RENDERING, .data = &skip},
                    {.type = MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, .data = &block},
                    {.type = MPV_RENDER_PARAM_INVALID, .data = nullptr},
                };
                if (mpv_render_context_render(m_renderCtx, skipParams) >= 0) {
                    // libmpv expects completion feedback for a skipped frame too.
                    mpv_render_context_report_swap(m_renderCtx);
                    m_hiddenFramesSkipped.fetch_add(1, std::memory_order_relaxed);
                    m_swapReports.fetch_add(1, std::memory_order_relaxed);
                }
            }
        }
        return;
    }

    QOpenGLContext* glCtx = QOpenGLContext::currentContext();
    if (glCtx == nullptr || !glCtx->isValid()) {
        return;
    }
    updateGlContextConnection(glCtx);
    if (!ensureRenderContextOnRenderThread(mpv)) {
        return;
    }

    m_callbackState->pendingUpdate.store(false, std::memory_order_release);
    const uint64_t updateFlags = mpv_render_context_update(m_renderCtx);
    const bool hasNewFrame = (updateFlags & MPV_RENDER_UPDATE_FRAME) != 0U;

    window->beginExternalCommands();

    const int fboId = queryBoundFboId(m_glProcs.getIntegerv);
    const bool depthDirty = m_targetDepthDirty.exchange(false, std::memory_order_acq_rel);
    const int fmtRedBits = glCtx->format().redBufferSize();
    int targetDepth = m_targetDepthCache.depth;
    if (depthDirty || !m_targetDepthCache.valid || m_targetDepthCache.context != glCtx ||
        m_targetDepthCache.fboId != fboId || m_targetDepthCache.pixelSize != pixelSize ||
        m_targetDepthCache.fmtRedBits != fmtRedBits) {
        targetDepth = queryTargetBitDepth(glCtx, fboId, m_glProcs.getFbParam, m_glProcs.getError, fmtRedBits);
        m_targetDepthCache = {
            .context = glCtx,
            .fboId = fboId,
            .pixelSize = pixelSize,
            .fmtRedBits = fmtRedBits,
            .depth = targetDepth,
            .valid = true,
        };
    }
    mpv_opengl_fbo fbo {
        .fbo = fboId,
        .w = pixelSize.width(),
        .h = pixelSize.height(),
        .internal_format = 0,
    };
    int flipY = 1;
    int blockForTargetTime = 0;

    mpv_render_param params[] = {
        {.type = MPV_RENDER_PARAM_OPENGL_FBO, .data = &fbo},
        {.type = MPV_RENDER_PARAM_FLIP_Y, .data = &flipY},
        {.type = MPV_RENDER_PARAM_DEPTH, .data = &targetDepth},
        {.type = MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, .data = &blockForTargetTime},
        {.type = MPV_RENDER_PARAM_INVALID, .data = nullptr},
    };
    QQuickOpenGLUtils::resetOpenGLState();
    const int renderErr = mpv_render_context_render(m_renderCtx, params);

    window->endExternalCommands();
    countRender(hasNewFrame, renderErr >= 0);
    if (renderErr < 0) {
        if (m_lastRenderError != renderErr) {
            qCWarning(lcMpvGl) << "mpv_render_context_render failed:" << mpv_error_string(renderErr);
        }
        m_lastRenderError = renderErr;
        return;
    }
    m_lastRenderError = 0;
    if (hasNewFrame) {
        m_renderedNewFrame.store(true, std::memory_order_release);
    }

    bool sizeOrDepthChanged = false;
    {
        const QMutexLocker lock(&m_stateMutex);
        if (m_diagnostics.targetPixelSize != pixelSize || m_diagnostics.targetBitDepth != targetDepth) {
            m_diagnostics.targetPixelSize = pixelSize;
            m_diagnostics.targetBitDepth = targetDepth;
            sizeOrDepthChanged = true;
        }
    }
    if (sizeOrDepthChanged) {
        QMetaObject::invokeMethod(this, [this]() { emit diagnosticsChanged(); }, Qt::QueuedConnection);
    }
}

void MpvGlRenderBackend::onFrameSwapped() {
    if (m_renderCtx != nullptr && m_renderedNewFrame.exchange(false, std::memory_order_acq_rel)) {
        mpv_render_context_report_swap(m_renderCtx);
        m_swapReports.fetch_add(1, std::memory_order_relaxed);
    }
}

void MpvGlRenderBackend::onSceneGraphInvalidated() {
    destroyRenderContextOnRenderThread(true);
    updateGlContextConnection(nullptr);
}

std::unique_ptr<VideoRenderBackend> createVideoRenderBackend(QObject* parent) {
    return std::make_unique<MpvGlRenderBackend>(parent);
}

} // namespace stremio::qt
