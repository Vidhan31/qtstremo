#include "BridgeClient.h"
#include "MpvPlayerController.h"
#include "ProfilePickerController.h"
#include "StremioImageProvider.h"
#include "WindowFocusFilter.h"
#include "qt_bridge_cxx/lib.h"

#include <QFont>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickGraphicsDevice>
#include <QQuickWindow>
#include <QSGRendererInterface>
#include <QScopedPointer>
#include <QSocketNotifier>
#include <QSurfaceFormat>
#include <QUrl>
#include <QtQml/QQmlExtensionPlugin>

#include <clocale>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <exception>
#if defined(Q_OS_UNIX)
#include <csignal>

#include <sys/socket.h>
#include <unistd.h>
#elif defined(Q_OS_WIN)
#include <atomic>
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <dxgi1_6.h>
#include <windows.h>
#include <wrl/client.h>
#endif

Q_IMPORT_QML_PLUGIN(StremioPlugin)

using namespace Qt::StringLiterals;

namespace {

Q_LOGGING_CATEGORY(lcMain, "stremio.main")

// Drop `image://stremio/b64/` payloads (base64 image bytes, possibly
// with query credentials attached) before forwarding, retaining the
// prefix so the log still shows an image load failed. All other tokens
// keep flowing to the Rust-side sanitizer, which applies the shared
// URL/path policy.
QString sanitizeQtMessage(const QString& message) {
    QString sanitized = message;
    const QString prefix = QStringLiteral("image://stremio/b64/");
    qsizetype searchFrom = 0;
    qsizetype index = -1;
    while ((index = sanitized.indexOf(prefix, searchFrom)) >= 0) {
        const qsizetype payloadStart = index + prefix.size();
        qsizetype payloadEnd = payloadStart;
        while (payloadEnd < sanitized.size() && !sanitized.at(payloadEnd).isSpace()) {
            ++payloadEnd;
        }
        while (payloadEnd > payloadStart) {
            const QChar last = sanitized.at(payloadEnd - 1);
            if (last == QLatin1Char(',') || last == QLatin1Char(';') || last == QLatin1Char(':') ||
                last == QLatin1Char(')') || last == QLatin1Char(']') || last == QLatin1Char('}') ||
                last == QLatin1Char('"') || last == QLatin1Char('\'')) {
                --payloadEnd;
            } else {
                break;
            }
        }
        if (payloadEnd > payloadStart) {
            sanitized.replace(payloadStart, payloadEnd - payloadStart, QStringLiteral("<redacted>"));
        }
        searchFrom = payloadStart + 10;
    }
    return sanitized;
}

// Single sink: every Qt/QML message is forwarded into the Rust tracing
// pipeline (stderr + stremio.log) instead of Qt's default stderr-only
// handler. Sanitization (URL queries, credentials, local paths, image
// payloads) happens C++-side above and again Rust-side. For QtFatalMsg
// the Rust forwarder appends the record to stremio.log synchronously
// before returning, because std::abort() below skips guard destruction
// and the non-blocking writer may never drain.
void loggingMessageHandler(QtMsgType type, const QMessageLogContext& context, const QString& message) {
    stremio::bridge::log_from_qt(static_cast<std::int32_t>(type),
                                 context.category != nullptr ? context.category : "default",
                                 sanitizeQtMessage(message).toStdString());
    if (type == QtFatalMsg) {
        std::abort();
    }
}

// Seed QT_LOGGING_RULES from STREMIO_LOG/RUST_LOG for `stremio.*`
// categories when the user did not set QT_LOGGING_RULES explicitly, so
// one spec controls both stacks (targets use `::`, categories use `.`).
void seedQtLoggingRulesFromEnv() {
    if (!qEnvironmentVariableIsEmpty("QT_LOGGING_RULES")) {
        return;
    }
    QString spec = qEnvironmentVariable("STREMIO_LOG");
    if (spec.isEmpty()) {
        spec = qEnvironmentVariable("RUST_LOG");
    }
    if (spec.isEmpty()) {
        return;
    }
    // Expand one Rust level threshold into valid Qt Boolean rules: one
    // `<pattern>.<type>=true|false` rule per Qt message type at or above
    // the threshold (false below it), e.g. `stremio.*.debug=true`.
    const auto rulesForLevel = [](const QString& pattern, const QString& rawLevel) {
        QString level = rawLevel.trimmed().toLower();
        const qsizetype spanStart = level.indexOf(QLatin1Char('['));
        if (spanStart >= 0) {
            level = level.left(spanStart).trimmed();
        }
        struct TypeRule {
            const char* type;
            int severity; // debug=0 info=1 warning=2 critical=3
        };
        const TypeRule types[] = {{"debug", 0}, {"info", 1}, {"warning", 2}, {"critical", 3}};
        int threshold = 1; // info: the historical default for unknown levels
        if (level == QLatin1String("off")) {
            threshold = 4;
        } else if (level == QLatin1String("error")) {
            threshold = 3;
        } else if (level == QLatin1String("warn") || level == QLatin1String("warning")) {
            threshold = 2;
        } else if (level == QLatin1String("debug") || level == QLatin1String("trace")) {
            threshold = 0;
        }
        QStringList expanded;
        for (const TypeRule& type : types) {
            expanded << QStringLiteral("%1.%2=%3")
                            .arg(pattern, QLatin1String(type.type),
                                 type.severity >= threshold ? QStringLiteral("true") : QStringLiteral("false"));
        }
        return expanded;
    };
    QStringList rules;
    for (const QString& directive : spec.split(QLatin1Char(','))) {
        const QString trimmed = directive.trimmed();
        if (trimmed.isEmpty()) {
            continue;
        }
        const qsizetype eq = trimmed.indexOf(QLatin1Char('='));
        if (eq > 0) {
            const QString target = trimmed.left(eq).replace(QStringLiteral("::"), QStringLiteral("."));
            if (target.startsWith(QStringLiteral("stremio"))) {
                rules << rulesForLevel(target, trimmed.mid(eq + 1));
            }
        } else {
            rules << rulesForLevel(QStringLiteral("stremio.*"), trimmed);
        }
    }
    if (!rules.isEmpty()) {
        // Newline-separated: the form setFilterRules parses as separate
        // rules, later rules overriding earlier category restrictions.
        QLoggingCategory::setFilterRules(rules.join(QLatin1Char('\n')));
    }
}

} // namespace

