#include "VideoRenderBackend.h"

namespace stremio::qt {

namespace {

class NullVideoRenderBackend : public VideoRenderBackend {
public:
    explicit NullVideoRenderBackend(QObject* parent = nullptr)
        : VideoRenderBackend(parent) { }

    bool isAvailable() const override { return false; }

    void attachWindow(QQuickWindow* /*window*/, mpv_handle* /*mpv*/) override { }

    void setMpvHandle(mpv_handle* /*mpv*/) override { }

    void detachWindow() override { }

    void setActive(bool /*active*/) override { }

    void setRendererPreference(VideoRendererPreference /*preference*/) override { }

    void requestContextRecreate() override { }

    VideoBackendDiagnostics diagnostics() const override { return {}; }

    double displayRefreshRate() const override { return 0.0; }
};

} // namespace

std::unique_ptr<VideoRenderBackend> createVideoRenderBackend(QObject* parent) {
    return std::make_unique<NullVideoRenderBackend>(parent);
}

} // namespace stremio::qt
