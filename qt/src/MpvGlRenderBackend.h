#pragma once

#include "VideoRenderBackend.h"

#include <QMutex>
#include <QOpenGLContext>
#include <QPointer>
#include <QQuickWindow>
#include <QScreen>
#include <QSize>

#include <atomic>
#include <memory>

struct mpv_render_context;

namespace stremio::qt {

class MpvGlRenderBackend : public VideoRenderBackend {
    Q_OBJECT

public:
    explicit MpvGlRenderBackend(QObject* parent = nullptr);
    ~MpvGlRenderBackend() override;

    Q_DISABLE_COPY_MOVE(MpvGlRenderBackend)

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
    void onGlContextAboutToBeDestroyed();
    void onScreenChanged(QScreen* screen);
    void onRefreshRateChanged(qreal nextHz);
    void detachWindowImpl();
    void updateScreenConnection(QScreen* screen);
    void updateGlContextConnection(QOpenGLContext* glCtx);
    void destroyRenderContextOnRenderThread(bool emitInvalidated);
    bool ensureRenderContextOnRenderThread(mpv_handle* mpv);
    bool createRenderContextWithRenderer(mpv_handle* mpv, VideoRendererPreference renderer, int* outError);
    void updateDiagnostics(const VideoBackendDiagnostics& next);
    void emitFallbackIfNeeded(const QString& reason);

    static void* getProcAddress(void* ctx, const char* name);
    static void onMpvUpdate(void* ctx);

    QPointer<QQuickWindow> m_window;
    QPointer<QScreen> m_screen;
    std::shared_ptr<UpdateCallbackState> m_callbackState;

    mutable QMutex m_stateMutex;
    mpv_handle* m_mpv = nullptr;
    void* m_waylandDisplay = nullptr;
    void* m_x11Display = nullptr;
    VideoBackendDiagnostics m_diagnostics;
    VideoRendererPreference m_requestedRenderer = VideoRendererPreference::GpuNext;
    double m_displayRefreshRate = 0.0;
    QString m_lastFallbackReason;

    struct GlProcTable {
        using GetIntegervFn = void (*)(unsigned int, int*);
        using GetFbAttachmentParamFn = void (*)(unsigned int, unsigned int, unsigned int, int*);
        using GetErrorFn = unsigned int (*)();

        GetIntegervFn getIntegerv = nullptr;
        GetFbAttachmentParamFn getFbParam = nullptr;
        GetErrorFn getError = nullptr;
    };

    struct TargetDepthCache {
        QOpenGLContext* context = nullptr;
        int fboId = -1;
        QSize pixelSize;
        int fmtRedBits = -1;
        int depth = 8;
        bool valid = false;
    };

    std::atomic<bool> m_active {false};
    std::atomic<bool> m_recreateRequested {false};
    std::atomic<bool> m_renderedNewFrame {false};
    int m_lastRenderError = 0;
    std::atomic<bool> m_targetDepthDirty {true};

    // Accessed exclusively on Qt's scene-graph render thread.
    QPointer<QOpenGLContext> m_boundGlContext;
    GlProcTable m_glProcs;
    TargetDepthCache m_targetDepthCache;
    mpv_render_context* m_renderCtx = nullptr;
    mpv_handle* m_renderCtxMpv = nullptr;
};

} // namespace stremio::qt