#if defined(Q_OS_UNIX)
namespace {

int g_sigFd[2] = {-1, -1};

void unixSignalHandler(int /*sig*/) {
    const char byte = 1;
    if (g_sigFd[0] >= 0) {
        const auto written = ::write(g_sigFd[0], &byte, sizeof(byte));
        (void)written;
    }
}

void installUnixSignalHandlers(QCoreApplication& app) {
    if (::socketpair(AF_UNIX, SOCK_STREAM, 0, g_sigFd) != 0) {
        qCWarning(lcMain) << "socketpair failed; SIGINT/SIGTERM handling unavailable";
        return;
    }
    auto* notifier = new QSocketNotifier(g_sigFd[1], QSocketNotifier::Read, &app);
    QObject::connect(notifier, &QSocketNotifier::activated, &app, [&app, notifier]() {
        notifier->setEnabled(false);
        char byte = 0;
        const auto bytesRead = ::read(g_sigFd[1], &byte, sizeof(byte));
        (void)bytesRead;
        app.quit();
        notifier->setEnabled(true);
    });

    struct sigaction sa {};
    sa.sa_handler = unixSignalHandler;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = SA_RESTART;
    if (::sigaction(SIGINT, &sa, nullptr) != 0) {
        qCWarning(lcMain) << "sigaction(SIGINT) failed; graceful Ctrl-C shutdown unavailable";
    }
    if (::sigaction(SIGTERM, &sa, nullptr) != 0) {
        qCWarning(lcMain) << "sigaction(SIGTERM) failed; graceful termination handling unavailable";
    }
}

} // namespace
#elif defined(Q_OS_WIN)
namespace {

std::atomic<QCoreApplication*> g_winApp {nullptr};

BOOL WINAPI windowsCtrlHandler(DWORD ctrlType) {
    switch (ctrlType) {
        case CTRL_C_EVENT:
        case CTRL_BREAK_EVENT:
        case CTRL_CLOSE_EVENT:
        case CTRL_LOGOFF_EVENT:
        case CTRL_SHUTDOWN_EVENT:
            if (auto* app = g_winApp.load(std::memory_order_acquire)) {
                QMetaObject::invokeMethod(app, &QCoreApplication::quit, Qt::QueuedConnection);
                return TRUE;
            }
            return FALSE;
        default:
            return FALSE;
    }
}

void installWindowsCtrlHandler(QCoreApplication& app) {
    g_winApp.store(&app, std::memory_order_release);
    ::SetConsoleCtrlHandler(windowsCtrlHandler, TRUE);
}

void uninstallWindowsCtrlHandler() {
    g_winApp.store(nullptr, std::memory_order_release);
    ::SetConsoleCtrlHandler(windowsCtrlHandler, FALSE);
}

void selectLowPowerDxgiAdapter(QQuickWindow* window) {
    if (window == nullptr) {
        return;
    }
    using Microsoft::WRL::ComPtr;
    ComPtr<IDXGIFactory1> factory1;
    if (FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory1))) || !factory1) {
        return;
    }
    ComPtr<IDXGIFactory6> factory6;
    if (FAILED(factory1.As(&factory6)) || !factory6) {
        return;
    }
    for (UINT idx = 0;; ++idx) {
        ComPtr<IDXGIAdapter1> adapter;
        const HRESULT hr =
            factory6->EnumAdapterByGpuPreference(idx, DXGI_GPU_PREFERENCE_MINIMUM_POWER, IID_PPV_ARGS(&adapter));
        if (hr == DXGI_ERROR_NOT_FOUND || FAILED(hr) || !adapter) {
            break;
        }
        DXGI_ADAPTER_DESC1 desc {};
        if (SUCCEEDED(adapter->GetDesc1(&desc)) && (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0U) {
            qCInfo(lcMain).noquote() << QStringLiteral("preferring low-power DXGI adapter: %1")
                                            .arg(QString::fromWCharArray(desc.Description));
            window->setGraphicsDevice(QQuickGraphicsDevice::fromAdapter(
                static_cast<quint32>(desc.AdapterLuid.LowPart), static_cast<qint32>(desc.AdapterLuid.HighPart)));
            return;
        }
    }
}

} // namespace
#endif

