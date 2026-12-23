#pragma once

#include "VideoRenderBackend.h"

#include <QMutex>
#include <QPointer>
#include <QQuickWindow>
#include <QScreen>

#include <atomic>
#include <memory>

struct ID3D11Device;
struct mpv_render_context;

namespace stremio::qt {

class MpvD3D11RenderBackend : public VideoRenderBackend {
    Q_OBJECT

public:
    explicit MpvD3D11RenderBackend(QObject* parent = nullptr);
    ~MpvD3D11RenderBackend() override;

    Q_DISABLE_COPY_MOVE(MpvD3D11RenderBackend)

    bool isAvailable() const override;
    void attachWindow(QQuickWindow* window, mpv_handle* mpv) override;
    void setMpvHandle(mpv_handle* mpv) override;
    void detachWindow() override;
    void setActive(bool active) override;
    void setRendererPreference(VideoRendererPreference preference) override;
    void requestContextRecreate() override;
    VideoBackendDiagnostics diagnostics() const override;
    double displayRefreshRate() const override;

private:
    struct UpdateCallbackState {
        QMutex mutex;
        QPointer<QQuickWindow> window;
        std::atomic<bool> enabled {false};
        std::atomic<bool> pendingUpdate {false};
    };

    void onBeforeRenderPassRecording();
    void onFrameSwapped();
    void onSceneGraphInvalidated();
    void onSceneGraphError(QQuickWindow::SceneGraphError error, const QString& message);
    void onScreenChanged(QScreen* screen);
    void onRefreshRateChanged(qreal nextHz);
    void detachWindowImpl();
    void updateScreenConnection(QScreen* screen);
    void destroyRenderContextOnRenderThread(bool emitInvalidated);
    bool ensureRenderContextOnRenderThread(mpv_handle* mpv, ID3D11Device* d3dDevice);
    bool createRenderContextWithRenderer(mpv_handle* mpv, ID3D11Device* d3dDevice, VideoRendererPreference renderer,
                                         int* outError);
    void updateDiagnostics(const VideoBackendDiagnostics& next);
    void emitFallbackIfNeeded(const QString& reason);

    static void onMpvUpdate(void* ctx);

    QPointer<QQuickWindow> m_window;
    QPointer<QScreen> m_screen;
    std::shared_ptr<UpdateCallbackState> m_callbackState;

    mutable QMutex m_stateMutex;
    mpv_handle* m_mpv = nullptr;
    VideoBackendDiagnostics m_diagnostics;
    VideoRendererPreference m_requestedRenderer = VideoRendererPreference::GpuNext;
    double m_displayRefreshRate = 0.0;
    QString m_lastFallbackReason;

    std::atomic<bool> m_active {false};
    std::atomic<bool> m_recreateRequested {false};
    std::atomic<bool> m_renderedNewFrame {false};

    // Accessed exclusively on Qt's scene-graph render thread (non-owning;
    // libmpv AddRefs the device inside mpv_render_context_create).
    ID3D11Device* m_boundDevice = nullptr;
    mpv_render_context* m_renderCtx = nullptr;
    mpv_handle* m_renderCtxMpv = nullptr;
    bool m_warnedUnsupportedTarget = false;
    int m_lastRenderError = 0;
};

} // namespace stremio::qt
