#include "MpvD3D11RenderBackend.h"

#include <QLoggingCategory>
#include <QMetaObject>
#include <QMutexLocker>
#include <QQuickWindow>
#include <QSGRendererInterface>

#include <cstdint>
#include <utility>

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <d3d11.h>
#include <dxgi1_6.h>
#include <mpv/client.h>
#include <mpv/render.h>
#include <mpv/render_d3d11.h>
#include <rhi/qrhi.h>
#include <wrl/client.h>

namespace stremio::qt {

namespace {

using Microsoft::WRL::ComPtr;

Q_LOGGING_CATEGORY(lcMpvD3D11, "stremio.mpv.d3d11")

struct DxgiAdapterInfo {
    QString vendor;
    QString renderer;
    QString version;
    bool isSoftware = false;
};

QString vendorNameFromPciId(UINT vendorId) {
    switch (vendorId) {
        case 0x8086U:
            return QStringLiteral("Intel");
        case 0x10DEU:
            return QStringLiteral("NVIDIA");
        case 0x1002U:
        case 0x1022U:
            return QStringLiteral("AMD");
        case 0x1414U:
            return QStringLiteral("Microsoft");
        case 0x5143U:
            return QStringLiteral("Qualcomm");
        default:
            return QStringLiteral("0x%1").arg(
                QString::number(vendorId, 16).rightJustified(4, QLatin1Char('0')).toUpper());
    }
}

QString featureLevelString(D3D_FEATURE_LEVEL level) {
    switch (level) {
#ifdef D3D_FEATURE_LEVEL_12_2
        case D3D_FEATURE_LEVEL_12_2:
            return QStringLiteral("FL 12.2");
#endif
        case D3D_FEATURE_LEVEL_12_1:
            return QStringLiteral("FL 12.1");
        case D3D_FEATURE_LEVEL_12_0:
            return QStringLiteral("FL 12.0");
        case D3D_FEATURE_LEVEL_11_1:
            return QStringLiteral("FL 11.1");
        case D3D_FEATURE_LEVEL_11_0:
            return QStringLiteral("FL 11.0");
        case D3D_FEATURE_LEVEL_10_1:
            return QStringLiteral("FL 10.1");
        case D3D_FEATURE_LEVEL_10_0:
            return QStringLiteral("FL 10.0");
        case D3D_FEATURE_LEVEL_9_3:
            return QStringLiteral("FL 9.3");
        case D3D_FEATURE_LEVEL_9_2:
            return QStringLiteral("FL 9.2");
        case D3D_FEATURE_LEVEL_9_1:
            return QStringLiteral("FL 9.1");
        default:
            return QStringLiteral("unknown");
    }
}

DxgiAdapterInfo queryAdapterInfo(ID3D11Device* device) {
    DxgiAdapterInfo info;
    if (device == nullptr) {
        return info;
    }

    info.version = QStringLiteral("Direct3D 11 (%1)").arg(featureLevelString(device->GetFeatureLevel()));

    ComPtr<IDXGIDevice> dxgiDevice;
    if (FAILED(device->QueryInterface(IID_PPV_ARGS(&dxgiDevice))) || !dxgiDevice) {
        return info;
    }

    ComPtr<IDXGIAdapter> adapter;
    if (FAILED(dxgiDevice->GetAdapter(&adapter)) || !adapter) {
        return info;
    }

    ComPtr<IDXGIAdapter1> adapter1;
    if (SUCCEEDED(adapter.As(&adapter1)) && adapter1) {
        DXGI_ADAPTER_DESC1 desc1 {};
        if (SUCCEEDED(adapter1->GetDesc1(&desc1))) {
            info.vendor = vendorNameFromPciId(desc1.VendorId);
            info.renderer = QString::fromWCharArray(desc1.Description);
            info.isSoftware =
                ((desc1.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0U) || isSoftwareRenderer(info.vendor, info.renderer);
            return info;
        }
    }

    DXGI_ADAPTER_DESC desc {};
    if (SUCCEEDED(adapter->GetDesc(&desc))) {
        info.vendor = vendorNameFromPciId(desc.VendorId);
        info.renderer = QString::fromWCharArray(desc.Description);
        info.isSoftware = isSoftwareRenderer(info.vendor, info.renderer);
    }
    return info;
}

int dxgiFormatBitDepth(DXGI_FORMAT format) {
    switch (format) {
        case DXGI_FORMAT_R16G16B16A16_FLOAT:
            return 16;
        case DXGI_FORMAT_R10G10B10A2_UNORM:
            return 10;
        case DXGI_FORMAT_R8G8B8A8_UNORM:
        case DXGI_FORMAT_B8G8R8A8_UNORM:
        case DXGI_FORMAT_B8G8R8X8_UNORM:
            return 8;
        default:
            return 0;
    }
}

bool isSrgbDxgiFormat(DXGI_FORMAT format) {
    switch (format) {
        case DXGI_FORMAT_R8G8B8A8_UNORM_SRGB:
        case DXGI_FORMAT_B8G8R8A8_UNORM_SRGB:
        case DXGI_FORMAT_B8G8R8X8_UNORM_SRGB:
            return true;
        default:
            return false;
    }
}

const char* mpvRendererString(VideoRendererPreference renderer) {
    return renderer == VideoRendererPreference::Gpu ? MPV_RENDER_RENDERER_GPU : MPV_RENDER_RENDERER_GPU_NEXT;
}

} // namespace

MpvD3D11RenderBackend::MpvD3D11RenderBackend(QObject* parent)
    : VideoRenderBackend(parent)
    , m_callbackState(std::make_shared<UpdateCallbackState>()) { }

MpvD3D11RenderBackend::~MpvD3D11RenderBackend() {
    detachWindowImpl();
}

bool MpvD3D11RenderBackend::isAvailable() const {
    return true;
}

void MpvD3D11RenderBackend::attachWindow(QQuickWindow* window, mpv_handle* mpv) {
    if (m_window == window) {
        setMpvHandle(mpv);
        return;
    }
    detachWindow();
    if (window == nullptr) {
        return;
    }

    m_window = window;
    {
        const QMutexLocker lock(&m_stateMutex);
        m_mpv = mpv;
    }
    {
        const QMutexLocker lock(&m_callbackState->mutex);
        m_callbackState->window = window;
        m_callbackState->enabled.store(true, std::memory_order_release);
    }

    connect(window, &QQuickWindow::beforeRenderPassRecording, this, &MpvD3D11RenderBackend::onBeforeRenderPassRecording,
            Qt::DirectConnection);
    connect(window, &QQuickWindow::frameSwapped, this, &MpvD3D11RenderBackend::onFrameSwapped, Qt::DirectConnection);
    connect(window, &QQuickWindow::sceneGraphInvalidated, this, &MpvD3D11RenderBackend::onSceneGraphInvalidated,
            Qt::DirectConnection);
    connect(window, &QQuickWindow::sceneGraphError, this, &MpvD3D11RenderBackend::onSceneGraphError);
    connect(window, &QWindow::screenChanged, this, &MpvD3D11RenderBackend::onScreenChanged);
    updateScreenConnection(window->screen());
}

void MpvD3D11RenderBackend::setMpvHandle(mpv_handle* mpv) {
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

void MpvD3D11RenderBackend::detachWindow() {
    detachWindowImpl();
}

void MpvD3D11RenderBackend::detachWindowImpl() {
    {
        const QMutexLocker lock(&m_callbackState->mutex);
        m_callbackState->enabled.store(false, std::memory_order_release);
        m_callbackState->window.clear();
    }

    const bool hadWindow = (m_window != nullptr);
    if (hadWindow) {
        disconnect(m_window, nullptr, this, nullptr);
        m_window.clear();
    }
    updateScreenConnection(nullptr);

    {
        const QMutexLocker lock(&m_stateMutex);
        m_mpv = nullptr;
    }
    m_active.store(false, std::memory_order_release);
    m_renderedNewFrame.store(false, std::memory_order_release);
    m_boundDevice = nullptr;

    // Normal shutdown destroys Main.qml first, so sceneGraphInvalidated has
    // already freed m_renderCtx on the render thread. Only free here when the
    // window is already gone (render thread exited); otherwise clear the update
    // callback so we never touch the immediate context concurrently.
    if (m_renderCtx != nullptr) {
        mpv_render_context_set_update_callback(m_renderCtx, nullptr, nullptr);
        if (!hadWindow) {
            mpv_render_context_free(m_renderCtx);
            m_renderCtx = nullptr;
            m_renderCtxMpv = nullptr;
        } else {
            qCWarning(lcMpvD3D11)
                << "detachWindow called while render context and window are still alive; cleared update callback";
        }
    }
}

void MpvD3D11RenderBackend::setActive(bool active) {
    const bool previous = m_active.exchange(active, std::memory_order_acq_rel);
    if (previous != active && m_window != nullptr) {
        m_window->update();
    }
}

void MpvD3D11RenderBackend::setRendererPreference(VideoRendererPreference preference) {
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

void MpvD3D11RenderBackend::requestContextRecreate() {
    m_recreateRequested.store(true, std::memory_order_release);
    QQuickWindow* target = m_window.data();
    if (target != nullptr) {
        QMetaObject::invokeMethod(target, &QQuickWindow::update, Qt::QueuedConnection);
    }
}

VideoBackendDiagnostics MpvD3D11RenderBackend::diagnostics() const {
    const QMutexLocker lock(&m_stateMutex);
    return m_diagnostics;
}

double MpvD3D11RenderBackend::displayRefreshRate() const {
    const QMutexLocker lock(&m_stateMutex);
    return m_displayRefreshRate;
}

void MpvD3D11RenderBackend::onSceneGraphError(QQuickWindow::SceneGraphError error, const QString& message) {
    qCWarning(lcMpvD3D11).noquote() << QStringLiteral("scene graph error (%1): %2")
                                           .arg(static_cast<int>(error))
                                           .arg(sanitizeMediaTargetForLog(message));
    m_recreateRequested.store(true, std::memory_order_release);
    auto next = diagnostics();
    next.activeRenderer = VideoRendererActive::None;
    next.contextCreationFailed = true;
    next.fallbackReason = tr("Qt could not prepare the video output.");
    updateDiagnostics(next);
    emit contextInvalidated();
}

void MpvD3D11RenderBackend::onScreenChanged(QScreen* screen) {
    updateScreenConnection(screen);
}

void MpvD3D11RenderBackend::onRefreshRateChanged(qreal nextHz) {
    {
        const QMutexLocker lock(&m_stateMutex);
        m_displayRefreshRate = nextHz;
        m_diagnostics.displayRefreshRate = nextHz;
    }
    emit displayRefreshRateChanged(nextHz);
    emit diagnosticsChanged();
}

void MpvD3D11RenderBackend::updateScreenConnection(QScreen* screen) {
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
        connect(m_screen, &QScreen::refreshRateChanged, this, &MpvD3D11RenderBackend::onRefreshRateChanged);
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

void MpvD3D11RenderBackend::onMpvUpdate(void* ctx) {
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

void MpvD3D11RenderBackend::destroyRenderContextOnRenderThread(bool emitInvalidated) {
    if (m_renderCtx == nullptr) {
        return;
    }
    mpv_render_context_set_update_callback(m_renderCtx, nullptr, nullptr);
    mpv_render_context_free(m_renderCtx);
    m_renderCtx = nullptr;
    m_renderCtxMpv = nullptr;
    m_renderedNewFrame.store(false, std::memory_order_release);
    m_lastRenderError = 0;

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

bool MpvD3D11RenderBackend::createRenderContextWithRenderer(mpv_handle* mpv, ID3D11Device* d3dDevice,
                                                            VideoRendererPreference renderer, int* outError) {
    mpv_d3d11_init_params d3d11InitParams {};
    d3d11InitParams.device = d3dDevice;

    // Keep ADVANCED_CONTROL disabled (0) so libmpv never deadlocks Qt's
    // render thread on unexposed/hidden transitions or teardown.
    int advancedControl = 0;

    mpv_render_param params[] = {
        {.type = MPV_RENDER_PARAM_API_TYPE, .data = const_cast<char*>(MPV_RENDER_API_TYPE_D3D11)},
        {.type = MPV_RENDER_PARAM_D3D11_INIT_PARAMS, .data = &d3d11InitParams},
        {.type = MPV_RENDER_PARAM_RENDERER, .data = const_cast<char*>(mpvRendererString(renderer))},
        {.type = MPV_RENDER_PARAM_ADVANCED_CONTROL, .data = &advancedControl},
        {.type = MPV_RENDER_PARAM_INVALID, .data = nullptr},
    };

    const int err = mpv_render_context_create(&m_renderCtx, mpv, params);
    if (outError != nullptr) {
        *outError = err;
    }
    if (err < 0) {
        m_renderCtx = nullptr;
        return false;
    }

    m_renderCtxMpv = mpv;
    mpv_render_context_set_update_callback(m_renderCtx, &MpvD3D11RenderBackend::onMpvUpdate, m_callbackState.get());
    return true;
}

bool MpvD3D11RenderBackend::ensureRenderContextOnRenderThread(mpv_handle* mpv, ID3D11Device* d3dDevice) {
    if (m_renderCtx != nullptr && m_renderCtxMpv == mpv && !m_recreateRequested.load(std::memory_order_acquire)) {
        return true;
    }

    if (m_renderCtx != nullptr) {
        destroyRenderContextOnRenderThread(false);
    }
    m_recreateRequested.store(false, std::memory_order_release);

    if (mpv == nullptr || d3dDevice == nullptr) {
        return false;
    }

    const DxgiAdapterInfo adapterInfo = queryAdapterInfo(d3dDevice);
    const UINT creationFlags = d3dDevice->GetCreationFlags();
    const bool singleThreaded = (creationFlags & D3D11_CREATE_DEVICE_SINGLETHREADED) != 0U;
    QString hwdecChain = recommendedWindowsHwdecChain(adapterInfo.vendor, adapterInfo.renderer, adapterInfo.isSoftware);
    if (singleThreaded && hwdecChain != QLatin1String("no")) {
        // render_d3d11.h notes that single-threaded devices cannot enable
        // multithread protection for zero-copy d3d11va.
        hwdecChain = QStringLiteral("d3d11va-copy");
    }

    VideoRendererPreference requested = VideoRendererPreference::GpuNext;
    {
        const QMutexLocker lock(&m_stateMutex);
        requested = m_requestedRenderer;
    }

    VideoBackendDiagnostics next;
    next.requestedRenderer = requested;
    next.graphicsApi = QStringLiteral("Direct3D 11");
    next.glVendor = adapterInfo.vendor;
    next.glRenderer = adapterInfo.renderer;
    next.glVersion = adapterInfo.version;
    next.softwareRenderer = adapterInfo.isSoftware;
    next.hwdecChain = hwdecChain;
    next.displayRefreshRate = displayRefreshRate();

    QString fallbackReason;
    VideoRendererPreference attempt = requested;
    int err = 0;
    bool ok = createRenderContextWithRenderer(mpv, d3dDevice, attempt, &err);
    if (!ok && attempt == VideoRendererPreference::GpuNext) {
        fallbackReason = QStringLiteral("gpu-next D3D11 render context init failed (%1); falling back to legacy gpu "
                                        "(Dolby Vision Profile 5 tone-mapping is unavailable on legacy gpu).")
                             .arg(QString::fromUtf8(mpv_error_string(err)));
        qCWarning(lcMpvD3D11).noquote() << fallbackReason;
        attempt = VideoRendererPreference::Gpu;
        ok = createRenderContextWithRenderer(mpv, d3dDevice, attempt, &err);
    }

    if (!ok) {
        qCCritical(lcMpvD3D11) << "failed to create libmpv D3D11 render context:" << mpv_error_string(err);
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

    qCInfo(lcMpvD3D11).noquote()
        << QStringLiteral("libmpv D3D11 render context ready: renderer=%1 api=%2 adapter=%3 (%4) flags=0x%5 hwdec=%6")
               .arg(rendererName(next.activeRenderer), adapterInfo.version, adapterInfo.renderer, adapterInfo.vendor,
                    QString::number(creationFlags, 16), hwdecChain);

    updateDiagnostics(next);
    const bool swRenderer = adapterInfo.isSoftware;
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

void MpvD3D11RenderBackend::updateDiagnostics(const VideoBackendDiagnostics& next) {
    {
        const QMutexLocker lock(&m_stateMutex);
        m_diagnostics = next;
    }
    QMetaObject::invokeMethod(this, [this]() { emit diagnosticsChanged(); }, Qt::QueuedConnection);
}

void MpvD3D11RenderBackend::emitFallbackIfNeeded(const QString& reason) {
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

void MpvD3D11RenderBackend::onBeforeRenderPassRecording() {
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
    const QSize swapChainSize = swapChain != nullptr ? swapChain->currentPixelSize() : QSize();
    if (!exposed || swapChainSize.isEmpty()) {
        if (m_renderCtx != nullptr && m_callbackState->pendingUpdate.exchange(false, std::memory_order_acq_rel)) {
            const uint64_t updateFlags = mpv_render_context_update(m_renderCtx);
            if ((updateFlags & MPV_RENDER_UPDATE_FRAME) != 0U) {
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

    QSGRendererInterface* ri = window->rendererInterface();
    if (ri == nullptr || ri->graphicsApi() != QSGRendererInterface::Direct3D11) {
        return;
    }

    auto* d3dDevice = static_cast<ID3D11Device*>(ri->getResource(window, QSGRendererInterface::DeviceResource));
    auto* d3dContext =
        static_cast<ID3D11DeviceContext*>(ri->getResource(window, QSGRendererInterface::DeviceContextResource));
    if (d3dDevice == nullptr || d3dContext == nullptr) {
        return;
    }

    if (m_boundDevice != d3dDevice) {
        if (m_renderCtx != nullptr) {
            m_recreateRequested.store(true, std::memory_order_release);
        }
        m_boundDevice = d3dDevice;
        m_warnedUnsupportedTarget = false;
    }

    if (!ensureRenderContextOnRenderThread(mpv, d3dDevice)) {
        return;
    }

    m_callbackState->pendingUpdate.store(false, std::memory_order_release);
    const uint64_t updateFlags = mpv_render_context_update(m_renderCtx);
    const bool hasNewFrame = (updateFlags & MPV_RENDER_UPDATE_FRAME) != 0U;

    window->beginExternalCommands();

    ComPtr<ID3D11RenderTargetView> rtv;
    d3dContext->OMGetRenderTargets(1, rtv.GetAddressOf(), nullptr);
    if (!rtv) {
        window->endExternalCommands();
        return;
    }

    ComPtr<ID3D11Resource> res;
    rtv->GetResource(res.GetAddressOf());
    ComPtr<ID3D11Texture2D> tex;
    if (!res || FAILED(res.As(&tex)) || !tex) {
        window->endExternalCommands();
        return;
    }

    D3D11_TEXTURE2D_DESC desc {};
    tex->GetDesc(&desc);
    const bool targetValid = desc.SampleDesc.Count == 1U && desc.MipLevels == 1U && desc.ArraySize == 1U &&
                             (desc.BindFlags & D3D11_BIND_RENDER_TARGET) != 0U && desc.Usage == D3D11_USAGE_DEFAULT &&
                             !isSrgbDxgiFormat(desc.Format);
    if (!targetValid) {
        if (!m_warnedUnsupportedTarget) {
            m_warnedUnsupportedTarget = true;
            qCWarning(lcMpvD3D11).noquote()
                << QStringLiteral("unsupported D3D11 render target: %1x%2 fmt=%3 mips=%4 array=%5 samples=%6 "
                                  "usage=%7 bind=0x%8")
                       .arg(desc.Width)
                       .arg(desc.Height)
                       .arg(static_cast<unsigned int>(desc.Format))
                       .arg(desc.MipLevels)
                       .arg(desc.ArraySize)
                       .arg(desc.SampleDesc.Count)
                       .arg(static_cast<unsigned int>(desc.Usage))
                       .arg(desc.BindFlags, 0, 16);
        }
        window->endExternalCommands();
        return;
    }
    m_warnedUnsupportedTarget = false;

    // Reset Qt's cached pipeline stages (GS/HS/DS/etc.) before libmpv draws,
    // per include/mpv/render_d3d11.h.
    d3dContext->ClearState();

    mpv_d3d11_fbo fbo {
        .tex = tex.Get(),
    };
    int flipY = 0;
    int blockForTargetTime = 0;
    mpv_render_param params[] = {
        {.type = MPV_RENDER_PARAM_D3D11_FBO, .data = &fbo},
        {.type = MPV_RENDER_PARAM_FLIP_Y, .data = &flipY},
        {.type = MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, .data = &blockForTargetTime},
        {.type = MPV_RENDER_PARAM_INVALID, .data = nullptr},
    };
    const int renderErr = mpv_render_context_render(m_renderCtx, params);

    tex.Reset();
    res.Reset();
    rtv.Reset();

    d3dContext->ClearState();
    window->endExternalCommands();

    countRender(hasNewFrame, renderErr >= 0);
    if (renderErr < 0) {
        if (m_lastRenderError != renderErr) {
            m_lastRenderError = renderErr;
            qCWarning(lcMpvD3D11) << "mpv_render_context_render failed:" << mpv_error_string(renderErr);
        }
    } else {
        m_lastRenderError = 0;
        if (hasNewFrame) {
            m_renderedNewFrame.store(true, std::memory_order_release);
        }
    }

    const QSize pixelSize(static_cast<int>(desc.Width), static_cast<int>(desc.Height));
    const int targetDepth = dxgiFormatBitDepth(desc.Format);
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

void MpvD3D11RenderBackend::onFrameSwapped() {
    if (m_renderCtx != nullptr && m_renderedNewFrame.exchange(false, std::memory_order_acq_rel)) {
        mpv_render_context_report_swap(m_renderCtx);
        m_swapReports.fetch_add(1, std::memory_order_relaxed);
    }
}

void MpvD3D11RenderBackend::onSceneGraphInvalidated() {
    destroyRenderContextOnRenderThread(true);
    m_boundDevice = nullptr;
    m_warnedUnsupportedTarget = false;
}

std::unique_ptr<VideoRenderBackend> createVideoRenderBackend(QObject* parent) {
    return std::make_unique<MpvD3D11RenderBackend>(parent);
}

} // namespace stremio::qt