#ifndef STREMIO_QT_VERSION
#define STREMIO_QT_VERSION "0.0.0-dev"
#endif

int main(int argc, char* argv[]) {
#if defined(Q_OS_UNIX)
    // A C++ host binary does not inherit Rust std::rt's SIGPIPE suppression;
    // ignoring SIGPIPE ensures client disconnects (e.g., mpv seeking on the
    // embedded stream-server or libtorrent peer resets) return EPIPE instead
    // of terminating the process with exit code 141.
    std::signal(SIGPIPE, SIG_IGN);
#endif
    try {
        if (stremio::bridge::run_crash_reporter_from_args()) {
            return 0;
        }
    } catch (const std::exception& error) {
        std::fprintf(stderr, "failed to run crash reporter: %s\n", error.what());
        return 1;
    }

    // Single-instance arbitration BEFORE opening/rotating the shared
    // log: a secondary launch must forward its command to the primary
    // and exit without rotating or truncating the primary's stremio.log
    // out from under its writer. The primary result is stored in the
    // bridge and reused by start_session instead of acquiring again.
    try {
        if (stremio::bridge::acquire_instance_early()) {
            return 0;
        }
    } catch (const std::exception& error) {
        std::fprintf(stderr, "failed to acquire single instance early: %s\n", error.what());
    }

    // Logging before QGuiApplication/QML load: the worst startup failures
    // (plugin errors, QML load errors) must land in stremio.log, not only
    // on a stderr nobody sees in a GUI launch. Idempotent: start_session
    // reuses these guards.
    try {
        stremio::bridge::init_logging_early();
    } catch (const std::exception& error) {
        std::fprintf(stderr, "failed to initialize logging early: %s\n", error.what());
    }
    qInstallMessageHandler(loggingMessageHandler);
    seedQtLoggingRulesFromEnv();

#if defined(Q_OS_LINUX)
    if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM") && !qEnvironmentVariableIsEmpty("WAYLAND_DISPLAY")) {
        qputenv("QT_QPA_PLATFORM", "wayland");
    }
#endif

    // Qt 6.6+ sets Flickable's default wheel deceleration to 15000 px/s^2,
    // which kills momentum and makes mouse-wheel scrolling feel heavy on tall
    // content. Lower it unless the user explicitly configured it.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_FLICKABLE_WHEEL_DECELERATION")) {
        qputenv("QT_QUICK_FLICKABLE_WHEEL_DECELERATION", "5000");
    }

#if defined(Q_OS_WIN)
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Direct3D11);
#elif defined(Q_OS_LINUX) || defined(Q_OS_MACOS)
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
#endif

#if defined(Q_OS_LINUX) || defined(Q_OS_WIN)
    // Keep the backbuffer strictly opaque (alphaBufferSize=0) so Wayland
    // qualifies for Direct Scanout and Windows D3D11 stays on a non-DirectComp
    // flip-discard swapchain eligible for Hardware Independent Flip.
    QSurfaceFormat surfaceFormat = QSurfaceFormat::defaultFormat();
    surfaceFormat.setAlphaBufferSize(0);
#if defined(Q_OS_WIN)
    surfaceFormat.setSamples(1);
#endif
    QSurfaceFormat::setDefaultFormat(surfaceFormat);
#endif

    QGuiApplication app(argc, argv);
    std::setlocale(LC_NUMERIC, "C");
#if defined(Q_OS_UNIX)
    installUnixSignalHandlers(app);
#elif defined(Q_OS_WIN)
    installWindowsCtrlHandler(app);
#endif

    QGuiApplication::setApplicationName(u"Stremio"_s);
    QGuiApplication::setApplicationVersion(u"" STREMIO_QT_VERSION ""_s);
    QGuiApplication::setOrganizationName(u"Stremio"_s);
    QGuiApplication::setOrganizationDomain(u"stremio.com"_s);
    QGuiApplication::setDesktopFileName(u"com.stremio.StremioNative"_s);
    QGuiApplication::setQuitOnLastWindowClosed(true);
    QGuiApplication::setWindowIcon(QIcon(u":/qt/qml/Stremio/assets/images/app_icon.png"_s));

    const int fontId = QFontDatabase::addApplicationFont(u":/qt/qml/Stremio/assets/fonts/PlusJakartaSans.ttf"_s);
    if (fontId >= 0) {
        const QStringList families = QFontDatabase::applicationFontFamilies(fontId);
        if (!families.isEmpty()) {
            QFont defaultFont = QGuiApplication::font();
            defaultFont.setFamily(families.constFirst());
            QGuiApplication::setFont(defaultFont);
        } else {
            qCWarning(lcMain) << "bundled application font registered without any family";
        }
    } else {
        qCWarning(lcMain) << "failed to load bundled application font; falling back to the system font";
    }

    QQmlEngine engine;
    QObject::connect(&engine, &QQmlEngine::quit, &app, &QCoreApplication::quit);
    QObject::connect(&engine, &QQmlEngine::exit, &app, &QCoreApplication::exit);

    auto* imageProvider = stremio::qt::registerStremioImageProviders(engine);
    auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(u"Stremio"_s, u"BridgeClient"_s);
    auto* player = engine.singletonInstance<stremio::qt::MpvPlayerController*>(u"Stremio"_s, u"MpvPlayerController"_s);
    if (bridge == nullptr) {
        qCWarning(lcMain) << "BridgeClient singleton unavailable; session features are disabled";
    }
    if (imageProvider == nullptr) {
        qCWarning(lcMain) << "image provider unavailable; remote images will not load";
    }

    int exitCode = 0;
    {
        QQmlComponent mainComponent(&engine, QUrl(u"qrc:/qt/qml/Stremio/Main.qml"_s));
        if (mainComponent.isError()) {
            for (const auto& error : mainComponent.errors()) {
                qCCritical(lcMain).noquote() << error.toString();
            }
            stremio::bridge::finalize_logger_guards();
            return 1;
        }
        // Create in two phases so Windows can select the low-power DXGI adapter
        // before Main.qml's `visible: true` initializes the scene graph.
        const QScopedPointer<QObject> mainRoot(mainComponent.beginCreate(engine.rootContext()));
        auto* mainWindow = qobject_cast<QQuickWindow*>(mainRoot.data());
        if (mainWindow == nullptr) {
            if (mainComponent.isError()) {
                for (const auto& error : mainComponent.errors()) {
                    qCCritical(lcMain).noquote() << error.toString();
                }
            } else {
                qCCritical(lcMain) << "Main.qml root item is not a QQuickWindow";
            }
            stremio::bridge::finalize_logger_guards();
            return 1;
        }
#if defined(Q_OS_WIN)
        selectLowPowerDxgiAdapter(mainWindow);
#endif
        mainComponent.completeCreate();
        if (mainComponent.isError()) {
            for (const auto& error : mainComponent.errors()) {
                qCCritical(lcMain).noquote() << error.toString();
            }
            stremio::bridge::finalize_logger_guards();
            return 1;
        }
        new stremio::qt::WindowFocusFilter(mainWindow);
        if (player != nullptr) {
            player->attachWindow(mainWindow);
            player->attachBridge(bridge);
        }
        if (bridge != nullptr) {
            QObject::connect(bridge, &stremio::qt::BridgeClient::showWindowRequested, mainWindow, [mainWindow]() {
                mainWindow->show();
                mainWindow->raise();
                mainWindow->requestActivate();
            });
        }
        exitCode = QGuiApplication::exec();
    }

    // Tear down AppSession strictly after Main window, Qt's render thread,
    // and libmpv exit. sceneGraphInvalidated has already freed the render
    // context on the render thread when mainRoot left scope above.
#if defined(Q_OS_WIN)
    uninstallWindowsCtrlHandler();
#endif
    if (player != nullptr) {
        player->shutdown();
    }
    if (imageProvider != nullptr) {
        imageProvider->detach();
    }
    if (bridge != nullptr) {
        // Forward activity still held by the picker's throttle timer so
        // the Rust shutdown flush persists the latest input, not a stale
        // tick. The flush is a no-op while locked, preserving the expired
        // timestamp unchanged.
        if (auto* picker = engine.singletonInstance<stremio::qt::ProfilePickerController*>(
                u"Stremio"_s, u"ProfilePickerController"_s)) {
            picker->flushPendingActivity();
        }
        bridge->shutdownSession();
    }
    stremio::bridge::finalize_logger_guards();

    return exitCode;
}
