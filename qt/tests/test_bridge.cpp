#include "AddonListModel.h"
#include "AddonsController.h"
#include "AuthController.h"
#include "BoardCatalogListModel.h"
#include "BoardController.h"
#include "BoardSectionModel.h"
#include "BridgeClient.h"
#include "CalendarController.h"
#include "ContentSettingsController.h"
#include "ContentSettingsModel.h"
#include "DetailsController.h"
#include "DiscoverController.h"
#include "LibraryController.h"
#include "MediaCardListModel.h"
#include "MpvPlayerController.h"
#include "NavigationState.h"
#include "ProfilePickerController.h"
#include "SearchController.h"
#include "SettingsController.h"
#include "SpotlightListModel.h"
#include "StremioIconProvider.h"
#include "StremioImageProvider.h"
#include "ThemeHelper.h"
#include "WindowFocusFilter.h"
#include "qt_bridge_cxx/lib.h"

#include <QAbstractItemModelTester>
#include <QAccessibilityHints>
#include <QBuffer>
#include <QColor>
#include <QDir>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QMutexLocker>
#include <QPointingDevice>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQmlExtensionPlugin>
#include <QQmlIncubationController>
#include <QQuickItem>
#include <QQuickTextureFactory>
#include <QQuickWindow>
#include <QScopedPointer>
#include <QSignalSpy>
#include <QStyleHints>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QUrl>
#include <QUrlQuery>
#include <QWheelEvent>
#include <QtTest/QTest>
#if STREMIO_HAS_LIBMPV
#include <mpv/client.h>
#endif

#include <algorithm>
#include <climits>
#include <clocale>
#include <cstdio>
#include <exception>
#include <functional>
#include <limits>
#include <memory>
#include <thread>

Q_IMPORT_QML_PLUGIN(StremioPlugin)

namespace {

QQuickWindow* createMainWindow(QQmlEngine& engine, QScopedPointer<QObject>& owner) {
    QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/Main.qml")));
    if (!component.isReady()) {
        qWarning().noquote() << component.errorString();
        return nullptr;
    }
    owner.reset(component.create());
    return qobject_cast<QQuickWindow*>(owner.data());
}

// Decodes an `image://stremio/b64/...` source back to the URL it
// wraps, so tests can assert which picture was chosen without
// re-deriving the encoding.
QString decodedMediaImageSource(const QString& source) {
    const QString encoded = source.section(QStringLiteral("/b64/"), 1);
    return QString::fromUtf8(
        QByteArray::fromBase64(encoded.toLatin1(), QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
}

} // namespace

class BridgeSmokeTest final : public QObject {
    Q_OBJECT

private slots:
    void initTestCase() {
        std::setlocale(LC_NUMERIC, "C");
        // Keep the test suite off the developer's OS keyring so booting a
        // throwaway session never overwrites or deletes real credentials.
        QVERIFY(qputenv("STREMIO_CREDENTIAL_STORE", QByteArrayLiteral("memory")));
    }

    void themeHelperCappedLogicalSizeCapsPhysicalRequest() {
        stremio::qt::ThemeHelper helper;
        // Qt multiplies sourceSize by the device pixel ratio once for
        // image:// URLs, so the helper returns logical sizes and only
        // shrinks them when logical * dpr would exceed the physical cap.
        QCOMPARE(helper.cappedLogicalSize(100, 1.0), 100);
        QCOMPARE(helper.cappedLogicalSize(100, 2.0), 100);
        QCOMPARE(helper.cappedLogicalSize(100, 2.0, 512), 100);
        // 400 logical at 2x would request 800 physical; cap holds it to 512.
        QCOMPARE(helper.cappedLogicalSize(400, 2.0, 512), 256);
        // Ratio clamped to 3.0 for the cap computation.
        QCOMPARE(helper.cappedLogicalSize(400, 3.0, 512), 170);
        QCOMPARE(helper.cappedLogicalSize(400, 4.0, 512), 170);
        // Ratio clamped to 1.0 at the low end.
        QCOMPARE(helper.cappedLogicalSize(400, 0.5, 512), 400);
        // Degenerate sizes still yield a usable 1px request.
        QCOMPARE(helper.cappedLogicalSize(0, 2.0, 512), 1);
    }

    void themeHelperMirrorsOsAccessibilityHintsAndAnnouncesSafely() {
        // Expected values come from the OS hints exposed by Qt, not from
        // ThemeHelper itself: a hardcoded `false` mirror fails this test
        // whenever the platform requests reduced motion / high contrast.
        QVERIFY(QGuiApplication::instance() != nullptr);
        QVERIFY(QGuiApplication::styleHints() != nullptr);
        const QAccessibilityHints* hints = QGuiApplication::styleHints()->accessibility();
        QVERIFY(hints != nullptr);

        stremio::qt::ThemeHelper helper;
        QCOMPARE(helper.systemReducedMotion(), hints->motionPreference() == Qt::MotionPreference::ReducedMotion);
        QCOMPARE(helper.systemHighContrast(), hints->contrastPreference() == Qt::ContrastPreference::HighContrast);
        QCOMPARE(helper.property("systemReducedMotion").toBool(), helper.systemReducedMotion());
        QCOMPARE(helper.property("systemHighContrast").toBool(), helper.systemHighContrast());
        QCOMPARE(helper.systemRightToLeft(), QGuiApplication::layoutDirection() == Qt::RightToLeft);
        QCOMPARE(helper.property("systemRightToLeft").toBool(), helper.systemRightToLeft());

        // announce() must be a safe no-op for null targets and blank
        // messages. Under the offscreen test platform no screen reader is
        // active, so delivery itself cannot be observed here; this pins
        // the no-crash contract QML relies on.
        QObject announceTarget;
        helper.announce(nullptr, QStringLiteral("Library updated"));
        helper.announce(nullptr, QStringLiteral("Library updated"), true);
        helper.announce(&announceTarget, QString());
        helper.announce(&announceTarget, QStringLiteral("   "));
        helper.announce(&announceTarget, QStringLiteral("Library updated"));
        helper.announce(&announceTarget, QStringLiteral("Library updated"), true);
    }

    void imageProviderDecodesScalesAndCancelsSafely() {
        using namespace stremio::qt;

        const auto encodePng = [](const QImage& image) {
            QBuffer buffer;
            if (!buffer.open(QIODevice::WriteOnly) || !image.save(&buffer, "PNG")) {
                return QByteArray {};
            }
            return buffer.data();
        };

        // Opaque PNG -> Format_RGB32 (QQuickDefaultTextureFactory fast path,
        // no alpha channel so the scene graph can batch it as opaque).
        {
            QImage opaque(16, 16, QImage::Format_RGBA8888);
            opaque.fill(QColor(200, 30, 30, 255));
            QString error;
            const QImage decoded = decodeDeliveredImage(true, true, 0, 0, encodePng(opaque), QSize(16, 16), error);
            QVERIFY2(!decoded.isNull(), qPrintable(error));
            QVERIFY(decoded.format() == QImage::Format_RGB32);
            QCOMPARE(decoded.size(), QSize(16, 16));
        }

        // PNG with real transparency -> Format_ARGB32_Premultiplied.
        {
            QImage translucent(16, 16, QImage::Format_RGBA8888);
            translucent.fill(QColor(30, 200, 30, 128));
            QString error;
            const QImage decoded = decodeDeliveredImage(true, true, 0, 0, encodePng(translucent), QSize(16, 16), error);
            QVERIFY2(!decoded.isNull(), qPrintable(error));
            QVERIFY(decoded.format() == QImage::Format_ARGB32_Premultiplied);
        }

        // Decode-time scaling shrinks to the requested size but never upscales.
        {
            QImage poster(64, 64, QImage::Format_RGBA8888);
            poster.fill(QColor(30, 30, 200, 255));
            const QByteArray png = encodePng(poster);

            QString error;
            const QImage shrunk = decodeDeliveredImage(true, true, 0, 0, png, QSize(16, 16), error);
            QVERIFY2(!shrunk.isNull(), qPrintable(error));
            QCOMPARE(shrunk.size(), QSize(16, 16));

            const QImage unscaled = decodeDeliveredImage(true, true, 0, 0, png, QSize(512, 512), error);
            QVERIFY2(!unscaled.isNull(), qPrintable(error));
            QCOMPARE(unscaled.size(), QSize(64, 64));
        }

        // EXIF orientation that swaps axes: the requested bounds must be
        // transposed before computing the pre-transform scaled size, so a
        // width-only request scales the displayed (rotated) image.
        {
            const auto encodeJpegWithOrientation = [](const QImage& image, int orientation) {
                QBuffer buffer;
                if (!buffer.open(QIODevice::WriteOnly) || !image.save(&buffer, "JPEG")) {
                    return QByteArray {};
                }
                const QByteArray jpeg = buffer.data();
                if (jpeg.size() < 2) {
                    return QByteArray {};
                }
                QByteArray exifPayload;
                exifPayload.append("Exif\0\0", 6);
                const int tiffBytes[] = {0x49, 0x49, 0x2A, 0x00, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0};
                for (const int byte : tiffBytes) {
                    exifPayload.append(static_cast<char>(byte));
                }
                exifPayload.append(static_cast<char>(orientation & 0xFF));
                exifPayload.append(static_cast<char>((orientation >> 8) & 0xFF));
                exifPayload.append(static_cast<char>(0));
                exifPayload.append(static_cast<char>(0));
                exifPayload.append(static_cast<char>(0));
                exifPayload.append(static_cast<char>(0));
                exifPayload.append(static_cast<char>(0));
                exifPayload.append(static_cast<char>(0));
                const int segmentLength = 2 + exifPayload.size();
                QByteArray segment;
                segment.append(static_cast<char>(0xFF));
                segment.append(static_cast<char>(0xE1));
                segment.append(static_cast<char>((segmentLength >> 8) & 0xFF));
                segment.append(static_cast<char>(segmentLength & 0xFF));
                segment.append(exifPayload);
                QByteArray result = jpeg.left(2);
                result.append(segment);
                result.append(jpeg.mid(2));
                return result;
            };

            // Stored 8x4, EXIF orientation 6 (rotate 90 CW): displayed 4x8.
            QImage stored(8, 4, QImage::Format_RGBA8888);
            stored.fill(QColor(200, 30, 30, 255));
            const QByteArray jpeg = encodeJpegWithOrientation(stored, 6);
            QVERIFY(!jpeg.isEmpty());

            QString error;
            const QImage widthOnly = decodeDeliveredImage(true, true, 0, 0, jpeg, QSize(2, 0), error);
            QVERIFY2(!widthOnly.isNull(), qPrintable(error));
            QCOMPARE(widthOnly.size(), QSize(2, 4));

            // Larger than the displayed size: never upscale, full frame.
            const QImage unscaled = decodeDeliveredImage(true, true, 0, 0, jpeg, QSize(6, 0), error);
            QVERIFY2(!unscaled.isNull(), qPrintable(error));
            QCOMPARE(unscaled.size(), QSize(4, 8));
        }

        // Extreme aspect ratios must not round a scaled edge down to zero.
        {
            QImage wide(64, 1, QImage::Format_RGBA8888);
            wide.fill(QColor(30, 30, 200, 255));
            QString error;
            const QImage shrunk = decodeDeliveredImage(true, true, 0, 0, encodePng(wide), QSize(2, 2), error);
            QVERIFY2(!shrunk.isNull(), qPrintable(error));
            QCOMPARE(shrunk.size(), QSize(2, 1));
        }

        // Raw RGBA fallback (e.g. WebP decoded in Rust): opaque -> RGB32,
        // transparent -> ARGB32_Premultiplied.
        {
            QByteArray rgba;
            rgba.resize(2 * 2 * 4);
            for (int i = 0; i < 4; ++i) {
                rgba[i * 4 + 0] = static_cast<char>(200);
                rgba[i * 4 + 1] = static_cast<char>(10);
                rgba[i * 4 + 2] = static_cast<char>(10);
                rgba[i * 4 + 3] = static_cast<char>(255);
            }
            QString error;
            const QImage opaque = decodeDeliveredImage(true, false, 2, 2, rgba, QSize(2, 2), error);
            QVERIFY2(!opaque.isNull(), qPrintable(error));
            QVERIFY(opaque.format() == QImage::Format_RGB32);

            rgba[3] = static_cast<char>(0);
            const QImage transparent = decodeDeliveredImage(true, false, 2, 2, rgba, QSize(2, 2), error);
            QVERIFY2(!transparent.isNull(), qPrintable(error));
            QVERIFY(transparent.format() == QImage::Format_ARGB32_Premultiplied);
        }

        // Invalid encoded payloads fail cleanly instead of crashing.
        {
            QString error;
            const QImage decoded = decodeDeliveredImage(true, true, 0, 0, QByteArrayLiteral("not an image"), {}, error);
            QVERIFY(decoded.isNull());
            QVERIFY(!error.isEmpty());
        }

        // cancel() emits finished() exactly once, and a late
        // finishWithImage() after cancel cannot emit a second time.
        {
            auto registry = std::make_shared<ImageRequestRegistry>();
            auto* response = new StremioImageResponse(registry, 4242, QSize(10, 10),
                                                      QStringLiteral("https://example.com/poster.jpg"));
            {
                const QMutexLocker lock(&registry->mutex);
                registry->pending.insert(4242, response);
            }
            QSignalSpy finishedSpy(response, &QQuickImageResponse::finished);

            response->cancel();
            QCOMPARE(finishedSpy.count(), 1);
            QCOMPARE(response->errorString(), QStringLiteral("Cancelled"));
            QVERIFY(response->isCancelled());

            response->cancel();
            response->finishWithImage(QImage(10, 10, QImage::Format_RGB32), {});
            QCOMPARE(finishedSpy.count(), 1);

            // Destruction nulls the delivery slot so a worker finishing
            // after this point cannot dereference the freed response.
            const auto slot = response->responseSlot();
            delete response;
            const QMutexLocker slotLock(&slot->mutex);
            QVERIFY(slot->response == nullptr);
        }

        // finishWithImage() winning the race keeps its result: a later
        // cancel() must not emit finished() again or overwrite the error.
        {
            auto registry = std::make_shared<ImageRequestRegistry>();
            auto* response =
                new StremioImageResponse(registry, 4343, QSize(10, 10), QStringLiteral("https://example.com/a.jpg"));
            QSignalSpy finishedSpy(response, &QQuickImageResponse::finished);

            response->finishWithImage(QImage(10, 10, QImage::Format_RGB32), {});
            QCOMPARE(finishedSpy.count(), 1);

            response->cancel();
            QCOMPARE(finishedSpy.count(), 1);
            QVERIFY(response->errorString().isEmpty());
            delete response;
        }
    }

    void connectsToRustAndRoundTripsPing() {
        stremio::qt::BridgeClient client;
        QVERIFY(!client.bridgeVersion().isEmpty());
        QVERIFY(!client.rustTarget().isEmpty());
        QVERIFY(client.greeting().contains(QStringLiteral("CXX")));

        const QString reply = client.ping(QStringLiteral("qt-ctest"));
        QCOMPARE(reply, QStringLiteral("Rust pong: qt-ctest"));
        QCOMPARE(client.lastPong(), reply);
    }

    void bootsAppSessionAndDefersShutdownUntilAfterWindowCloses() {
        QTemporaryDir dataHome;
        QVERIFY(dataHome.isValid());
        const QString isolatedRoot = dataHome.filePath(QStringLiteral("stremio-native"));
        QVERIFY(qputenv("STREMIO_DATA_DIR", isolatedRoot.toUtf8()));
        QVERIFY(qputenv("XDG_DATA_HOME", dataHome.path().toUtf8()));

        QQmlEngine engine;
        auto* imageProvider = stremio::qt::registerStremioImageProviders(engine);
        auto* client = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        QVERIFY(client != nullptr);

        {
            QScopedPointer<QObject> mainOwner;
            QQuickWindow* window = createMainWindow(engine, mainOwner);
            QVERIFY(window != nullptr);

            auto* auth = engine.singletonInstance<stremio::qt::AuthController*>(QStringLiteral("Stremio"),
                                                                                QStringLiteral("AuthController"));
            auto* nav = engine.singletonInstance<stremio::qt::NavigationState*>(QStringLiteral("Stremio"),
                                                                                QStringLiteral("NavigationState"));
            QVERIFY(auth != nullptr);
            QVERIFY(nav != nullptr);

            QSignalSpy loadingSpy(client, &stremio::qt::BridgeClient::loadingChanged);

            // Resize while AppSession startup is still in flight; must not surface "session is not active".
            window->setWidth(1320);

            QTRY_VERIFY_WITH_TIMEOUT(client->sessionReady(), 20000);
            QVERIFY2(client->sessionError().isEmpty(), qPrintable(client->sessionError()));
            QTRY_VERIFY_WITH_TIMEOUT(!client->loading(), 5000);
            QVERIFY(client->loadingUiThreadVerified());
            QVERIFY(loadingSpy.count() >= 1);
            QTRY_VERIFY_WITH_TIMEOUT(auth->authReady(), 5000);
            QVERIFY2(client->globalError().isEmpty(), qPrintable(client->globalError()));
            QVERIFY(!auth->authenticated());
            QVERIFY(!auth->guest());

            // Regression: startSession() replaces the callback gate, which used to lose
            // the image provider registered on the previous gate. Every fetched image
            // result was then silently dropped and QML Images stayed in Loading forever
            // ("images are not loading") even though the Rust fetch succeeded. The
            // session is ready here, so the fresh gate is active and a provider request
            // must complete end-to-end against a loopback-served poster.
            {
                QImage poster(64, 64, QImage::Format_RGBA8888);
                poster.fill(Qt::red);
                QBuffer pngBuffer;
                QVERIFY(pngBuffer.open(QIODevice::WriteOnly));
                QVERIFY(poster.save(&pngBuffer, "PNG"));
                const QByteArray pngBytes = pngBuffer.data();

                QTcpServer server;
                QVERIFY(server.listen(QHostAddress::LocalHost, 0));
                connect(&server, &QTcpServer::newConnection, &server, [&server, pngBytes]() {
                    auto* socket = server.nextPendingConnection();
                    if (socket == nullptr) {
                        return;
                    }
                    auto responded = std::make_shared<bool>(false);
                    const auto respond = [socket, pngBytes, responded]() {
                        if (*responded) {
                            return;
                        }
                        *responded = true;
                        socket->readAll();
                        const QByteArray response =
                            QByteArrayLiteral("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: ") +
                            QByteArray::number(pngBytes.size()) + QByteArrayLiteral("\r\nConnection: close\r\n\r\n") +
                            pngBytes;
                        socket->write(response);
                        socket->disconnectFromHost();
                    };
                    connect(socket, &QTcpSocket::readyRead, socket, respond);
                    // The request may already be buffered before the slot was connected,
                    // in which case readyRead will not fire again for it.
                    if (socket->bytesAvailable() > 0) {
                        respond();
                    }
                    connect(socket, &QTcpSocket::disconnected, socket, &QObject::deleteLater);
                });

                const QString posterUrl = QStringLiteral("http://127.0.0.1:%1/poster.png").arg(server.serverPort());
                const QString encoded = stremio::qt::encodeMediaImageUrl(posterUrl);
                QVERIFY(encoded.startsWith(QStringLiteral("image://stremio/")));
                const QString providerId = encoded.mid(QStringLiteral("image://stremio/").size());
                auto* response = imageProvider->requestImageResponse(providerId, QSize(64, 64));
                QVERIFY(response != nullptr);
                QSignalSpy finishedSpy(response, &QQuickImageResponse::finished);
                QTRY_VERIFY_WITH_TIMEOUT(finishedSpy.count() >= 1, 15000);
                QVERIFY2(response->errorString().isEmpty(), qPrintable(response->errorString()));
                QQuickTextureFactory* factory = response->textureFactory();
                QVERIFY(factory != nullptr);
                delete factory;
                delete response;
            }

            QQuickItem* contentItem = window->contentItem();
            QVERIFY(contentItem != nullptr);
            auto* splashPage = window->findChild<QQuickItem*>(QStringLiteral("startupSplashPage"));
            auto* authPage = window->findChild<QQuickItem*>(QStringLiteral("authPage"));
            auto* workspaceRow = window->findChild<QQuickItem*>(QStringLiteral("workspaceRow"));
            // The splash is Loader-managed: once startup completes
            // it is unloaded entirely rather than merely hidden.
            auto* titleBar = window->findChild<QQuickItem*>(QStringLiteral("customTitleBar"));
            QVERIFY(titleBar != nullptr);
            QVERIFY(titleBar->isVisible());
            QVERIFY(splashPage == nullptr);
            QVERIFY(authPage != nullptr);
            QVERIFY(workspaceRow != nullptr);
            QVERIFY(authPage->isVisible());
            QCOMPARE(authPage->size(), QSizeF(1320, 800 - titleBar->height()));
            QVERIFY(!workspaceRow->isVisible());

            // Guest login -> workspace shell -> details route & dropdowns -> sign out/in returns cleanly to AuthPage.
            auth->guestLogin();
            QTRY_VERIFY_WITH_TIMEOUT(auth->guest(), 5000);
            QVERIFY(workspaceRow->isVisible());
            QVERIFY(!authPage->isVisible());

            auto* details = engine.singletonInstance<stremio::qt::DetailsController*>(
                QStringLiteral("Stremio"), QStringLiteral("DetailsController"));
            QVERIFY(details != nullptr);
            stremio::qt::NavigationSnapshotState navState;
            navState.showDetails = true;
            navState.canGoBack = true;
            navState.detailsMediaId = QStringLiteral("tt01");
            emit client->navigationChanged(navState);

            stremio::qt::DetailsSyncState detailsState;
            detailsState.mediaId = QStringLiteral("tt01");
            detailsState.title = QStringLiteral("VisionQuest");
            detailsState.year = QStringLiteral("2026");
            detailsState.isSeries = false;
            emit client->detailsSynced(detailsState);

            stremio::qt::StreamEntry streamEntry;
            streamEntry.streamId = QStringLiteral("s1");
            streamEntry.name = QStringLiteral("1080p");
            streamEntry.provider = QStringLiteral("Torrentio");
            streamEntry.score = 77;
            emit client->streamsSynced({streamEntry}, {QStringLiteral("All"), QStringLiteral("Torrentio")});
            QTRY_VERIFY(details->hasContent());

            QList<QQuickItem*> mainCombos;
            for (QQuickItem* item : window->findChildren<QQuickItem*>()) {
                if (item->isVisible() &&
                    QString::fromLatin1(item->metaObject()->className()).contains(QStringLiteral("AppComboBox"))) {
                    mainCombos.append(item);
                }
            }
            QCOMPARE(mainCombos.size(), 2);
            window->show();
            QVERIFY(QTest::qWaitForWindowExposed(window));
            QTest::qWait(50);
            for (QQuickItem* combo : mainCombos) {
                QVERIFY(combo->width() > 0.0);
                QVERIFY(combo->height() > 0.0);
                auto* content = combo->property("contentItem").value<QQuickItem*>();
                QVERIFY(content != nullptr);
                QVERIFY(content->isVisible());
                auto* popup = combo->property("popup").value<QObject*>();
                QVERIFY(popup != nullptr);
                const QPointF center = combo->mapToScene(QPointF(combo->width() / 2.0, combo->height() / 2.0));
                QTest::mouseClick(window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
                QTRY_VERIFY(popup->property("visible").toBool());
                QMetaObject::invokeMethod(popup, "close");
                QTRY_VERIFY(!popup->property("visible").toBool());
            }

            navState.showDetails = false;
            navState.canGoBack = false;
            navState.detailsMediaId.clear();
            emit client->navigationChanged(navState);

            auth->logout();
            QTRY_VERIFY_WITH_TIMEOUT(!auth->guest() && !auth->authenticated(), 5000);
            QVERIFY(authPage->isVisible());
            QVERIFY(!workspaceRow->isVisible());
            QVERIFY2(client->globalError().isEmpty(), qPrintable(client->globalError()));
            QCOMPARE(nav->activeTab(), 0);

            // Closing the window must NOT shut down AppSession prematurely before Main & render thread exit.
            QVERIFY(window->close());
            // Wait until the close has actually been processed (the
            // visibility flip), not a fixed sleep: a loaded machine can
            // leave a queued close unprocessed after a timed wait, or
            // process it instantly, making a sleep-based check race
            // either way.
            QTRY_VERIFY_WITH_TIMEOUT(!window->isVisible(), 5000);
            QCoreApplication::processEvents();
            QVERIFY(!client->sessionShutDown());
            QVERIFY(client->sessionReady());
        }

        if (imageProvider != nullptr) {
            imageProvider->detach();
        }
        client->shutdownSession();
        QVERIFY(client->sessionShutDown());
        QVERIFY(!client->sessionReady());
        QVERIFY2(client->sessionError().isEmpty(), qPrintable(client->sessionError()));

        const QDir appDataDir(isolatedRoot);
        const QFileInfo dbFile(appDataDir.filePath(QStringLiteral("stremio.db")));
        QVERIFY(dbFile.exists());
        QVERIFY(dbFile.size() > 0);

        const QFileInfo walFile(appDataDir.filePath(QStringLiteral("stremio.db-wal")));
        QVERIFY(!walFile.exists() || walFile.size() == 0);
    }

    // Boots a real session twice in one process and probes garbage
    // controller inputs against the live Rust side. Also runs in its
    // OWN process via the BridgeRestartTest CTest entry, so a Rust panic
    // across the FFI boundary (panic=abort in release) fails only that
    // entry. In the main suite this runs after bootsAppSession...:
    // boots #2 and #3 in that process, on the process-cached paths
    // whose root was deleted when that test's temp dir went away —
    // paths::initialize must re-create the directories so the DB
    // opens (see client-core/src/paths.rs).
    void sessionRestartAndGarbageInputsSurvive() {
        QTemporaryDir dataHome;
        QVERIFY(dataHome.isValid());
        const QString isolatedRoot = dataHome.filePath(QStringLiteral("stremio-native"));
        QVERIFY(qputenv("STREMIO_DATA_DIR", isolatedRoot.toUtf8()));
        QVERIFY(qputenv("XDG_DATA_HOME", dataHome.path().toUtf8()));

        stremio::qt::BridgeClient bridge;

        bridge.startSession();
        QTRY_VERIFY_WITH_TIMEOUT(bridge.sessionReady(), 20000);
        QVERIFY2(bridge.sessionError().isEmpty(), qPrintable(bridge.sessionError()));

        bridge.shutdownSession();
        QVERIFY(bridge.sessionShutDown());
        QVERIFY(!bridge.sessionReady());

        // Second boot in the same process: fresh callback gate, DB
        // re-install, single-instance rebind, logger still active.
        bridge.startSession();
        QTRY_VERIFY_WITH_TIMEOUT(bridge.sessionReady(), 20000);
        QVERIFY2(bridge.sessionError().isEmpty(), qPrintable(bridge.sessionError()));

        // Garbage indices/values from QML reach Rust unchecked. None of
        // these may panic across the FFI boundary (which aborts the
        // process in release builds) or kill the live session.
        stremio::qt::BoardController board(&bridge);
        stremio::qt::SearchController search(&bridge);
        stremio::qt::DetailsController details(&bridge);
        stremio::qt::NavigationState navigation(&bridge);
        stremio::qt::SettingsController settings(&bridge);
        stremio::qt::ContentSettingsController contentSettings(&bridge);

        board.catalogVisible(-1);
        board.catalogVisible(INT_MAX);
        search.catalogVisible(-1);
        search.catalogVisible(INT_MAX);
        details.selectSeason(INT_MIN);
        details.selectSeason(INT_MAX);
        details.stepSeason(1000);
        details.stepSeason(-1000);
        details.selectManualEpisode(-1, -1);
        details.selectManualEpisode(INT_MAX, INT_MAX);
        navigation.selectTab(-1);
        navigation.selectTab(999);
        settings.applyCacheSettings(-1.0);
        settings.applyCacheSettings(std::numeric_limits<double>::quiet_NaN());
        settings.applyCacheSettings(std::numeric_limits<double>::infinity());
        contentSettings.moveItemTo(QStringLiteral("no-such-key"), INT_MAX);
        contentSettings.moveItemTo(QString(), -1);

        QCoreApplication::processEvents();
        QVERIFY2(bridge.sessionReady(), "session must survive garbage inputs");
        QVERIFY2(bridge.globalError().isEmpty(), qPrintable(bridge.globalError()));

        // The Rust runtime must still be processing actions afterwards: a
        // panic swallowed by a dead spawned task (unwind profiles) would
        // otherwise pass the checks above while the session is wedged.
        // (The release preset currently does not build at all — Qt 6.12
        // headers trip -Werror=null-dereference under -O3 in generated
        // qmlcache TUs — so FFI-boundary panics, which abort in every
        // profile, are what this probe pins today.)
        QCOMPARE(bridge.ping(QStringLiteral("after-garbage")), QStringLiteral("Rust pong: after-garbage"));
        navigation.selectTab(stremio::qt::NavigationState::DiscoverTab);
        QTRY_VERIFY_WITH_TIMEOUT(navigation.activeTab() == stremio::qt::NavigationState::DiscoverTab, 5000);
        QVERIFY2(bridge.sessionReady(), "session still ready after valid post-garbage calls");

        bridge.shutdownSession();
        QVERIFY(bridge.sessionShutDown());
    }

    void authControllerPreservesSessionExpiryAndHandlesGuestFlow() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::AuthController auth(&bridge);

        QVERIFY(!auth.authReady());
        auth.submitLogin(QStringLiteral("viewer@example.com"), QStringLiteral("secret"));
        QVERIFY(!auth.errorMessage().isEmpty());

        emit bridge.authErrorReceived(QStringLiteral("Session expired"));
        emit bridge.loggedOut();
        QVERIFY(auth.authReady());
        QVERIFY(!auth.authenticated());
        QCOMPARE(auth.errorMessage(), QStringLiteral("Session expired"));

        emit bridge.guestLoginActivated();
        QVERIFY(auth.guest());
        QVERIFY(!auth.authenticated());
        QVERIFY(auth.errorMessage().isEmpty());

        emit bridge.profileSwitchedCleanup();
        QVERIFY(!auth.guest());
        QVERIFY(!auth.authenticated());

        emit bridge.authUpdated(stremio::qt::AuthState {
            .authenticated = true,
            .guest = false,
            .email = QStringLiteral("viewer@example.com"),
            .avatarLetter = QStringLiteral("V"),
            .avatarUrl = QStringLiteral("https://example.com/avatar.png"),
        });
        QVERIFY(auth.authenticated());
        QCOMPARE(auth.email(), QStringLiteral("viewer@example.com"));
        QCOMPARE(auth.avatarLetter(), QStringLiteral("V"));
        QVERIFY(auth.avatarSource().startsWith(QStringLiteral("image://stremio/b64/")));
        QVERIFY(auth.errorMessage().isEmpty());
    }

    void modelsProjectSafeRoleNamesAndPreserveEpisodeState() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::BoardController board(&bridge);
        stremio::qt::DetailsController details(&bridge);
        stremio::qt::ThemeHelper helper;

        const QUrl mediaUrl = helper.mediaImageUrl(QStringLiteral("https://example.com/poster.jpg"));
        QVERIFY(mediaUrl.toString().startsWith(QStringLiteral("image://stremio/b64/")));

        // Cloud-profile pictures: upstream preset indices 0..11 map to
        // the hosted preset images, a Gravatar wins over the preset,
        // and out-of-range indices yield no source (letter fallback).
        QCOMPARE(helper.avatarPresetCount(), 12);
        QCOMPARE(helper.avatarPresetUrl(0), QStringLiteral("https://www.stremio.com/images/avatars/avatar-0.png"));
        QCOMPARE(helper.avatarPresetUrl(11), QStringLiteral("https://www.stremio.com/images/avatars/avatar-11.png"));
        QVERIFY(helper.avatarPresetUrl(12).isEmpty());
        QVERIFY(helper.avatarPresetUrl(-1).isEmpty());
        const QUrl gravatarUrl(
            decodedMediaImageSource(helper.profileAvatarSource(QStringLiteral("https://gravatar.com/avatar/abc"), 3)));
        QCOMPARE(gravatarUrl.scheme(), QStringLiteral("https"));
        QCOMPARE(gravatarUrl.host(), QStringLiteral("gravatar.com"));
        QCOMPARE(gravatarUrl.path(), QStringLiteral("/avatar/abc"));
        // The preset is the Gravatar default picture, so an email with
        // no Gravatar still shows the preset instead of a letter.
        QCOMPARE(QUrlQuery(gravatarUrl).queryItemValue(QStringLiteral("d")),
                 QStringLiteral("https://www.stremio.com/images/avatars/avatar-3.png"));
        QCOMPARE(decodedMediaImageSource(helper.profileAvatarSource(QString(), 3)),
                 QStringLiteral("https://www.stremio.com/images/avatars/avatar-3.png"));
        QVERIFY(helper.profileAvatarSource(QString(), 12).isEmpty());

        stremio::qt::ProfileEntry entry;
        entry.id = QStringLiteral("sub-9");
        entry.name = QStringLiteral("Kids");
        entry.avatar = 9;
        stremio::qt::ProfileListModel profileModel;
        profileModel.setProfiles({entry});
        QVERIFY(profileModel.roleNames().values().contains(QByteArray("avatarSource")));
        QCOMPARE(
            decodedMediaImageSource(
                profileModel.data(profileModel.index(0), stremio::qt::ProfileListModel::AvatarSourceRole).toString()),
            QStringLiteral("https://www.stremio.com/images/avatars/avatar-9.png"));

        const auto roles = board.continueWatchingModel()->roleNames().values();
        QVERIFY(roles.contains(QByteArray("mediaId")));
        QVERIFY(!roles.contains(QByteArray("id")));

        stremio::qt::MediaCardEntry card;
        card.mediaId = QStringLiteral("tt01");
        card.mediaType = QStringLiteral("movie");
        card.title = QStringLiteral("The Odyssey");
        card.posterUrl = QStringLiteral("https://example.com/odyssey.jpg");

        stremio::qt::BoardSectionEntry section;
        section.title = QStringLiteral("Popular - Movie");
        section.rType = QStringLiteral("movie");
        section.items.append(card);

        stremio::qt::BoardSyncState boardState;
        boardState.showServerWarning = true;
        boardState.continueWatching = {card};
        boardState.sections = {section};
        emit bridge.boardSynced(boardState);
        QVERIFY(board.showServerWarning());
        QCOMPARE(board.continueWatchingModel()->count(), 1);
        QCOMPARE(board.sectionsModel()->count(), 1);

        stremio::qt::EpisodeEntry ep;
        ep.episodeId = QStringLiteral("tt02:1:1");
        ep.title = QStringLiteral("Pilot");
        ep.season = 1;
        ep.episodeNum = 1;

        stremio::qt::DetailsSyncState fullDetails;
        fullDetails.mediaId = QStringLiteral("tt02");
        fullDetails.title = QStringLiteral("Series");
        fullDetails.isSeries = true;
        fullDetails.hasEpisodes = true;
        fullDetails.episodes = {ep};
        emit bridge.detailsSynced(fullDetails);
        QCOMPARE(details.episodesModel()->count(), 1);

        // Incremental flag sync with hasEpisodes == false must retain existing episodes.
        stremio::qt::DetailsSyncState incrementalDetails;
        incrementalDetails.mediaId = QStringLiteral("tt02");
        incrementalDetails.title = QStringLiteral("Series");
        incrementalDetails.isInLibrary = true;
        incrementalDetails.isSeries = true;
        incrementalDetails.hasEpisodes = false;
        emit bridge.detailsSynced(incrementalDetails);
        QCOMPARE(details.episodesModel()->count(), 1);
        QVERIFY(details.isInLibrary());

        // Stream provider filtering and ranking mode default.
        QCOMPARE(details.rankingMode(), QStringLiteral("Smart"));
        QCOMPARE(details.activeProvider(), QStringLiteral("All"));

        stremio::qt::StreamEntry s1;
        s1.streamId = QStringLiteral("s1");
        s1.name = QStringLiteral("1080p");
        s1.provider = QStringLiteral("Torrentio");
        s1.score = 20;

        stremio::qt::StreamEntry s2;
        s2.streamId = QStringLiteral("s2");
        s2.name = QStringLiteral("720p");
        s2.provider = QStringLiteral("MediaFusion");
        s2.score = 10;

        emit bridge.streamsSynced({s1, s2},
                                  {QStringLiteral("All"), QStringLiteral("Torrentio"), QStringLiteral("MediaFusion")});
        QCOMPARE(details.streamsModel()->count(), 2);

        details.setActiveProvider(QStringLiteral("Torrentio"));
        QCOMPARE(details.activeProvider(), QStringLiteral("Torrentio"));
        QCOMPARE(details.streamsModel()->count(), 1);
        QCOMPARE(details.streamsModel()
                     ->data(details.streamsModel()->index(0), stremio::qt::StreamListModel::StreamIdRole)
                     .toString(),
                 QStringLiteral("s1"));

        // Discover searchable catalog state syncs and resets on profile switch.
        stremio::qt::DiscoverController discover(&bridge);
        stremio::qt::DiscoverSyncState discoverState;
        discoverState.loading = true;
        discoverState.supportsSearch = true;
        discoverState.activeSearch = QStringLiteral("dune");
        discoverState.catalogs = {QStringLiteral("Popular"), QStringLiteral("Popular")};
        discoverState.activeCatalog = QStringLiteral("Popular");
        discoverState.activeCatalogIndex = 1;
        discoverState.posterShape = QStringLiteral("landscape");
        emit bridge.discoverSynced(discoverState);
        QVERIFY(discover.loading());
        QVERIFY(discover.supportsSearch());
        QCOMPARE(discover.activeSearch(), QStringLiteral("dune"));
        QCOMPARE(discover.activeCatalogIndex(), 1);
        QCOMPARE(discover.posterShape(), QStringLiteral("landscape"));

        emit bridge.profileSwitchedCleanup();
        QVERIFY(!discover.loading());
        QVERIFY(!discover.supportsSearch());
        QVERIFY(discover.activeSearch().isEmpty());
        QCOMPARE(discover.activeCatalogIndex(), -1);
        QCOMPARE(discover.posterShape(), QStringLiteral("poster"));
        QCOMPARE(details.activeProvider(), QStringLiteral("All"));
        QCOMPARE(details.streamsModel()->count(), 0);

        stremio::qt::StremioIconProvider iconProvider;
        QSize iconSize;
        const QImage rendered =
            iconProvider.requestImage(QStringLiteral("home?color=ff7b5bf5"), &iconSize, QSize(32, 32));
        QVERIFY(!rendered.isNull());
        QCOMPARE(rendered.size(), QSize(32, 32));
    }

    void contentSettingsControllerProjectsGroupsFiltersAndResets() {
        stremio::qt::BridgeClient bridge;
        bridge.setForcedDispatchResultForTest(true);
        stremio::qt::ContentSettingsController controller(&bridge);

        QVERIFY(!controller.canCustomize());
        QCOMPARE(controller.activeGroup(), QStringLiteral("Board"));
        QCOMPARE(controller.itemsModel()->count(), 0);

        const auto makeItem = [](const QString& key, const QString& group, int position, bool visible,
                                 const QString& customTitle, const QString& defaultTitle, const QString& addonName,
                                 const QString& catalogType, const QString& catalogId) {
            stremio::qt::ContentSettingsItemEntry item;
            item.key = key;
            item.group = group;
            item.position = position;
            item.visible = visible;
            item.customTitle = customTitle;
            item.defaultTitle = defaultTitle;
            item.effectiveTitle = customTitle.isEmpty() ? defaultTitle : customTitle;
            item.addonName = addonName;
            item.catalogType = catalogType;
            item.catalogId = catalogId;
            item.transportUrl = QStringLiteral("https://addon-a.example/manifest.json");
            return item;
        };

        stremio::qt::ContentSettingsSyncState state;
        state.canCustomize = true;
        state.authenticated = true;
        state.items = {
            makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|movie|top"), QStringLiteral("Board"),
                     0, true, QString(), QStringLiteral("Top Movies"), QStringLiteral("Addon A"),
                     QStringLiteral("movie"), QStringLiteral("top")),
            makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|series|shows"),
                     QStringLiteral("Board"), 1, true, QStringLiteral("My Shows"), QStringLiteral("Shows"),
                     QStringLiteral("Addon A"), QStringLiteral("series"), QStringLiteral("shows")),
            makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|movie|new"), QStringLiteral("Board"),
                     2, false, QString(), QStringLiteral("New Movies"), QStringLiteral("Addon A"),
                     QStringLiteral("movie"), QStringLiteral("new")),
            makeItem(QStringLiteral("Search|https://addon-a.example/manifest.json|movie|top"), QStringLiteral("Search"),
                     0, true, QString(), QStringLiteral("Top Movies"), QStringLiteral("Addon A"),
                     QStringLiteral("movie"), QStringLiteral("top")),
            makeItem(QStringLiteral("Streams|https://addon-a.example/manifest.json"), QStringLiteral("Streams"), 0,
                     true, QStringLiteral("Alpha"), QStringLiteral("Addon A"), QStringLiteral("Addon A"), QString(),
                     QString()),
        };
        state.boardTotal = 3;
        state.boardVisible = 2;
        state.searchTotal = 1;
        state.searchVisible = 1;
        state.streamsTotal = 1;
        state.streamsVisible = 1;
        state.targetProfileId = QStringLiteral("sub-1");
        state.targetProfileName = QStringLiteral("Kids");

        emit bridge.contentSettingsSynced(state);
        QVERIFY(controller.canCustomize());
        QVERIFY(controller.authenticated());
        QCOMPARE(controller.boardCount(), 3);
        QCOMPARE(controller.boardVisibleCount(), 2);
        QCOMPARE(controller.streamsCount(), 1);
        QCOMPARE(controller.targetProfileId(), QStringLiteral("sub-1"));
        QCOMPARE(controller.targetProfileName(), QStringLiteral("Kids"));
        controller.setTargetProfile(QStringLiteral("sub-1"));
        controller.clearTargetProfile();

        auto* model = controller.itemsModel();
        QCOMPARE(model->count(), 3);
        QCOMPARE(model->data(model->index(0), stremio::qt::ContentSettingsModel::KeyRole).toString(),
                 QStringLiteral("Board|https://addon-a.example/manifest.json|movie|top"));
        QVERIFY(!model->data(model->index(0), stremio::qt::ContentSettingsModel::CanMoveUpRole).toBool());
        QVERIFY(model->data(model->index(0), stremio::qt::ContentSettingsModel::CanMoveDownRole).toBool());
        QVERIFY(model->data(model->index(1), stremio::qt::ContentSettingsModel::HasCustomTitleRole).toBool());
        QVERIFY(!model->data(model->index(2), stremio::qt::ContentSettingsModel::VisibleRole).toBool());

        // Search filtering narrows rows and disables moves entirely.
        controller.setSearchQuery(QStringLiteral("shows"));
        QCOMPARE(model->count(), 1);
        QVERIFY(!model->data(model->index(0), stremio::qt::ContentSettingsModel::CanMoveUpRole).toBool());
        QVERIFY(!model->data(model->index(0), stremio::qt::ContentSettingsModel::CanMoveDownRole).toBool());
        controller.setSearchQuery(QString());
        QCOMPARE(model->count(), 3);

        controller.setActiveGroup(QStringLiteral("Streams"));
        QCOMPARE(model->count(), 1);
        QCOMPARE(model->data(model->index(0), stremio::qt::ContentSettingsModel::EffectiveTitleRole).toString(),
                 QStringLiteral("Alpha"));
        QVERIFY(model->data(model->index(0), stremio::qt::ContentSettingsModel::CatalogIdRole).toString().isEmpty());
        controller.setActiveGroup(QStringLiteral("Board"));

        // A rename updates the row in place: dataChanged, never a reset.
        QSignalSpy changedSpy(model, &QAbstractListModel::dataChanged);
        QSignalSpy resetSpy(model, &QAbstractListModel::modelAboutToBeReset);
        stremio::qt::ContentSettingsSyncState renamed = state;
        renamed.items[0].customTitle = QStringLiteral("Renamed");
        renamed.items[0].effectiveTitle = QStringLiteral("Renamed");
        emit bridge.contentSettingsSynced(renamed);
        QVERIFY(changedSpy.count() >= 1);
        QCOMPARE(resetSpy.count(), 0);
        QCOMPARE(model->data(model->index(0), stremio::qt::ContentSettingsModel::EffectiveTitleRole).toString(),
                 QStringLiteral("Renamed"));

        // A reorder emits rowsMoved, not a reset, and roles track new rows.
        QSignalSpy movedSpy(model, &QAbstractListModel::rowsMoved);
        stremio::qt::ContentSettingsSyncState reordered = renamed;
        reordered.items = {renamed.items.at(1), renamed.items.at(0), renamed.items.at(2), renamed.items.at(3),
                           renamed.items.at(4)};
        reordered.items[0].position = 0;
        reordered.items[1].position = 1;
        emit bridge.contentSettingsSynced(reordered);
        QVERIFY(movedSpy.count() >= 1);
        QCOMPARE(resetSpy.count(), 0);
        QCOMPARE(model->data(model->index(0), stremio::qt::ContentSettingsModel::KeyRole).toString(),
                 QStringLiteral("Board|https://addon-a.example/manifest.json|series|shows"));
        QVERIFY(!model->data(model->index(2), stremio::qt::ContentSettingsModel::CanMoveDownRole).toBool());

        // Growing the list notifies the previous last row, whose
        // canMoveDown role flips, and an identical re-emit stays silent.
        const int changesBeforeGrowth = changedSpy.count();
        stremio::qt::ContentSettingsSyncState grown = reordered;
        grown.items.insert(3, makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|movie|extra"),
                                       QStringLiteral("Board"), 3, true, QString(), QStringLiteral("Extra Movies"),
                                       QStringLiteral("Addon A"), QStringLiteral("movie"), QStringLiteral("extra")));
        grown.boardTotal = 4;
        grown.boardVisible = 3;
        emit bridge.contentSettingsSynced(grown);
        QCOMPARE(model->count(), 4);
        bool previousLastNotified = false;
        for (int i = changesBeforeGrowth; i < changedSpy.count(); ++i) {
            const QModelIndex changedIndex = changedSpy.at(i).at(0).value<QModelIndex>();
            if (changedIndex.row() == 2) {
                previousLastNotified = true;
            }
        }
        QVERIFY(previousLastNotified);
        QVERIFY(model->data(model->index(2), stremio::qt::ContentSettingsModel::CanMoveDownRole).toBool());
        const int changesAfterGrowth = changedSpy.count();
        emit bridge.contentSettingsSynced(grown);
        QCOMPARE(changedSpy.count(), changesAfterGrowth);

        // A multi-row structural change notifies every row: two
        // insertions at the front flip canMoveUp for the previous first
        // row (now at index 2), which edge-only dirty tracking misses.
        const int changesBeforeFrontGrowth = changedSpy.count();
        stremio::qt::ContentSettingsSyncState frontGrown = grown;
        frontGrown.items.insert(
            0, makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|movie|front-one"),
                        QStringLiteral("Board"), 0, true, QString(), QStringLiteral("Front One"),
                        QStringLiteral("Addon A"), QStringLiteral("movie"), QStringLiteral("front-one")));
        frontGrown.items.insert(
            1, makeItem(QStringLiteral("Board|https://addon-a.example/manifest.json|movie|front-two"),
                        QStringLiteral("Board"), 1, true, QString(), QStringLiteral("Front Two"),
                        QStringLiteral("Addon A"), QStringLiteral("movie"), QStringLiteral("front-two")));
        frontGrown.boardTotal = 6;
        frontGrown.boardVisible = 5;
        emit bridge.contentSettingsSynced(frontGrown);
        QCOMPARE(model->count(), 6);
        QList<int> notifiedRows;
        for (int i = changesBeforeFrontGrowth; i < changedSpy.count(); ++i) {
            notifiedRows.append(changedSpy.at(i).at(0).value<QModelIndex>().row());
        }
        for (int row = 0; row < model->count(); ++row) {
            QVERIFY2(notifiedRows.contains(row), "structural change must dirty every row");
        }
        QVERIFY(model->data(model->index(2), stremio::qt::ContentSettingsModel::CanMoveUpRole).toBool());

        // Mutation invokables dispatch through the bridge (forced in tests).
        const QString firstKey = model->data(model->index(0), stremio::qt::ContentSettingsModel::KeyRole).toString();
        controller.moveItemDown(firstKey);
        controller.moveItemUp(firstKey);
        controller.moveItemTo(firstKey, 99);
        controller.setItemVisible(firstKey, false);
        controller.setItemTitle(firstKey, QStringLiteral("Mine"));
        controller.resetItemTitle(firstKey);
        controller.retrySync();

        // Sync errors surface and dismiss locally.
        emit bridge.contentSettingsSyncError(QStringLiteral("Could not sync catalog customization."));
        QCOMPARE(controller.syncError(), QStringLiteral("Could not sync catalog customization."));
        controller.dismissSyncError();
        QVERIFY(controller.syncError().isEmpty());

        // Opening on a group and a profile switch underneath resets cleanly.
        controller.openForGroup(QStringLiteral("Search"));
        QVERIFY(controller.dialogOpen());
        QCOMPARE(controller.activeGroup(), QStringLiteral("Search"));
        controller.setSearchQuery(QStringLiteral("abc"));
        emit bridge.contentSettingsSyncError(QStringLiteral("boom"));
        emit bridge.profileSwitchedCleanup();
        QVERIFY(!controller.dialogOpen());
        QVERIFY(controller.searchQuery().isEmpty());
        QVERIFY(controller.syncError().isEmpty());
        QVERIFY(!controller.canCustomize());
        QCOMPARE(controller.boardCount(), 0);
        QVERIFY(controller.targetProfileId().isEmpty());
        QCOMPARE(model->count(), 0);
    }

    void boardControllerTracksHiddenCatalogsAndUpdatesSectionsInPlace() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::BoardController board(&bridge);
        QVERIFY(!board.hasHiddenCatalogs());

        stremio::qt::ContentSettingsSyncState contentSettings;
        contentSettings.boardTotal = 3;
        contentSettings.boardVisible = 2;
        emit bridge.contentSettingsSynced(contentSettings);
        QVERIFY(board.hasHiddenCatalogs());

        emit bridge.profileSwitchedCleanup();
        QVERIFY(!board.hasHiddenCatalogs());

        stremio::qt::MediaCardEntry card;
        card.mediaId = QStringLiteral("tt01");
        card.mediaType = QStringLiteral("movie");
        card.title = QStringLiteral("The Odyssey");

        stremio::qt::BoardSectionEntry section;
        section.title = QStringLiteral("Old – Movie");
        section.rType = QStringLiteral("movie");
        section.catalogId = QStringLiteral("top");
        section.catalogIndex = 0;
        section.items.append(card);

        stremio::qt::BoardSyncState boardState;
        boardState.sections = {section};
        emit bridge.boardSynced(boardState);
        QCOMPARE(board.sectionsModel()->count(), 1);

        QSignalSpy changedSpy(board.sectionsModel(), &QAbstractListModel::dataChanged);
        QSignalSpy countSpy(board.sectionsModel(), &stremio::qt::BoardSectionModel::countChanged);
        QSignalSpy resetSpy(board.sectionsModel(), &QAbstractListModel::modelAboutToBeReset);

        section.title = QStringLiteral("Mine – Movie");
        section.catalogIndex = 4;
        boardState.sections = {section};
        emit bridge.boardSynced(boardState);

        QVERIFY(changedSpy.count() >= 1);
        QCOMPARE(countSpy.count(), 0);
        QCOMPARE(resetSpy.count(), 0);
        QCOMPARE(board.sectionsModel()
                     ->data(board.sectionsModel()->index(0), stremio::qt::BoardSectionModel::TitleRole)
                     .toString(),
                 QStringLiteral("Mine – Movie"));
        QCOMPARE(board.sectionsModel()
                     ->data(board.sectionsModel()->index(0), stremio::qt::BoardSectionModel::CatalogIndexRole)
                     .toInt(),
                 4);

        // An identical re-emit leaves the row untouched.
        const int changesBefore = changedSpy.count();
        emit bridge.boardSynced(boardState);
        QCOMPARE(changedSpy.count(), changesBefore);
    }

    void customizationDialogOpensListsItemsAndClosesCleanly() {
        QQmlEngine engine;
        auto* imageProvider = stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* controller = engine.singletonInstance<stremio::qt::ContentSettingsController*>(
            QStringLiteral("Stremio"), QStringLiteral("ContentSettingsController"));
        QVERIFY(bridge != nullptr);
        QVERIFY(controller != nullptr);
        bridge->setForcedDispatchResultForTest(true);

        stremio::qt::ContentSettingsSyncState state;
        state.canCustomize = true;
        state.authenticated = true;
        stremio::qt::ContentSettingsItemEntry first;
        first.key = QStringLiteral("Board|https://addon-a.example/manifest.json|movie|top");
        first.group = QStringLiteral("Board");
        first.position = 0;
        first.visible = true;
        first.defaultTitle = QStringLiteral("Top Movies");
        first.effectiveTitle = QStringLiteral("Top Movies");
        first.addonName = QStringLiteral("Addon A");
        first.catalogType = QStringLiteral("movie");
        first.catalogId = QStringLiteral("top");
        stremio::qt::ContentSettingsItemEntry second = first;
        second.key = QStringLiteral("Board|https://addon-a.example/manifest.json|series|shows");
        second.position = 1;
        second.catalogType = QStringLiteral("series");
        second.catalogId = QStringLiteral("shows");
        second.defaultTitle = QStringLiteral("Shows");
        second.effectiveTitle = QStringLiteral("Shows");
        state.items = {first, second};
        state.boardTotal = 2;
        state.boardVisible = 2;
        state.targetProfileId = QStringLiteral("sub-1");
        state.targetProfileName = QStringLiteral("Kids");
        emit bridge->contentSettingsSynced(state);
        QVERIFY(controller->canCustomize());

        // A query restored in the controller before the pane is created
        // must seed the pane's search field, matching the filtered list.
        controller->setSearchQuery(QStringLiteral("shows"));

        QQuickWindow window;
        window.resize(1280, 800);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/CatalogCustomizationDialog.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        const QScopedPointer<QObject> dialogObj(component.create());
        auto* dialog = dialogObj.data();
        QVERIFY(dialog != nullptr);
        dialog->setProperty("parent", QVariant::fromValue<QQuickItem*>(window.contentItem()));
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        QVERIFY(!dialog->property("opened").toBool());

        controller->openForGroup(QStringLiteral("Board"));
        QVERIFY(controller->dialogOpen());
        QCOMPARE(controller->targetProfileName(), QStringLiteral("Kids"));
        QTRY_VERIFY(dialog->property("opened").toBool());

        // The pane lists the one Board row matching the restored query
        // through the incremental model, and its search field shows it.
        bool listsOneItem = false;
        bool searchFieldShowsQuery = false;
        for (QObject* child : dialog->findChildren<QObject*>()) {
            if (QString::fromLatin1(child->metaObject()->className()).contains(QStringLiteral("ListView")) &&
                child->property("count").toInt() == 1) {
                listsOneItem = true;
            }
            if (child->property("placeholderText").toString() == QStringLiteral("Search catalogs") &&
                child->property("text").toString() == QStringLiteral("shows")) {
                searchFieldShowsQuery = true;
            }
        }
        QVERIFY(listsOneItem);
        QVERIFY(searchFieldShowsQuery);

        controller->close();
        QVERIFY(!controller->dialogOpen());
        QTRY_VERIFY(!dialog->property("opened").toBool());

        // Signing out underneath an open dialog resets the controller
        // (guest mode cannot customize) and closes the dialog.
        controller->openForGroup(QStringLiteral("Board"));
        QTRY_VERIFY(dialog->property("opened").toBool());
        emit bridge->loggedOut();
        QVERIFY(!controller->dialogOpen());
        QVERIFY(!controller->canCustomize());
        QCOMPARE(controller->boardCount(), 0);
        QTRY_VERIFY(!dialog->property("opened").toBool());

        if (imageProvider != nullptr) {
            imageProvider->detach();
        }
    }

    void detailsPageDisplaysContentAndDropdownsOpenCleanly() {
        QQmlEngine engine;
        auto* imageProvider = stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* details = engine.singletonInstance<stremio::qt::DetailsController*>(QStringLiteral("Stremio"),
                                                                                  QStringLiteral("DetailsController"));
        QVERIFY(bridge != nullptr);
        QVERIFY(details != nullptr);

        QQuickWindow window;
        window.resize(1280, 800);

        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/DetailsPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        const QScopedPointer<QObject> pageObj(component.create());
        auto* page = qobject_cast<QQuickItem*>(pageObj.data());
        QVERIFY(page != nullptr);
        page->setParentItem(window.contentItem());
        page->setSize(QSizeF(1280, 800));
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        // Loading state clears stale content until the next DetailsSynced arrives.
        stremio::qt::DetailsSyncState stale;
        stale.mediaId = QStringLiteral("tt00");
        stale.title = QStringLiteral("Stale");
        emit bridge->detailsSynced(stale);
        QVERIFY(details->hasContent());

        emit bridge->detailsLoadingChanged(true);
        QVERIFY(details->loading());
        QVERIFY(!details->hasContent());

        stremio::qt::DetailsSyncState state;
        state.mediaId = QStringLiteral("tt01");
        state.title = QStringLiteral("VisionQuest");
        state.description = QStringLiteral("A series description.");
        state.year = QStringLiteral("2026");
        state.posterUrl = QStringLiteral("https://example.com/poster.jpg");
        state.backgroundUrl = QStringLiteral("https://example.com/bg.jpg");
        state.isSeries = true;
        state.seasons = {1};
        state.activeSeason = 1;
        emit bridge->detailsLoadingChanged(false);
        emit bridge->detailsSynced(state);

        stremio::qt::StreamEntry s1;
        s1.streamId = QStringLiteral("s1");
        s1.name = QStringLiteral("1080p");
        s1.provider = QStringLiteral("Torrentio");
        s1.score = 77;
        emit bridge->streamsSynced({s1}, {QStringLiteral("All"), QStringLiteral("Torrentio")});

        QTRY_VERIFY(details->hasContent());
        QVERIFY(!details->posterSource().isEmpty());
        QVERIFY(!details->backgroundSource().isEmpty());

        page->setProperty("showingStreams", true);
        QTest::qWait(50);

        QList<QQuickItem*> combos;
        for (QQuickItem* item : page->findChildren<QQuickItem*>()) {
            if (item->isVisible() &&
                QString::fromLatin1(item->metaObject()->className()).contains(QStringLiteral("AppComboBox"))) {
                combos.append(item);
            }
        }
        QCOMPARE(combos.size(), 2);
        for (QQuickItem* combo : combos) {
            QVERIFY(combo->width() > 0.0);
            QVERIFY(combo->height() > 0.0);
            auto* content = combo->property("contentItem").value<QQuickItem*>();
            QVERIFY(content != nullptr);
            QVERIFY(content->isVisible());
            QVERIFY(content->width() > 0.0);
            auto* popup = combo->property("popup").value<QObject*>();
            QVERIFY(popup != nullptr);
            const QPointF center = combo->mapToScene(QPointF(combo->width() / 2.0, combo->height() / 2.0));
            QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
            QTRY_VERIFY(popup->property("visible").toBool());
            QVERIFY(!window.grabWindow().isNull());
            QMetaObject::invokeMethod(popup, "close");
            QTRY_VERIFY(!popup->property("visible").toBool());
        }

        if (imageProvider != nullptr) {
            imageProvider->detach();
        }
    }

    void detailsControllerClearsLoadingAndIgnoresPreviewInFullDetails() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::DetailsController details(&bridge);

        stremio::qt::NavigationSnapshotState nav;
        nav.showDetails = true;
        nav.detailsMediaId = QStringLiteral("tt01");
        emit bridge.navigationChanged(nav);

        emit bridge.detailsLoadingChanged(true);
        QVERIFY(details.loading());
        QVERIFY(!details.hasContent());

        // Preview syncs must not overwrite or clear loading on the full details route.
        stremio::qt::DetailsSyncState previewState;
        previewState.mediaId = QStringLiteral("tt01");
        previewState.isPreview = true;
        previewState.title = QStringLiteral("Preview Title");
        emit bridge.detailsSynced(previewState);
        QVERIFY(details.loading());
        QVERIFY(!details.hasContent());

        // Stale syncs for a different mediaId must be ignored on the full details route.
        stremio::qt::DetailsSyncState staleState;
        staleState.mediaId = QStringLiteral("tt99");
        staleState.isPreview = false;
        staleState.title = QStringLiteral("Other Title");
        emit bridge.detailsSynced(staleState);
        QVERIFY(details.loading());
        QVERIFY(!details.hasContent());

        // Matching full details sync clears loading even if DetailsLoading(false) was missed.
        stremio::qt::DetailsSyncState fullState;
        fullState.mediaId = QStringLiteral("tt01");
        fullState.isPreview = false;
        fullState.title = QStringLiteral("VisionQuest");
        emit bridge.detailsSynced(fullState);
        QVERIFY(!details.loading());
        QVERIFY(details.hasContent());
        QCOMPARE(details.title(), QStringLiteral("VisionQuest"));
    }

    void detailsUserRatingProjectsAndIgnoresStaleUpdates() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::DetailsController details(&bridge);
        QSignalSpy streamsSpy(&details, &stremio::qt::DetailsController::streamsChanged);

        stremio::qt::DetailsSyncState fullState;
        fullState.mediaId = QStringLiteral("tt01");
        fullState.userRating = stremio::qt::DetailsUserRatingState {
            .mediaId = QStringLiteral("tt01"),
            .supported = true,
            .loading = false,
            .status = QStringLiteral("liked"),
            .error = {},
        };
        emit bridge.detailsSynced(fullState);
        QVERIFY(details.userRatingSupported());
        QCOMPARE(details.userRating(), QStringLiteral("liked"));
        QVERIFY(!details.userRatingLoading());
        QVERIFY(details.userRatingError().isEmpty());

        // Loading patch applies without disturbing streams.
        emit bridge.detailsUserRatingUpdated(stremio::qt::DetailsUserRatingState {
            .mediaId = QStringLiteral("tt01"),
            .supported = true,
            .loading = true,
            .status = QStringLiteral("liked"),
            .error = {},
        });
        QVERIFY(details.userRatingLoading());
        QCOMPARE(details.userRating(), QStringLiteral("liked"));

        // A patch for another title is stale and must be ignored.
        emit bridge.detailsUserRatingUpdated(stremio::qt::DetailsUserRatingState {
            .mediaId = QStringLiteral("tt99"),
            .supported = true,
            .loading = false,
            .status = QStringLiteral("loved"),
            .error = {},
        });
        QCOMPARE(details.userRating(), QStringLiteral("liked"));
        QVERIFY(details.userRatingLoading());

        // Error state stays supported so the user can retry.
        emit bridge.detailsUserRatingUpdated(stremio::qt::DetailsUserRatingState {
            .mediaId = QStringLiteral("tt01"),
            .supported = true,
            .loading = false,
            .status = QStringLiteral(""),
            .error = QStringLiteral("Your rating couldn't be updated. Please try again."),
        });
        QVERIFY(details.userRatingSupported());
        QVERIFY(!details.userRatingLoading());
        QCOMPARE(details.userRatingError(), QStringLiteral("Your rating couldn't be updated. Please try again."));
        QCOMPARE(streamsSpy.count(), 0);

        // Profile cleanup resets rating state.
        emit bridge.profileSwitchedCleanup();
        QVERIFY(!details.userRatingSupported());
        QCOMPARE(details.userRating(), QStringLiteral(""));
        QVERIFY(details.userRatingError().isEmpty());

        // Logout also resets it.
        emit bridge.detailsSynced(fullState);
        QVERIFY(details.userRatingSupported());
        emit bridge.loggedOut();
        QVERIFY(!details.userRatingSupported());
        QCOMPARE(details.userRating(), QStringLiteral(""));
    }

    void controllersDiscardStaleStateAndKeepSubmittedSearchStable() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::AddonsController addons(&bridge);
        stremio::qt::CalendarController calendar(&bridge);
        stremio::qt::DetailsController details(&bridge);
        stremio::qt::ProfilePickerController profiles(&bridge);
        stremio::qt::SearchController search(&bridge);

        addons.setSource(QStringLiteral("Community"));
        QSignalSpy filtersSpy(&addons, &stremio::qt::AddonsController::filtersChanged);
        emit bridge.profileSwitchedCleanup();
        QCOMPARE(addons.activeSource(), QStringLiteral("Installed"));
        QCOMPARE(filtersSpy.count(), 1);

        emit bridge.communityAddonsLoading();
        QVERIFY(addons.communityLoading());
        stremio::qt::AddonItemEntry staleAddon;
        staleAddon.name = QStringLiteral("Stale");
        emit bridge.communityAddonsLoaded({staleAddon}, true, false, std::numeric_limits<std::uint64_t>::max());
        emit bridge.communityAddonsUnavailable(QStringLiteral("Stale failure"),
                                               std::numeric_limits<std::uint64_t>::max());
        QVERIFY(addons.communityLoading());
        QCOMPARE(addons.itemsModel()->count(), 0);

        stremio::qt::CalendarCellEntry cell;
        cell.blank = false;
        cell.day = 4;
        stremio::qt::CalendarMediaItemEntry calendarItem;
        calendarItem.metaId = QStringLiteral("tt01");
        cell.items = {calendarItem};
        stremio::qt::CalendarSyncState calendarState;
        calendarState.selectedYear = 2026;
        calendarState.selectedMonth = QStringLiteral("December");
        calendarState.previousMonth = QStringLiteral("November");
        calendarState.nextMonth = QStringLiteral("January");
        calendarState.rowCount = 1;
        calendarState.cells = {cell};
        emit bridge.calendarSynced(calendarState);
        QCOMPARE(calendar.selectedMonth(), QStringLiteral("December"));
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 1);
        emit bridge.profileSwitchedCleanup();
        QVERIFY(calendar.selectedMonth().isEmpty());
        QCOMPARE(calendar.cellsModel()->count(), 0);
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 0);
        emit bridge.calendarSynced(calendarState);
        QCOMPARE(calendar.selectedMonth(), QStringLiteral("December"));

        stremio::qt::StreamEntry stream;
        stream.streamId = QStringLiteral("s1");
        stream.provider = QStringLiteral("Torrentio");
        emit bridge.streamsSynced({stream}, {QStringLiteral("All"), QStringLiteral("Torrentio")});
        details.setActiveProvider(QStringLiteral("Torrentio"));
        emit bridge.rankingSettingsUpdated(QStringLiteral("Quality"), true);
        emit bridge.detailsLoadingChanged(true);
        QCOMPARE(details.streamsModel()->count(), 0);
        QVERIFY(details.providers().isEmpty());
        QCOMPARE(details.activeProvider(), QStringLiteral("All"));
        emit bridge.profileSwitchedCleanup();
        QCOMPARE(details.rankingMode(), QStringLiteral("Quality"));
        QVERIFY(details.showFilteredStreams());

        emit bridge.profileManagerMessageReceived(QStringLiteral("Could not switch profile: PIN is incorrect"));
        QCOMPARE(profiles.managerMessage(), QStringLiteral("Could not switch profile: PIN is incorrect"));
        QVERIFY(!profiles.managerIsSuccess());
        QVERIFY(!profiles.managerIsWarning());

        stremio::qt::SearchSuggestionEntry suggestion;
        suggestion.title = QStringLiteral("Existing suggestion");
        emit bridge.searchLocalSynced({suggestion});
        emit bridge.searchSubmitted(QStringLiteral("submitted query"));
        search.editQuery(QStringLiteral("draft query"));
        QCOMPARE(search.query(), QStringLiteral("draft query"));
        QCOMPARE(search.submittedQuery(), QStringLiteral("submitted query"));
    }

    void libraryControllerUpdatesStateAndContinueWatchingMode() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::LibraryController library(&bridge);

        QCOMPARE(library.types(), QStringList({QStringLiteral("All"), QStringLiteral("Movies"),
                                               QStringLiteral("Series"), QStringLiteral("Others")}));
        QCOMPARE(library.sortOptions().size(), 6);
        QCOMPARE(library.activeType(), QStringLiteral("All"));
        QCOMPARE(library.activeSort(), QStringLiteral("Last Watched"));
        QVERIFY(!library.continueWatchingMode());
        QCOMPARE(library.itemsModel()->count(), 0);

        stremio::qt::LibrarySyncState state;
        state.hasNextPage = true;
        state.authenticated = true;
        state.hasActiveType = true;
        state.activeType = QStringLiteral("Series");
        state.activeSort = QStringLiteral("Most Watched");
        state.items = {stremio::qt::MediaCardEntry {
            .mediaId = QStringLiteral("tt0903747"),
            .mediaType = QStringLiteral("series"),
            .videoId = QStringLiteral("tt0903747:1:1"),
            .title = QStringLiteral("Breaking Bad"),
            .posterUrl = QString(),
            .description = QStringLiteral("series"),
            .showCheckmark = false,
            .showProgress = true,
            .progressValue = 0.45F,
            .newVideos = 3,
            .canPlay = true,
        }};
        emit bridge.librarySynced(state);

        QVERIFY(library.hasNextPage());
        QVERIFY(library.authenticated());
        QCOMPARE(library.activeType(), QStringLiteral("Series"));
        QCOMPARE(library.activeSort(), QStringLiteral("Most Watched"));
        QCOMPARE(library.itemsModel()->count(), 1);

        QSignalSpy libraryChangedSpy(&library, &stremio::qt::LibraryController::libraryChanged);
        emit bridge.libraryMetaUpdated(true, true);
        QCOMPARE(libraryChangedSpy.count(), 1);

        emit bridge.libraryMetaUpdated(false, true);
        QVERIFY(!library.hasNextPage());
        QVERIFY(library.authenticated());

        emit bridge.libraryContinueWatchingModeChanged(true);
        QVERIFY(library.continueWatchingMode());

        QSignalSpy resetSpy(&library, &stremio::qt::LibraryController::resetScrollRequested);
        emit bridge.libraryResetScroll();
        QCOMPARE(resetSpy.count(), 1);

        emit bridge.profileSwitchedCleanup();
        QCOMPARE(library.itemsModel()->count(), 0);
        QVERIFY(!library.continueWatchingMode());
        QCOMPARE(library.activeType(), QStringLiteral("All"));
        QCOMPARE(library.activeSort(), QStringLiteral("Last Watched"));
    }

    void calendarControllerTracksMonthGridAndSelectedDay() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::CalendarController calendar(&bridge);

        QVERIFY(!calendar.loading());
        QCOMPARE(calendar.cellsModel()->count(), 0);
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 0);

        emit bridge.calendarLoadingChanged(true);
        QVERIFY(calendar.loading());

        stremio::qt::CalendarSyncState state;
        state.selectedYear = 2026;
        state.selectedMonth = QStringLiteral("December");
        state.previousMonth = QStringLiteral("November");
        state.nextMonth = QStringLiteral("January");
        state.rowCount = 1;
        state.cells = {
            stremio::qt::CalendarCellEntry {
                .blank = true,
                .day = 0,
                .today = false,
                .items = {},
            },
            stremio::qt::CalendarCellEntry {
                .blank = false,
                .day = 7,
                .today = true,
                .items =
                    {
                        stremio::qt::CalendarMediaItemEntry {
                            .metaId = QStringLiteral("tt0944947"),
                            .mediaType = QStringLiteral("series"),
                            .videoId = QStringLiteral("tt0944947:1:1"),
                            .title = QStringLiteral("Game of Thrones"),
                            .episodeTitle = QStringLiteral("Winter Is Coming"),
                            .season = 1,
                            .episode = 1,
                            .posterUrl = QStringLiteral("https://example.com/got.jpg"),
                        },
                    },
            },
            stremio::qt::CalendarCellEntry {
                .blank = false,
                .day = 8,
                .today = false,
                .items = {},
            },
        };

        emit bridge.calendarSynced(state);
        QVERIFY(!calendar.loading());
        QCOMPARE(calendar.selectedYear(), 2026);
        QCOMPARE(calendar.selectedMonth(), QStringLiteral("December"));
        QCOMPARE(calendar.previousMonth(), QStringLiteral("November"));
        QCOMPARE(calendar.nextMonth(), QStringLiteral("January"));
        QCOMPARE(calendar.rowCount(), 1);
        QCOMPARE(calendar.cellsModel()->count(), 3);
        // Auto-selects today (day 7)
        QCOMPARE(calendar.selectedDay(), 7);
        QVERIFY(calendar.selectedDayIsToday());
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 1);
        QCOMPARE(calendar.selectedDayItemsModel()
                     ->data(calendar.selectedDayItemsModel()->index(0), stremio::qt::CalendarItemListModel::TitleRole)
                     .toString(),
                 QStringLiteral("Game of Thrones"));
        QCOMPARE(
            calendar.selectedDayItemsModel()
                ->data(calendar.selectedDayItemsModel()->index(0), stremio::qt::CalendarItemListModel::EpisodeTitleRole)
                .toString(),
            QStringLiteral("Winter Is Coming"));
        QCOMPARE(calendar.selectedDayItemsModel()
                     ->data(calendar.selectedDayItemsModel()->index(0), stremio::qt::CalendarItemListModel::SeasonRole)
                     .toInt(),
                 1);
        QCOMPARE(calendar.selectedDayItemsModel()
                     ->data(calendar.selectedDayItemsModel()->index(0), stremio::qt::CalendarItemListModel::EpisodeRole)
                     .toInt(),
                 1);

        // Selecting day 8 updates selectedDay and clears selectedDayItemsModel
        calendar.selectDay(8);
        QCOMPARE(calendar.selectedDay(), 8);
        QVERIFY(!calendar.selectedDayIsToday());
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 0);
        QVERIFY(calendar.cellsModel()
                    ->data(calendar.cellsModel()->index(2), stremio::qt::CalendarCellListModel::SelectedRole)
                    .toBool());

        // Blank day selection is ignored
        calendar.selectDay(0);
        QCOMPARE(calendar.selectedDay(), 8);

        emit bridge.profileSwitchedCleanup();
        QCOMPARE(calendar.cellsModel()->count(), 0);
        QCOMPARE(calendar.selectedDayItemsModel()->count(), 0);
        QCOMPARE(calendar.selectedDay(), 0);
        QCOMPARE(calendar.selectedYear(), 0);
    }

    void addonsControllerFiltersAndTracksDetailsState() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::AddonsController addons(&bridge);

        QCOMPARE(addons.activeSource(), QStringLiteral("Installed"));
        QCOMPARE(addons.activeType(), QStringLiteral("All"));
        QVERIFY(addons.canMutateAddons());
        QCOMPARE(addons.itemsModel()->count(), 0);

        // A restricted sub-profile locks add-on mutations.
        emit bridge.addonPermissionsUpdated(true, false);
        QVERIFY(addons.addonsLocked());
        QVERIFY(!addons.canManageAddons());
        QVERIFY(!addons.canMutateAddons());

        emit bridge.addonPermissionsUpdated(false, true);
        QVERIFY(addons.canMutateAddons());

        stremio::qt::AddonItemEntry cinemeta;
        cinemeta.id = QStringLiteral("com.stremio.cinemeta");
        cinemeta.name = QStringLiteral("Cinemeta");
        cinemeta.version = QStringLiteral("v.3.0.14");
        cinemeta.isInstalled = true;
        cinemeta.transportUrl = QStringLiteral("https://v3-cinemeta.strem.io/manifest.json");
        cinemeta.typesLabel = QStringLiteral("Movie & Series");
        cinemeta.supportsMovie = true;
        cinemeta.supportsSeries = true;
        cinemeta.official = true;
        cinemeta.protectedAddon = true;

        stremio::qt::AddonItemEntry openSubtitles;
        openSubtitles.id = QStringLiteral("org.stremio.opensubtitles");
        openSubtitles.name = QStringLiteral("OpenSubtitles");
        openSubtitles.version = QStringLiteral("v.1.0.0");
        openSubtitles.isInstalled = false;
        openSubtitles.transportUrl = QStringLiteral("https://opensubtitles.strem.io/manifest.json");
        openSubtitles.typesLabel = QStringLiteral("Subtitles");
        openSubtitles.configurable = true;
        openSubtitles.official = true;

        stremio::qt::AddonsSyncState syncState;
        syncState.hasNextPage = true;
        syncState.items = {cinemeta, openSubtitles};
        emit bridge.addonsSynced(syncState);

        QCOMPARE(addons.itemsModel()->count(), 1);
        QCOMPARE(
            addons.itemsModel()->data(addons.itemsModel()->index(0), stremio::qt::AddonListModel::NameRole).toString(),
            QStringLiteral("Cinemeta"));
        QVERIFY(addons.itemsModel()
                    ->data(addons.itemsModel()->index(0), stremio::qt::AddonListModel::ProtectedAddonRole)
                    .toBool());

        addons.setSource(QStringLiteral("Official"));
        QVERIFY(addons.hasNextPage());
        QCOMPARE(addons.itemsModel()->count(), 2);

        addons.setType(QStringLiteral("Other"));
        QCOMPARE(addons.itemsModel()->count(), 1);
        QCOMPARE(
            addons.itemsModel()->data(addons.itemsModel()->index(0), stremio::qt::AddonListModel::NameRole).toString(),
            QStringLiteral("OpenSubtitles"));

        addons.openAddAddonModal();
        QVERIFY(addons.detailsOpen());
        QVERIFY(addons.addMode());

        stremio::qt::AddonDetailsSyncState detailsState;
        detailsState.loading = false;
        detailsState.hasAddon = true;
        detailsState.addon = openSubtitles;
        detailsState.configurable = true;
        emit bridge.addonDetailsSynced(detailsState);
        QCOMPARE(addons.detailsName(), QStringLiteral("OpenSubtitles"));
        QVERIFY(addons.detailsConfigurable());
        QVERIFY(!addons.detailsIsInstalled());

        addons.closeDetails();
        QVERIFY(!addons.detailsOpen());

        emit bridge.profileSwitchedCleanup();
        QCOMPARE(addons.itemsModel()->count(), 0);
    }

    void settingsControllerTracksSyncedStateAndDefaults() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::SettingsController settings(&bridge);

        QVERIFY(settings.interfaceLanguageOptions().isEmpty());

        stremio::qt::SettingsBootstrapState bootstrap;
        bootstrap.interfaceLanguageOptions = {QStringLiteral("English"), QStringLiteral("Spanish")};
        emit bridge.settingsBootstrapped(bootstrap);
        QCOMPARE(settings.interfaceLanguageOptions().size(), 2);

        stremio::qt::SettingsSyncState sync;
        sync.interfaceLanguage = QStringLiteral("Spanish");
        sync.subtitlesLanguage = QStringLiteral("English");
        sync.audioLanguage = QStringLiteral("English");
        sync.hardwareAcceleration = true;
        sync.bingeWatching = true;
        sync.discordRpcEnabled = false;
        sync.hideSpoilers = true;
        sync.gamepadSupport = false;
        sync.traktAuthenticated = true;
        sync.streamingServerUrls = {QStringLiteral("https://server.example:11470")};
        sync.streamingHttpsEndpoint = QStringLiteral("https://remote.example");
        sync.streamingTranscodeProfile = QStringLiteral("Disabled");
        emit bridge.settingsSynced(sync);
        QCOMPARE(settings.interfaceLanguage(), QStringLiteral("Spanish"));
        QVERIFY(settings.hardwareAcceleration());
        QVERIFY(settings.bingeWatching());
        QVERIFY(settings.hideSpoilers());
        QVERIFY(settings.traktAuthenticated());
        QCOMPARE(settings.streamingServerUrls().size(), 1);
        QCOMPARE(settings.streamingHttpsEndpoint(), QStringLiteral("https://remote.example"));

        stremio::qt::StreamingServerConfigState config;
        config.cacheSize = QStringLiteral("10 GB");
        config.seeding = true;
        config.dht = false;
        config.pex = true;
        config.lsd = false;
        config.serverVersion = QStringLiteral("2.0.0");
        config.torrentProfile = QStringLiteral("Ultra Fast");
        emit bridge.streamingServerConfigUpdated(config);
        QCOMPARE(settings.cacheSize(), QStringLiteral("10 GB"));
        QVERIFY(settings.seedingEnabled());
        QVERIFY(!settings.dhtEnabled());
        QVERIFY(settings.pexEnabled());
        QCOMPARE(settings.torrentProfile(), QStringLiteral("Ultra Fast"));

        emit bridge.torrentCacheSizeUpdated(QStringLiteral("20 GB"));
        QCOMPARE(settings.cacheSize(), QStringLiteral("20 GB"));

        // Invokables without a live session are safe no-ops and keep
        // the synced state untouched.
        settings.setBingeWatching(false);
        settings.changeInterfaceLanguage(QStringLiteral("English"));
        settings.clearSearchHistory();
        settings.toggleTrakt();
        settings.exportData();
        settings.addStreamingServerUrl(QStringLiteral("https://example.com"));
        settings.applyCacheSettings(2.5);
        QVERIFY(settings.bingeWatching());
        QCOMPARE(settings.interfaceLanguage(), QStringLiteral("Spanish"));

        emit bridge.profileSwitchedCleanup();
        QCOMPARE(settings.interfaceLanguage(), QStringLiteral(""));
        // Bootstrap language options and the streaming-server config
        // are startup snapshots Rust does not re-send on a profile
        // switch, so they must survive the reset.
        QCOMPARE(settings.interfaceLanguageOptions().size(), 2);
        QCOMPARE(settings.cacheSize(), QStringLiteral("20 GB"));
        QVERIFY(settings.seedingEnabled());
        QCOMPARE(settings.torrentProfile(), QStringLiteral("Ultra Fast"));
        QCOMPARE(settings.serverVersion(), QStringLiteral("2.0.0"));
    }

    void settingsMutatorsFlipOnlyTheirOwnFieldOnDispatchSuccess() {
        // Forced dispatch reports success without a live Rust session.
        // Every setter must move exactly its own property (a
        // copy-pasted member assignment flips the wrong field) and
        // emit its change signal once per actual change.
        stremio::qt::BridgeClient bridge;
        bridge.setForcedDispatchResultForTest(true);
        stremio::qt::SettingsController settings(&bridge);
        QSignalSpy settingsSpy(&settings, &stremio::qt::SettingsController::settingsChanged);
        QSignalSpy streamingSpy(&settings, &stremio::qt::SettingsController::streamingChanged);
        QSignalSpy tidbSpy(&settings, &stremio::qt::SettingsController::tidbChanged);

        // Profile-synced booleans start from the member defaults, which
        // mirror upstream Settings::default().
        settings.setHardwareAcceleration(false);
        QVERIFY(!settings.hardwareAcceleration());
        QVERIFY(settings.bingeWatching());
        settings.setBingeWatching(false);
        QVERIFY(!settings.bingeWatching());
        QVERIFY(!settings.hardwareAcceleration());
        settings.setDiscordRpcEnabled(true);
        QVERIFY(settings.discordRpcEnabled());
        settings.setHideSpoilers(true);
        QVERIFY(settings.hideSpoilers());
        QVERIFY(settings.discordRpcEnabled());
        settings.setGamepadSupport(true);
        QVERIFY(settings.gamepadSupport());
        QVERIFY(settings.playInBackground());
        settings.setPlayInBackground(false);
        QVERIFY(!settings.playInBackground());
        settings.setPauseOnMinimize(true);
        QVERIFY(settings.pauseOnMinimize());
        QVERIFY(settings.quitOnClose());
        settings.setQuitOnClose(false);
        QVERIFY(!settings.quitOnClose());
        settings.setEscExitFullscreen(false);
        QVERIFY(!settings.escExitFullscreen());
        settings.setBoardSpotlightEnabled(true);
        QVERIFY(settings.boardSpotlightEnabled());
        settings.setBoardSpotlightShowCatalogRows(false);
        QVERIFY(!settings.boardSpotlightShowCatalogRows());
        QCOMPARE(settingsSpy.count(), 11);

        // Re-setting the current value is not a change: no signal.
        settings.setHideSpoilers(true);
        settings.setBingeWatching(false);
        QCOMPARE(settingsSpy.count(), 11);

        // Streaming-server toggles start from a seeded server config.
        stremio::qt::StreamingServerConfigState config;
        config.seeding = true;
        config.dht = true;
        config.btValidateHttpsTrackers = true;
        config.btSsrfMitigation = true;
        config.btEncryptionMode = QStringLiteral("Allow");
        config.btProxyType = QStringLiteral("None");
        emit bridge.streamingServerConfigUpdated(config);
        streamingSpy.clear();

        settings.setSeedingEnabled(false);
        QVERIFY(!settings.seedingEnabled());
        QVERIFY(settings.dhtEnabled());
        settings.setDhtEnabled(false);
        QVERIFY(!settings.dhtEnabled());
        settings.setPexEnabled(true);
        QVERIFY(settings.pexEnabled());
        QVERIFY(!settings.lsdEnabled());
        settings.setLsdEnabled(true);
        QVERIFY(settings.lsdEnabled());
        settings.setProxyStreamsEnabled(true);
        QVERIFY(settings.proxyStreamsEnabled());
        settings.setBtAnonymousMode(true);
        QVERIFY(settings.btAnonymousMode());
        settings.setBtAllowMultipleConnectionsPerIp(true);
        QVERIFY(settings.btAllowMultipleConnectionsPerIp());
        settings.setBtValidateHttpsTrackers(false);
        QVERIFY(!settings.btValidateHttpsTrackers());
        settings.setBtSsrfMitigation(false);
        QVERIFY(!settings.btSsrfMitigation());
        settings.setBtProxyHostnames(true);
        QVERIFY(settings.btProxyHostnames());
        settings.setBtProxyPeerConnections(true);
        QVERIFY(settings.btProxyPeerConnections());
        QVERIFY(!settings.btProxyTrackerConnections());
        settings.setBtProxyTrackerConnections(true);
        QVERIFY(settings.btProxyTrackerConnections());
        settings.setBtProxySendHostInConnect(true);
        QVERIFY(settings.btProxySendHostInConnect());
        settings.changeBtEncryptionMode(QStringLiteral("Require"));
        QCOMPARE(settings.btEncryptionMode(), QStringLiteral("Require"));
        settings.changeBtProxyType(QStringLiteral("SOCKS5"));
        QCOMPARE(settings.btProxyType(), QStringLiteral("SOCKS5"));
        settings.changeBtProxyHost(QStringLiteral("  proxy.example "));
        QCOMPARE(settings.btProxyHost(), QStringLiteral("proxy.example"));
        settings.changeBtProxyPort(1080);
        QCOMPARE(settings.btProxyPort(), 1080);
        settings.changeBtProxyUsername(QStringLiteral(" alice "));
        QCOMPARE(settings.btProxyUsername(), QStringLiteral("alice"));
        settings.changeBtProxyPassword(QStringLiteral("s3cr et"));
        QCOMPARE(settings.btProxyPassword(), QStringLiteral("s3cr et"));
        QCOMPARE(streamingSpy.count(), 19);

        // Combined saves update both fields with a single emission, so
        // bound fields never re-render from a half-saved pair.
        streamingSpy.clear();
        settings.changeBtProxyHostPort(QStringLiteral("  other.example "), QStringLiteral(" 9090 "));
        QCOMPARE(settings.btProxyHost(), QStringLiteral("other.example"));
        QCOMPARE(settings.btProxyPort(), 9090);
        QCOMPARE(streamingSpy.count(), 1);
        settings.changeBtProxyCredentials(QStringLiteral(" bob "), QStringLiteral("pw2"));
        QCOMPARE(settings.btProxyUsername(), QStringLiteral("bob"));
        QCOMPARE(settings.btProxyPassword(), QStringLiteral("pw2"));
        QCOMPARE(streamingSpy.count(), 2);
        settings.changeBtProxyHostPort(QStringLiteral("bad.example"), QStringLiteral("abc"));
        QCOMPARE(settings.btProxyHost(), QStringLiteral("other.example"));
        QCOMPARE(settings.btProxyPort(), 9090);
        QCOMPARE(streamingSpy.count(), 2);

        // TIDB visibility toggles flip independently.
        settings.setTidbShowIntro(false);
        QVERIFY(!settings.tidbShowIntro());
        QVERIFY(settings.tidbShowRecap());
        settings.setTidbShowRecap(false);
        QVERIFY(!settings.tidbShowRecap());
        settings.setTidbShowCredits(false);
        QVERIFY(!settings.tidbShowCredits());
        settings.setTidbShowPreview(false);
        QVERIFY(!settings.tidbShowPreview());
        QCOMPARE(tidbSpy.count(), 4);
    }

    void settingsRejectedDispatchKeepsSyncedState() {
        // Without a successful dispatch (no live session), no mutator
        // may move local state: the UI must keep showing the last
        // synced values instead of an optimistic lie Rust never stored.
        stremio::qt::BridgeClient bridge;
        stremio::qt::SettingsController settings(&bridge);

        stremio::qt::SettingsSyncState sync;
        sync.bingeWatching = true;
        sync.hardwareAcceleration = true;
        sync.interfaceScale = 125;
        sync.streamingServerUrl = QStringLiteral("http://127.0.0.1:11470/");
        emit bridge.settingsSynced(sync);
        stremio::qt::StreamingServerConfigState config;
        config.seeding = true;
        config.btEncryptionMode = QStringLiteral("Allow");
        config.btProxyPort = 8080;
        emit bridge.streamingServerConfigUpdated(config);

        settings.setBingeWatching(false);
        settings.setHardwareAcceleration(false);
        settings.changeInterfaceScale(150);
        settings.setSeedingEnabled(false);
        settings.changeBtProxyPort(1080);
        settings.setTidbShowIntro(false);
        settings.selectStreamingServerUrl(QStringLiteral("https://server.example:11470"));
        settings.changeCacheRoot(QStringLiteral("/var/cache"));
        settings.changeBtEncryptionMode(QStringLiteral("Require"));

        QVERIFY(settings.bingeWatching());
        QVERIFY(settings.hardwareAcceleration());
        QCOMPARE(settings.interfaceScale(), 125);
        QVERIFY(settings.seedingEnabled());
        QCOMPARE(settings.btProxyPort(), 8080);
        QVERIFY(settings.tidbShowIntro());
        QCOMPARE(settings.streamingServerUrl(), QStringLiteral("http://127.0.0.1:11470/"));
        QVERIFY(settings.cacheRoot().isEmpty());
        QCOMPARE(settings.btEncryptionMode(), QStringLiteral("Allow"));
    }

    void settingsControllerNormalizesInputsAtTheQtBoundary() {
        stremio::qt::BridgeClient bridge;
        bridge.setForcedDispatchResultForTest(true);
        stremio::qt::SettingsController settings(&bridge);

        // Interface scale: only the advertised options are valid;
        // anything else resets to 100 rather than storing garbage.
        settings.changeInterfaceScale(125);
        QCOMPARE(settings.interfaceScale(), 125);
        settings.changeInterfaceScale(137);
        QCOMPARE(settings.interfaceScale(), 100);
        settings.changeInterfaceScale(75);
        QCOMPARE(settings.interfaceScale(), 75);
        settings.stepInterfaceScale(1);
        QCOMPARE(settings.interfaceScale(), 100);
        settings.stepInterfaceScale(-1);
        QCOMPARE(settings.interfaceScale(), 75);
        settings.stepInterfaceScale(-1);
        QCOMPARE(settings.interfaceScale(), 75);
        settings.changeInterfaceScale(175);
        settings.stepInterfaceScale(1);
        QCOMPARE(settings.interfaceScale(), 175);
        // delta==0 is the Ctrl+0 reset shortcut from Main.qml: it
        // always returns to 100%, it is not a no-op step.
        settings.changeInterfaceScale(150);
        settings.stepInterfaceScale(0);
        QCOMPARE(settings.interfaceScale(), 100);

        // "Custom" torrent profile is a derived label, not a preset:
        // selecting it must not dispatch or move local state. Real
        // presets also await the server echo before updating.
        stremio::qt::StreamingServerConfigState config;
        config.torrentProfile = QStringLiteral("Fast");
        emit bridge.streamingServerConfigUpdated(config);
        settings.changeTorrentProfile(QStringLiteral("Custom"));
        QCOMPARE(settings.torrentProfile(), QStringLiteral("Fast"));
        settings.changeTorrentProfile(QStringLiteral("Ultra Fast"));
        QCOMPARE(settings.torrentProfile(), QStringLiteral("Fast"));

        // Server URL selection is optimistic only for http(s) URLs.
        settings.selectStreamingServerUrl(QStringLiteral("https://server.example:11470"));
        QCOMPARE(settings.streamingServerUrl(), QStringLiteral("https://server.example:11470"));
        QCOMPARE(settings.streamingServerStatus(), QStringLiteral("Loading"));
        settings.selectStreamingServerUrl(QStringLiteral("ftp://server.example"));
        QCOMPARE(settings.streamingServerUrl(), QStringLiteral("https://server.example:11470"));
        settings.selectStreamingServerUrl(QStringLiteral("not a url"));
        QCOMPARE(settings.streamingServerUrl(), QStringLiteral("https://server.example:11470"));

        QVERIFY(settings.isDefaultStreamingServerUrl(QStringLiteral("http://127.0.0.1:11470")));
        QVERIFY(settings.isDefaultStreamingServerUrl(QStringLiteral("http://127.0.0.1:11470/")));
        QVERIFY(settings.isDefaultStreamingServerUrl(QStringLiteral("  http://127.0.0.1:11470/ ")));
        QVERIFY(!settings.isDefaultStreamingServerUrl(QStringLiteral("https://127.0.0.1:11470/")));
        QVERIFY(!settings.isDefaultStreamingServerUrl(QStringLiteral("http://127.0.0.1:11471/")));
        QVERIFY(!settings.isDefaultStreamingServerUrl(QStringLiteral("not a url")));
        QVERIFY(!settings.isDefaultStreamingServerUrl(QString()));

        // Cache root: file:// URLs normalize to local paths and blanks
        // drop, but the displayed root is never optimistic: it retains
        // the last server-confirmed value until a config echo arrives.
        config.cacheRoot = QStringLiteral("/previous/cache");
        emit bridge.streamingServerConfigUpdated(config);
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        settings.changeCacheRoot(QStringLiteral("file:///tmp/cache"));
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        settings.changeCacheRoot(QString());
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        settings.changeCacheRoot(QStringLiteral("   "));
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        settings.changeCacheRoot(QStringLiteral(" /var/cache "));
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        settings.changeCacheRootUrl(QUrl(QStringLiteral("file:///tmp/other")));
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/previous/cache"));
        config.cacheRoot = QStringLiteral("/tmp/other");
        emit bridge.streamingServerConfigUpdated(config);
        QCOMPARE(settings.cacheRoot(), QStringLiteral("/tmp/other"));

        // Proxy port clamps into the u16 range at this boundary.
        settings.changeBtProxyPort(70000);
        QCOMPARE(settings.btProxyPort(), 65535);
        settings.changeBtProxyPort(-1);
        QCOMPARE(settings.btProxyPort(), 0);
        settings.changeBtProxyPort(8080);
        settings.changeBtProxyPortText(QStringLiteral("abc"));
        QCOMPARE(settings.btProxyPort(), 8080);
        settings.changeBtProxyPortText(QStringLiteral(" 123 "));
        QCOMPARE(settings.btProxyPort(), 123);
        settings.changeBtProxyPortText(QString());
        QCOMPARE(settings.btProxyPort(), 0);

        // Cache size local state moves only on the Rust echo
        // (torrentCacheSizeUpdated), never optimistically.
        emit bridge.torrentCacheSizeUpdated(QStringLiteral("10.0 GB"));
        settings.changeCacheSize(QStringLiteral("2.0 GB"));
        QCOMPARE(settings.cacheSize(), QStringLiteral("10.0 GB"));
        settings.changeCacheSize(QStringLiteral("banana"));
        QCOMPARE(settings.cacheSize(), QStringLiteral("10.0 GB"));
        emit bridge.torrentCacheSizeUpdated(QStringLiteral("2.0 GB"));
        QCOMPARE(settings.cacheSize(), QStringLiteral("2.0 GB"));

        // An echoed size outside the advertised options is appended
        // exactly once so the current value stays selectable.
        emit bridge.torrentCacheSizeUpdated(QStringLiteral("7.5 GB"));
        QVERIFY(settings.cacheSizeOptions().contains(QStringLiteral("7.5 GB")));
        QCOMPARE(settings.cacheSizeOptions().count(QStringLiteral("7.5 GB")), 1);
        emit bridge.torrentCacheSizeUpdated(QStringLiteral("Infinite"));
        QCOMPARE(settings.cacheSizeOptions().count(QStringLiteral("Infinite")), 1);
    }

    void settingsSyncNormalizesZeroScaleAndEmptyOptionLists() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::SettingsController settings(&bridge);

        stremio::qt::SettingsSyncState sync;
        sync.interfaceScale = 0;
        emit bridge.settingsSynced(sync);
        // A zero scale from an older payload means "unset": the UI
        // must fall back to 100, and empty option lists must still
        // offer the Disabled choice.
        QCOMPARE(settings.interfaceScale(), 100);
        QCOMPARE(settings.streamingHttpsEndpointOptions(), QStringList {QStringLiteral("Disabled")});
        QCOMPARE(settings.streamingTranscodeProfileOptions(), QStringList {QStringLiteral("Disabled")});

        sync.streamingHttpsEndpointOptions = {QStringLiteral("Disabled"), QStringLiteral("https://gw.example")};
        sync.streamingTranscodeProfileOptions = {QStringLiteral("Disabled"), QStringLiteral("quicksync")};
        emit bridge.settingsSynced(sync);
        QCOMPARE(settings.streamingHttpsEndpointOptions().size(), 2);
        QCOMPARE(settings.streamingTranscodeProfileOptions().size(), 2);
    }

    void settingsProfileResetRestoresUpstreamDefaults() {
        // handleProfileReset's per-profile fields mirror stremio-core
        // Settings::default(); everything else is cleared.
        stremio::qt::BridgeClient bridge;
        stremio::qt::SettingsController settings(&bridge);

        stremio::qt::SettingsSyncState sync;
        sync.interfaceLanguage = QStringLiteral("Deutsch");
        sync.hardwareAcceleration = false;
        sync.bingeWatching = false;
        sync.discordRpcEnabled = true;
        sync.hideSpoilers = true;
        sync.gamepadSupport = true;
        sync.playInBackground = false;
        sync.pauseOnMinimize = true;
        sync.quitOnClose = false;
        sync.escExitFullscreen = false;
        sync.boardSpotlightEnabled = true;
        sync.boardSpotlightShowCatalogRows = false;
        sync.interfaceScale = 150;
        sync.userId = QStringLiteral("user-1");
        sync.traktAuthenticated = true;
        sync.streamingServerUrl = QStringLiteral("https://server.example:11470/");
        sync.streamingServerUrls = {QStringLiteral("https://server.example:11470/")};
        sync.streamingServerStatus = QStringLiteral("Online");
        sync.streamingHttpsEndpoint = QStringLiteral("https://gw.example");
        sync.streamingHttpsEndpointOptions = {QStringLiteral("Disabled"), QStringLiteral("https://gw.example")};
        sync.streamingTranscodeProfile = QStringLiteral("quicksync");
        sync.streamingTranscodeProfileOptions = {QStringLiteral("Disabled"), QStringLiteral("quicksync")};
        sync.streamingRemoteUrl = QStringLiteral("wss://remote.example");
        emit bridge.settingsSynced(sync);

        emit bridge.profileSwitchedCleanup();

        QVERIFY(settings.interfaceLanguage().isEmpty());
        QVERIFY(settings.hardwareAcceleration());
        QVERIFY(settings.bingeWatching());
        QVERIFY(!settings.discordRpcEnabled());
        QVERIFY(!settings.hideSpoilers());
        QVERIFY(!settings.gamepadSupport());
        QVERIFY(settings.playInBackground());
        QVERIFY(!settings.pauseOnMinimize());
        QVERIFY(settings.quitOnClose());
        QVERIFY(settings.escExitFullscreen());
        QVERIFY(!settings.boardSpotlightEnabled());
        QVERIFY(settings.boardSpotlightShowCatalogRows());
        QCOMPARE(settings.interfaceScale(), 100);
        QVERIFY(settings.userId().isEmpty());
        QVERIFY(!settings.traktAuthenticated());
        QVERIFY(settings.streamingServerUrl().isEmpty());
        QVERIFY(settings.streamingServerUrls().isEmpty());
        QVERIFY(settings.streamingServerStatus().isEmpty());
        QVERIFY(settings.streamingHttpsEndpoint().isEmpty());
        QCOMPARE(settings.streamingHttpsEndpointOptions(), QStringList {QStringLiteral("Disabled")});
        QVERIFY(settings.streamingTranscodeProfile().isEmpty());
        QCOMPARE(settings.streamingTranscodeProfileOptions(), QStringList {QStringLiteral("Disabled")});
        QVERIFY(settings.streamingRemoteUrl().isEmpty());
    }

    void mediaCardListModelDropsDuplicateWhenSnapshotShrinks() {
        stremio::qt::MediaCardListModel model;

        const auto makeCard = [](const QString& mediaId, const QString& title) {
            stremio::qt::MediaCardEntry card;
            card.mediaId = mediaId;
            card.title = title;
            return card;
        };

        // Board catalogs can repeat an ID; shrinking [A, A, B] to
        // [A, B] must drop the surplus copy instead of stranding it.
        model.setCards({makeCard(QStringLiteral("a"), QStringLiteral("A1")),
                        makeCard(QStringLiteral("a"), QStringLiteral("A2")),
                        makeCard(QStringLiteral("b"), QStringLiteral("B"))});
        QCOMPARE(model.count(), 3);

        model.setCards(
            {makeCard(QStringLiteral("a"), QStringLiteral("A1")), makeCard(QStringLiteral("b"), QStringLiteral("B"))});
        QCOMPARE(model.count(), 2);
        QCOMPARE(model.data(model.index(0), stremio::qt::MediaCardListModel::MediaIdRole).toString(),
                 QStringLiteral("a"));
        QCOMPARE(model.data(model.index(1), stremio::qt::MediaCardListModel::MediaIdRole).toString(),
                 QStringLiteral("b"));
        QCOMPARE(model.data(model.index(1), stremio::qt::MediaCardListModel::TitleRole).toString(),
                 QStringLiteral("B"));
    }

    void mediaCardListModelSurvivesSnapshotSequencesUnderModelTester() {
        stremio::qt::MediaCardListModel model;
        QAbstractItemModelTester tester(&model);

        const auto makeCard = [](const QString& mediaId, const QString& title) {
            stremio::qt::MediaCardEntry card;
            card.mediaId = mediaId;
            card.title = title;
            return card;
        };
        const auto a = makeCard(QStringLiteral("a"), QStringLiteral("A"));
        const auto b = makeCard(QStringLiteral("b"), QStringLiteral("B"));
        const auto c = makeCard(QStringLiteral("c"), QStringLiteral("C"));
        const auto cUpdated = makeCard(QStringLiteral("c"), QStringLiteral("C updated"));
        const auto d = makeCard(QStringLiteral("d"), QStringLiteral("D"));

        model.setCards({a, b, c});
        const QPersistentModelIndex bIndex(model.index(1));
        QVERIFY(bIndex.isValid());

        const QVector<QVector<stremio::qt::MediaCardEntry>> sequences = {
            {b, c, a},           // rotate: moves, B lands at row 0
            {c},                 // shrink
            {cUpdated, c, d, a}, // duplicate id with changed fields + grow
            {},                  // clear via snapshot
            {makeCard(QStringLiteral("x"), QStringLiteral("X")), makeCard(QStringLiteral("y"), QStringLiteral("Y"))},
            {makeCard(QStringLiteral("x"), QStringLiteral("X")),
             makeCard(QStringLiteral("y"), QStringLiteral("Y"))}, // identical re-set
            {makeCard(QStringLiteral("y"), QStringLiteral("Y")),
             makeCard(QStringLiteral("x"), QStringLiteral("X"))}, // swap
        };
        for (const auto& snapshot : sequences) {
            model.setCards(snapshot);
            QCOMPARE(model.count(), snapshot.size());
            for (int row = 0; row < snapshot.size(); ++row) {
                QCOMPARE(model.data(model.index(row), stremio::qt::MediaCardListModel::MediaIdRole).toString(),
                         snapshot.at(row).mediaId);
                QCOMPARE(model.data(model.index(row), stremio::qt::MediaCardListModel::TitleRole).toString(),
                         snapshot.at(row).title);
            }
            if (snapshot.size() == 3 && snapshot.first().mediaId == QStringLiteral("b")) {
                QVERIFY(bIndex.isValid());
                QCOMPARE(bIndex.row(), 0);
            }
        }
    }

    void contentSettingsModelHandlesDuplicateKeysAndSequencesUnderModelTester() {
        stremio::qt::ContentSettingsModel model;
        QAbstractItemModelTester tester(&model);

        const auto makeItem = [](const QString& key, const QString& title) {
            stremio::qt::ContentSettingsItemEntry item;
            item.key = key;
            item.group = QStringLiteral("Board");
            item.effectiveTitle = title;
            item.defaultTitle = title;
            item.transportUrl = QStringLiteral("https://addon.example/manifest.json");
            return item;
        };
        const auto alpha = makeItem(QStringLiteral("k-alpha"), QStringLiteral("Alpha"));
        const auto alphaDuplicate = makeItem(QStringLiteral("k-alpha"), QStringLiteral("Alpha Duplicate"));
        const auto beta = makeItem(QStringLiteral("k-beta"), QStringLiteral("Beta"));
        const auto gamma = makeItem(QStringLiteral("k-gamma"), QStringLiteral("Gamma"));

        model.setGroupItems({alpha, beta, gamma});
        QCOMPARE(model.count(), 3);

        model.setGroupItems({gamma, beta, alpha});
        QCOMPARE(model.data(model.index(0), stremio::qt::ContentSettingsModel::KeyRole).toString(),
                 QStringLiteral("k-gamma"));

        // Regression: a repeated key used to walk the final comparison loop
        // past the end of the visible vector. First occurrence wins.
        model.setGroupItems({alpha, alphaDuplicate, beta});
        QCOMPARE(model.count(), 2);
        QCOMPARE(model.data(model.index(0), stremio::qt::ContentSettingsModel::KeyRole).toString(),
                 QStringLiteral("k-alpha"));
        QCOMPARE(model.data(model.index(0), stremio::qt::ContentSettingsModel::EffectiveTitleRole).toString(),
                 QStringLiteral("Alpha"));

        model.setGroupItems({});
        QCOMPARE(model.count(), 0);

        model.setGroupItems({alpha, beta, gamma});
        model.setSearchQuery(QStringLiteral("alp"));
        QCOMPARE(model.count(), 1);
        model.setSearchQuery(QString());
        QCOMPARE(model.count(), 3);
    }

    void addonListModelSurvivesSnapshotSequencesUnderModelTester() {
        stremio::qt::AddonListModel model;
        QAbstractItemModelTester tester(&model);

        const auto makeAddon = [](const QString& id) {
            stremio::qt::AddonItemEntry item;
            item.id = id;
            item.name = id;
            item.transportUrl = QStringLiteral("https://%1.example/manifest.json").arg(id);
            return item;
        };
        const auto a = makeAddon(QStringLiteral("a"));
        const auto b = makeAddon(QStringLiteral("b"));
        const auto c = makeAddon(QStringLiteral("c"));
        const auto d = makeAddon(QStringLiteral("d"));

        const QVector<QVector<stremio::qt::AddonItemEntry>> sequences = {
            {a, b}, {b, a}, {a}, {a, c, d}, {}, {b},
        };
        for (const auto& snapshot : sequences) {
            model.setItems(snapshot);
            QCOMPARE(model.count(), snapshot.size());
            for (int row = 0; row < snapshot.size(); ++row) {
                QCOMPARE(model.data(model.index(row), stremio::qt::AddonListModel::AddonIdRole).toString(),
                         snapshot.at(row).id);
            }
        }
    }

    void boardSectionModelSurvivesSnapshotSequencesUnderModelTester() {
        stremio::qt::BoardSectionModel model;
        QAbstractItemModelTester tester(&model);

        const auto makeSection = [](const QString& title) {
            stremio::qt::BoardSectionEntry section;
            section.title = title;
            section.rType = QStringLiteral("movie");
            stremio::qt::MediaCardEntry card;
            card.mediaId = title;
            card.title = title;
            section.items.append(card);
            return section;
        };
        const auto s1 = makeSection(QStringLiteral("S1"));
        const auto s2 = makeSection(QStringLiteral("S2"));
        const auto s3 = makeSection(QStringLiteral("S3"));
        const auto s4 = makeSection(QStringLiteral("S4"));
        const auto s5 = makeSection(QStringLiteral("S5"));

        const QVector<QVector<stremio::qt::BoardSectionEntry>> sequences = {
            {s1, s2}, {s2, s1}, {s1}, {}, {s3, s4, s5}, {s5, s4, s3, s2, s1},
        };
        for (const auto& snapshot : sequences) {
            model.setSections(snapshot);
            QCOMPARE(model.count(), snapshot.size());
            for (int row = 0; row < snapshot.size(); ++row) {
                QCOMPARE(model.data(model.index(row), stremio::qt::BoardSectionModel::TitleRole).toString(),
                         snapshot.at(row).title);
            }
        }
    }

    void bridgeCallbackConvertsBoardPayloadFieldByField() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::BoardController board(&bridge);
        const std::size_t token = bridge.callbackTokenForTest();
        QVERIFY(token != 0);

        // Sentinel-distinct values per field: any field swap in the
        // Rust->C++ conversion (title<->description, r_type<->media_type,
        // catalog_index<->new_videos, ...) fails a specific assertion.
        stremio::bridge::MediaCardData continueCard;
        continueCard.id = rust::String("tt01");
        continueCard.media_type = rust::String("movie");
        continueCard.video_id = rust::String("tt01:v1");
        continueCard.title = rust::String("Continue Title");
        continueCard.poster_url = rust::String("https://example.com/cont.jpg");
        continueCard.description = rust::String("desc-cont");
        continueCard.show_checkmark = true;
        continueCard.show_progress = true;
        continueCard.progress_value = 0.5F;
        continueCard.new_videos = 3;
        continueCard.can_play = true;

        stremio::bridge::MediaCardData sectionCard;
        sectionCard.id = rust::String("tt02");
        sectionCard.media_type = rust::String("series");
        sectionCard.video_id = rust::String("tt02:v2");
        sectionCard.title = rust::String("Section Title");
        sectionCard.poster_url = rust::String("https://example.com/sec.jpg");
        sectionCard.description = rust::String("desc-sec");
        sectionCard.show_checkmark = false;
        sectionCard.show_progress = true;
        sectionCard.progress_value = 0.25F;
        sectionCard.new_videos = 0;
        sectionCard.can_play = false;

        stremio::bridge::BoardSectionData section;
        section.title = rust::String("Popular");
        section.r_type = rust::String("series");
        section.catalog_id = rust::String("top");
        section.addon_base = rust::String("https://addon.example");
        section.catalog_index = 7;
        section.loading = false;
        section.error_message = rust::String("");
        section.items.push_back(sectionCard);
        section.is_continue_watching = false;
        section.poster_shape = rust::String("poster");

        stremio::bridge::SpotlightItemData spotlightItem;
        spotlightItem.id = rust::String("tt900");
        spotlightItem.media_type = rust::String("series");
        spotlightItem.video_id = rust::String("tt900:1:1");
        spotlightItem.title = rust::String("The Hunting Wives");
        spotlightItem.logo_url = rust::String("https://example.com/logo.png");
        spotlightItem.background_url = rust::String("https://example.com/bg.jpg");
        spotlightItem.poster_url = rust::String("https://example.com/poster.jpg");
        spotlightItem.description = rust::String("Spotlight description");
        spotlightItem.release_info = rust::String("2025-");
        spotlightItem.runtime = rust::String("53 min");
        spotlightItem.imdb_rating = rust::String("6.8");
        spotlightItem.genres.push_back(rust::String("Drama"));
        spotlightItem.genres.push_back(rust::String("Mystery"));
        spotlightItem.in_library = true;
        spotlightItem.watched = false;
        spotlightItem.has_trailer = true;

        stremio::bridge::BoardSyncData data;
        data.first_sync_complete = true;
        data.show_server_warning = true;
        data.spotlight_enabled = true;
        data.spotlight_loading = false;
        data.spotlight.push_back(spotlightItem);
        data.continue_watching.push_back(continueCard);
        data.sections.push_back(section);

        stremio::bridge::on_board_synced(token, data);
        QCoreApplication::processEvents();

        QVERIFY(board.showServerWarning());
        QVERIFY(board.spotlightEnabled());
        QVERIFY(!board.spotlightLoading());
        QVERIFY(board.hasSpotlight());
        auto* spotlight = board.spotlightModel();
        QCOMPARE(spotlight->count(), 1);
        const QModelIndex spotIdx = spotlight->index(0);
        QCOMPARE(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::MediaIdRole).toString(),
                 QStringLiteral("tt900"));
        QCOMPARE(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::TitleRole).toString(),
                 QStringLiteral("The Hunting Wives"));
        QCOMPARE(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::ImdbRatingRole).toString(),
                 QStringLiteral("6.8"));
        QCOMPARE(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::GenresTextRole).toString(),
                 QStringLiteral("Drama, Mystery"));
        QVERIFY(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::InLibraryRole).toBool());
        QVERIFY(spotlight->data(spotIdx, stremio::qt::SpotlightListModel::HasTrailerRole).toBool());
        auto* continueWatching = board.continueWatchingModel();
        QCOMPARE(continueWatching->count(), 1);
        const QModelIndex contIndex = continueWatching->index(0);
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::MediaIdRole).toString(),
                 QStringLiteral("tt01"));
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::MediaTypeRole).toString(),
                 QStringLiteral("movie"));
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::VideoIdRole).toString(),
                 QStringLiteral("tt01:v1"));
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::TitleRole).toString(),
                 QStringLiteral("Continue Title"));
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::PosterUrlRole).toString(),
                 QStringLiteral("https://example.com/cont.jpg"));
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::DescriptionRole).toString(),
                 QStringLiteral("desc-cont"));
        QVERIFY(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::ShowCheckmarkRole).toBool());
        QVERIFY(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::ShowProgressRole).toBool());
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::ProgressValueRole).toDouble(), 0.5);
        QCOMPARE(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::NewVideosRole).toInt(), 3);
        QVERIFY(continueWatching->data(contIndex, stremio::qt::MediaCardListModel::CanPlayRole).toBool());

        auto* sections = board.sectionsModel();
        QCOMPARE(sections->count(), 1);
        const QModelIndex sectionIndex = sections->index(0);
        QCOMPARE(sections->data(sectionIndex, stremio::qt::BoardSectionModel::TitleRole).toString(),
                 QStringLiteral("Popular"));
        QCOMPARE(sections->data(sectionIndex, stremio::qt::BoardSectionModel::MediaTypeRole).toString(),
                 QStringLiteral("series"));
        QCOMPARE(sections->data(sectionIndex, stremio::qt::BoardSectionModel::CatalogIdRole).toString(),
                 QStringLiteral("top"));
        QCOMPARE(sections->data(sectionIndex, stremio::qt::BoardSectionModel::CatalogIndexRole).toInt(), 7);
        QVERIFY(!sections->data(sectionIndex, stremio::qt::BoardSectionModel::LoadingRole).toBool());

        auto* sectionCards = qobject_cast<stremio::qt::MediaCardListModel*>(
            sections->data(sectionIndex, stremio::qt::BoardSectionModel::CardsModelRole).value<QObject*>());
        QVERIFY(sectionCards != nullptr);
        QCOMPARE(sectionCards->count(), 1);
        const QModelIndex cardIndex = sectionCards->index(0);
        QCOMPARE(sectionCards->data(cardIndex, stremio::qt::MediaCardListModel::TitleRole).toString(),
                 QStringLiteral("Section Title"));
        QCOMPARE(sectionCards->data(cardIndex, stremio::qt::MediaCardListModel::MediaTypeRole).toString(),
                 QStringLiteral("series"));
        QCOMPARE(sectionCards->data(cardIndex, stremio::qt::MediaCardListModel::DescriptionRole).toString(),
                 QStringLiteral("desc-sec"));
        QCOMPARE(sectionCards->data(cardIndex, stremio::qt::MediaCardListModel::NewVideosRole).toInt(), 0);
    }

    void bridgeCallbackWithBogusTokenIsDroppedAndValidTokenDelivers() {
        stremio::qt::BridgeClient bridge;
        const std::size_t token = bridge.callbackTokenForTest();
        QSignalSpy errorSpy(&bridge, &stremio::qt::BridgeClient::globalErrorChanged);

        // The valid token drives loading to a known state first, so the
        // bogus-token loading call below has an observable effect if the
        // gate ever let it through.
        stremio::bridge::on_ui_loading(token, false);
        QCoreApplication::processEvents();
        QVERIFY(!bridge.loading());

        stremio::bridge::on_error_message(0, rust::String("zero-token"), true);
        stremio::bridge::on_error_message(token + 1'000'000, rust::String("bogus"), true);
        stremio::bridge::on_ui_loading(token + 1'000'000, true);
        QCoreApplication::processEvents();
        QVERIFY(bridge.globalError().isEmpty());
        QVERIFY(!bridge.loading());
        QCOMPARE(errorSpy.count(), 0);

        stremio::bridge::on_error_message(token, rust::String("real error"), true);
        QCoreApplication::processEvents();
        QCOMPARE(bridge.globalError(), QStringLiteral("real error"));
        QCOMPARE(errorSpy.count(), 1);
    }

    void bridgeCallbackFromWorkerThreadDeliversOnce() {
        stremio::qt::BridgeClient bridge;
        const std::size_t token = bridge.callbackTokenForTest();
        QSignalSpy errorSpy(&bridge, &stremio::qt::BridgeClient::globalErrorChanged);

        std::thread worker([token]() { stremio::bridge::on_error_message(token, rust::String("from worker"), false); });
        worker.join();
        QCoreApplication::processEvents();

        QCOMPARE(bridge.globalError(), QStringLiteral("from worker"));
        QCOMPARE(errorSpy.count(), 1);
    }

    void bridgeCallbackAfterClientDestroyedIsDropped() {
        std::size_t token = 0;
        {
            QScopedPointer<stremio::qt::BridgeClient> bridge(new stremio::qt::BridgeClient);
            token = bridge->callbackTokenForTest();
            QVERIFY(token != 0);
            stremio::bridge::on_error_message(token, rust::String("queued then destroyed"), true);
            bridge.reset();
        }
        // The queued invocation must be dropped with the dead receiver:
        // reaching this line without a crash is the assertion.
        QCoreApplication::processEvents();

        stremio::qt::BridgeClient fresh;
        QVERIFY(fresh.globalError().isEmpty());
    }

    void managesProfilesAndDataExportControllerState() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::ProfilePickerController picker(&bridge);
        stremio::qt::AuthController auth(&bridge);

        stremio::qt::ProfileEntry owner;
        owner.id = QStringLiteral("master-1");
        owner.name = QStringLiteral("Main");
        owner.isMaster = true;
        owner.selected = true;
        owner.hasPin = false;
        owner.avatar = 9;

        stremio::qt::ProfileEntry kids;
        kids.id = QStringLiteral("sub-2");
        kids.name = QStringLiteral("Kids");
        kids.hasPin = true;
        kids.canManageAddons = false;
        kids.avatar = 3;
        kids.gravatar = QStringLiteral("https://gravatar.com/avatar/kidshash");

        stremio::qt::CloudProfilesState cloudState;
        cloudState.profiles = {owner, kids};
        cloudState.isMasterAccount = true;
        cloudState.canManageProfiles = true;
        cloudState.maxProfiles = 5;
        cloudState.activeProfileId = owner.id;

        emit bridge.cloudProfilesUpdated(cloudState);
        QCOMPARE(picker.profiles()->count(), 2);
        QCOMPARE(picker.selectedProfileId(), owner.id);
        QCOMPARE(picker.selectedProfileName(), QStringLiteral("Main"));
        QCOMPARE(picker.activeProfileName(), QStringLiteral("Main"));
        QVERIFY(picker.isMasterAccount());
        QVERIFY(picker.canManageProfiles());
        QCOMPARE(picker.maxProfiles(), quint32 {5});
        QCOMPARE(picker.activeProfileId(), owner.id);
        // No Gravatar on the active profile: its preset picture (index
        // 9, beyond the old 0..7 swatches) is the avatar source, and
        // the fallback letter comes from the profile name.
        QCOMPARE(decodedMediaImageSource(picker.activeProfileAvatarSource()),
                 QStringLiteral("https://www.stremio.com/images/avatars/avatar-9.png"));
        QCOMPARE(picker.activeProfileAvatarLetter(), QStringLiteral("M"));

        // Switching to a profile with a Gravatar makes the Gravatar win.
        cloudState.activeProfileId = kids.id;
        emit bridge.cloudProfilesUpdated(cloudState);
        QVERIFY(decodedMediaImageSource(picker.activeProfileAvatarSource())
                    .startsWith(QStringLiteral("https://gravatar.com/avatar/kidshash")));
        QCOMPARE(picker.activeProfileAvatarLetter(), QStringLiteral("K"));
        cloudState.activeProfileId = owner.id;
        emit bridge.cloudProfilesUpdated(cloudState);

        emit bridge.profilePickerStateUpdated(true, false, QString());
        QVERIFY(picker.open());

        emit bridge.profileManagerMessageReceived(QStringLiteral("Profile created"));
        QCOMPARE(picker.managerMessage(), QStringLiteral("Profile created"));
        QVERIFY(!picker.managerIsSuccess());

        emit bridge.profileManagerMessageReceived(QStringLiteral("PIN is incorrect"));
        QCOMPARE(picker.managerMessage(), QStringLiteral("PIN is incorrect"));
        QVERIFY(!picker.managerIsSuccess());

        picker.clearManagerMessage();
        QVERIFY(picker.managerMessage().isEmpty());

        // PIN policy is enforced upstream: an invalid PIN is submitted
        // without any local validation message.
        picker.updateProfile(kids.id, kids.name, QStringLiteral("12a"), false, true, 0, QString(), false);
        QVERIFY(picker.managerMessage().isEmpty());
        QVERIFY(!picker.loading());

        // Logout closes the picker cleanly.
        emit bridge.loggedOut();
        QVERIFY(!picker.open());
        QVERIFY(picker.activeProfileAvatarSource().isEmpty());
        QVERIFY(picker.activeProfileAvatarLetter().isEmpty());

        emit bridge.dataExportSynced(false, 3, QString());
        QVERIFY(!auth.dataExportLoading());
        QVERIFY(!auth.dataExportMessage().isEmpty());

        auth.clearDataExportMessage();
        QVERIFY(auth.dataExportMessage().isEmpty());
    }

    void profileIdleLockStateAndExpiry() {
        stremio::qt::BridgeClient bridge;
        stremio::qt::ProfilePickerController picker(&bridge);

        stremio::qt::ProfileEntry owner;
        owner.id = QStringLiteral("master-1");
        owner.name = QStringLiteral("Main");
        owner.isMaster = true;
        owner.selected = true;

        stremio::qt::ProfileEntry kids;
        kids.id = QStringLiteral("sub-2");
        kids.name = QStringLiteral("Kids");
        kids.hasPin = true;

        const qint64 nowMs = QDateTime::currentMSecsSinceEpoch();
        stremio::qt::CloudProfilesState state;
        state.profiles = {owner, kids};
        state.isMasterAccount = true;
        state.activeProfileId = owner.id;
        state.profileLockTimeoutMs = 300'000;
        state.canEditProfileLockTimeout = true;
        state.idleLockEligible = true;
        // Last activity 10 minutes ago with a 5-minute timeout (sleep/wake gap).
        state.profileLockLastActivityMs = nowMs - 600'000;
        emit bridge.cloudProfilesUpdated(state);

        QVERIFY(picker.idleLockEligible());
        QVERIFY(picker.canEditProfileLockTimeout());
        QVERIFY(picker.canLockProfile());
        QCOMPARE(picker.profileLockTimeoutMs(), quint32 {300'000});

        // Wall-clock expiry fires even though the monotonic timer just started.
        QVERIFY(picker.evaluateIdleLock());

        // Playback suppresses expiry and refreshes activity.
        picker.setPlaybackActive(true);
        QVERIFY(!picker.evaluateIdleLock());
        picker.setPlaybackActive(false);
        QVERIFY(!picker.evaluateIdleLock());

        // Locked state is Rust-authoritative; closePicker is refused.
        emit bridge.profilePickerStateUpdated(true, true, QString());
        QVERIFY(picker.locked());
        QVERIFY(picker.open());
        QVERIFY(!picker.evaluateIdleLock());
        picker.closePicker();
        QVERIFY(picker.locked());
        QVERIFY(picker.open());

        // Unlock refreshes the idle window.
        emit bridge.profilePickerStateUpdated(false, false, QString());
        QVERIFY(!picker.locked());
        QVERIFY(!picker.evaluateIdleLock());

        // Sub-profile snapshot: timeout editor locked to the master.
        state.isMasterAccount = false;
        state.canEditProfileLockTimeout = false;
        emit bridge.cloudProfilesUpdated(state);
        QVERIFY(!picker.canEditProfileLockTimeout());

        // Disabled timeout never expires.
        state.profileLockTimeoutMs = 0;
        state.idleLockEligible = false;
        emit bridge.cloudProfilesUpdated(state);
        QVERIFY(!picker.idleLockEligible());
        QVERIFY(!picker.evaluateIdleLock());

        // Logout drops the stale profile list so lock affordances and
        // the selected-profile label cannot leak into signed-out UI.
        QVERIFY(picker.canLockProfile());
        emit bridge.loggedOut();
        QVERIFY(!picker.canLockProfile());
        QCOMPARE(picker.profiles()->count(), 0);
        QVERIFY(picker.selectedProfileName().isEmpty());
    }

    void loggedOutClearsReplayCachesForLateControllers() {
        stremio::qt::BridgeClient bridge;

        stremio::qt::ProfileEntry owner;
        owner.id = QStringLiteral("master-1");
        owner.name = QStringLiteral("Main");
        owner.isMaster = true;
        owner.selected = true;
        stremio::qt::CloudProfilesState state;
        state.profiles = {owner};
        state.isMasterAccount = true;
        state.activeProfileId = owner.id;

        // Populate the replay caches through the real Rust-facing
        // handlers, and prove a controller created now replays them.
        bridge.simulateRustRankingSettingsForTest(QStringLiteral("Quality"), true);
        bridge.simulateRustCloudProfilesForTest(state);
        {
            stremio::qt::DetailsController details(&bridge);
            QCOMPARE(details.rankingMode(), QStringLiteral("Quality"));
            QVERIFY(details.showFilteredStreams());
        }
        {
            stremio::qt::ProfilePickerController picker(&bridge);
            QCOMPARE(picker.profiles()->count(), 1);
        }

        // Logout must drop the identity-bound replay caches: a
        // controller created afterwards starts from neutral state,
        // not the signed-out account's ranking mode or profile list.
        bridge.simulateRustLoggedOutForTest();
        {
            stremio::qt::DetailsController details(&bridge);
            QCOMPARE(details.rankingMode(), QStringLiteral("Smart"));
            QVERIFY(!details.showFilteredStreams());
        }
        {
            stremio::qt::ProfilePickerController picker(&bridge);
            QCOMPARE(picker.profiles()->count(), 0);
            QVERIFY(picker.selectedProfileName().isEmpty());
        }

        // The guest identity's own ranking emission repopulates the
        // cache for later-created controllers.
        bridge.simulateRustRankingSettingsForTest(QStringLiteral("Original"), false);
        {
            stremio::qt::DetailsController details(&bridge);
            QCOMPARE(details.rankingMode(), QStringLiteral("Original"));
            QVERIFY(!details.showFilteredStreams());
        }
    }

    void profileManagerFailureClearsLoadingAndSurfacesError() {
        // Successful dispatch without a live Rust session, so the
        // pending-operation paths run deterministically. (The suite's
        // one real-session boot test cannot be followed by a second
        // in-process session start.)
        stremio::qt::BridgeClient bridge;
        bridge.setForcedDispatchResultForTest(true);
        stremio::qt::ProfilePickerController picker(&bridge);

        emit bridge.profilePickerStateUpdated(true, false, QString());
        QVERIFY(picker.open());

        // Dispatch succeeds: the operation stays pending (loading,
        // nonzero submitted id) until its own completion or error
        // arrives. An unrelated profile snapshot settles the spinner
        // but not the pending ID.
        picker.createProfile(QStringLiteral("Kids"), true, QString(), true, 0, QString());
        QVERIFY(picker.loading());
        const quint64 createOperationId = picker.lastSubmittedOperationId();
        QVERIFY(createOperationId != 0);

        stremio::qt::CloudProfilesState snapshot;
        snapshot.isMasterAccount = true;
        snapshot.canManageProfiles = true;
        emit bridge.cloudProfilesUpdated(snapshot);
        QCOMPARE(picker.lastSubmittedOperationId(), createOperationId);

        // A failed create/update/delete arrives as a manager message: it
        // must clear the loading state left by the submitted operation and
        // show the error in the picker instead of spinning forever.
        emit bridge.profileManagerMessageReceived(QStringLiteral("Could not create profile: name too short"));
        QVERIFY(!picker.loading());
        QCOMPARE(picker.managerMessage(), QStringLiteral("Could not create profile: name too short"));
        QVERIFY(!picker.managerIsSuccess());
        QCOMPARE(picker.managerMessageOperationId(), createOperationId);

        // The pending operation was settled, so a retry is accepted and
        // stays pending until its failure surfaces the same way.
        picker.updateProfile(QStringLiteral("sub-2"), QStringLiteral("Kids"), QString(), true, true, 0, QString(),
                             false);
        QVERIFY(picker.loading());
        const quint64 updateOperationId = picker.lastSubmittedOperationId();
        QVERIFY(updateOperationId != 0);
        QVERIFY(updateOperationId != createOperationId);
        emit bridge.profileManagerMessageReceived(QStringLiteral("Could not update profile: offline"));
        QVERIFY(!picker.loading());
        QCOMPARE(picker.managerMessage(), QStringLiteral("Could not update profile: offline"));
        QCOMPARE(picker.managerMessageOperationId(), updateOperationId);

        picker.deleteProfile(QStringLiteral("sub-2"));
        QVERIFY(picker.loading());
        const quint64 deleteOperationId = picker.lastSubmittedOperationId();
        QVERIFY(deleteOperationId != 0);
        QVERIFY(deleteOperationId != updateOperationId);
        emit bridge.profileManagerMessageReceived(QStringLiteral("Could not delete profile: offline"));
        QVERIFY(!picker.loading());
        QCOMPARE(picker.managerMessage(), QStringLiteral("Could not delete profile: offline"));
        QCOMPARE(picker.managerMessageOperationId(), deleteOperationId);

        // The success acknowledgment also settles a pending operation
        // and exposes the completed operation to QML.
        QSignalSpy completedSpy(&picker, &stremio::qt::ProfilePickerController::managerOperationCompleted);
        picker.deleteProfile(QStringLiteral("sub-2"));
        QVERIFY(picker.loading());
        const quint64 completedOperationId = picker.lastSubmittedOperationId();
        QVERIFY(completedOperationId != 0);
        emit bridge.profileManagerOperationCompleted();
        QVERIFY(!picker.loading());
        QCOMPARE(picker.lastSubmittedOperationId(), quint64 {0});
        QCOMPARE(picker.completedOperationId(), completedOperationId);
        QCOMPARE(completedSpy.count(), 1);
        QCOMPARE(completedSpy.at(0).at(0).toULongLong(), static_cast<qulonglong>(completedOperationId));

        // Closing the picker retires the pending operation too,
        // mirroring the Rust claim consumed by close_profiles_manager.
        picker.updateProfile(QStringLiteral("sub-2"), QStringLiteral("Kids"), QString(), false, true, 0, QString(),
                             false);
        QVERIFY(picker.loading());
        QVERIFY(picker.lastSubmittedOperationId() != 0);
        picker.closePicker();
        QVERIFY(!picker.loading());
        QCOMPARE(picker.lastSubmittedOperationId(), quint64 {0});
    }

    void profileAvatarSwatchesLoadOnlyWhenTheirFormIsShown() {
        // Startup regression: the hidden create/edit forms exist from
        // app start, before the session image provider is ready. Their
        // preset swatches must not request a source then, or the log
        // fills with "Session runtime not started" and the swatches
        // stay blank. A source appears only once the form is shown.
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/ProfilePickerView.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QScopedPointer<QQuickItem> view(qobject_cast<QQuickItem*>(component.create(engine.rootContext())));
        QVERIFY(view != nullptr);
        // Repeater delegates are only incubated once the view enters a
        // scene, as in the running app.
        QQuickWindow window;
        window.resize(800, 600);
        view->setParentItem(window.contentItem());
        view->setWidth(800);
        view->setHeight(600);
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        const auto swatchSource = [](const QQuickItem* swatch) { return swatch->property("source").value<QUrl>(); };
        // Repeater delegates are visual children, not QObject children,
        // so walk the item tree rather than using findChildren().
        const auto findSwatches = [&view](const char* objectName) {
            QList<QQuickItem*> found;
            const std::function<void(QQuickItem*)> visit = [&found, &visit, objectName](QQuickItem* item) {
                for (QQuickItem* child : item->childItems()) {
                    if (child->objectName() == QString::fromLatin1(objectName)) {
                        found.append(child);
                    }
                    visit(child);
                }
            };
            visit(view.data());
            return found;
        };
        // While both forms are hidden no swatch may carry a source.
        // (Delegates may not even be incubated yet in this harness;
        // the per-mode assertions below cover the other hidden form.)
        for (const QQuickItem* swatch : findSwatches("createAvatarPresetImage")) {
            QVERIFY2(swatchSource(swatch).isEmpty(), "create swatch requested an image while its form was hidden");
        }
        for (const QQuickItem* swatch : findSwatches("editAvatarPresetImage")) {
            QVERIFY2(swatchSource(swatch).isEmpty(), "edit swatch requested an image while its form was hidden");
        }

        const auto allEncoded = [&swatchSource](const QList<QQuickItem*>& swatches) {
            return std::all_of(swatches.cbegin(), swatches.cend(), [&swatchSource](const QQuickItem* swatch) {
                return swatchSource(swatch).toString().startsWith(QStringLiteral("image://stremio/b64/"));
            });
        };
        const auto allEmpty = [&swatchSource](const QList<QQuickItem*>& swatches) {
            return std::all_of(swatches.cbegin(), swatches.cend(),
                               [&swatchSource](const QQuickItem* swatch) { return swatchSource(swatch).isEmpty(); });
        };

        // Open the picker the way the app does; only then is the view
        // visible enough for repeater delegates to be incubated.
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        QVERIFY(bridge != nullptr);
        emit bridge->authUpdated(stremio::qt::AuthState {
            .authenticated = true,
            .guest = false,
            .email = QStringLiteral("viewer@example.com"),
            .avatarLetter = QStringLiteral("V"),
            .avatarUrl = QString(),
        });
        emit bridge->profilePickerStateUpdated(true, false, QString());

        view->setProperty("mode", QStringLiteral("create"));
        QTRY_VERIFY_WITH_TIMEOUT(findSwatches("createAvatarPresetImage").size() == 12, 5000);
        QTRY_VERIFY_WITH_TIMEOUT(allEncoded(findSwatches("createAvatarPresetImage")), 5000);
        QVERIFY(allEmpty(findSwatches("editAvatarPresetImage")));

        view->setProperty("mode", QStringLiteral("edit"));
        QTRY_VERIFY_WITH_TIMEOUT(findSwatches("editAvatarPresetImage").size() == 12, 5000);
        QTRY_VERIFY_WITH_TIMEOUT(allEncoded(findSwatches("editAvatarPresetImage")), 5000);
        QVERIFY(allEmpty(findSwatches("createAvatarPresetImage")));
    }

    void settingsPageSwitchesDriveControllerProperties() {
        // Loads the real SettingsPage.qml against the real
        // SettingsController singleton (forced dispatch = Rust always
        // accepts). Clicking each switch must flip exactly the
        // controller property its row is bound to - a miswired
        // onToggled handler (wrong setter) fails here.
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        QVERIFY(bridge != nullptr);
        bridge->setForcedDispatchResultForTest(true);
        auto* settings = engine.singletonInstance<stremio::qt::SettingsController*>(
            QStringLiteral("Stremio"), QStringLiteral("SettingsController"));
        QVERIFY(settings != nullptr);

        // Oversized offscreen window: the streaming section is taller
        // than a normal window, and every switch must be inside the
        // viewport for its click to land like a user's would.
        QQuickWindow window;
        window.resize(1400, 4000);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/SettingsPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        auto* page = qobject_cast<QQuickItem*>(component.create(engine.rootContext()));
        QVERIFY(page != nullptr);
        page->setParentItem(window.contentItem());
        page->setWidth(1400);
        page->setHeight(4000);
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        const auto clickItem = [&window](QQuickItem* item) {
            const QPointF center = item->mapToItem(window.contentItem(), item->boundingRect().center());
            QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
        };
        const auto findSwitch = [page](const char* objectName) {
            return page->findChild<QQuickItem*>(QLatin1String(objectName));
        };

        // Proxy-dependent rows only exist once a proxy type is
        // selected; seed one like a user configuring a proxy would.
        settings->changeBtProxyType(QStringLiteral("SOCKS5"));
        QCOMPARE(settings->btProxyType(), QStringLiteral("SOCKS5"));

        page->setProperty("activeSection", 4);
        auto* advancedSwitch = findSwitch("settingsSwitchShowAdvancedTorrent");
        QVERIFY2(advancedSwitch != nullptr, "settingsSwitchShowAdvancedTorrent");
        QTRY_VERIFY_WITH_TIMEOUT(advancedSwitch->width() > 0 && advancedSwitch->height() > 0, 5000);
        clickItem(advancedSwitch);
        QTRY_VERIFY_WITH_TIMEOUT(page->property("showAdvancedTorrent").toBool(), 5000);

        struct SwitchCase {
            const char* objectName;
            bool (stremio::qt::SettingsController::*getter)() const;
            int section;
            int playbackSection = -1;
        };
        const SwitchCase switchCases[] = {
            {"settingsSwitchHideSpoilers", &stremio::qt::SettingsController::hideSpoilers, 0},
            {"settingsSwitchGamepadSupport", &stremio::qt::SettingsController::gamepadSupport, 0},
            {"settingsSwitchEscExitFullscreen", &stremio::qt::SettingsController::escExitFullscreen, 0},
            {"settingsSwitchCustomTitlebar", &stremio::qt::SettingsController::customTitlebar, 0},
            {"settingsSwitchBoardSpotlightEnabled", &stremio::qt::SettingsController::boardSpotlightEnabled, 0},
            {"settingsSwitchBoardSpotlightShowCatalogRows",
             &stremio::qt::SettingsController::boardSpotlightShowCatalogRows, 0},
            {"settingsSwitchHardwareAcceleration", &stremio::qt::SettingsController::hardwareAcceleration, 1, 0},
            {"settingsSwitchBingeWatching", &stremio::qt::SettingsController::bingeWatching, 1, 0},
            {"settingsSwitchPlayInBackground", &stremio::qt::SettingsController::playInBackground, 1, 0},
            {"settingsSwitchPauseOnMinimize", &stremio::qt::SettingsController::pauseOnMinimize, 1, 0},
            {"settingsSwitchDisplayResampleSync", &stremio::qt::SettingsController::displayResampleSync, 1, 2},
            {"settingsSwitchDvP7ElFallback", &stremio::qt::SettingsController::dvP7ElFallback, 1, 2},
            {"settingsSwitchAudioPassthrough", &stremio::qt::SettingsController::audioPassthroughEnabled, 1, 1},
            {"settingsSwitchAudioNormalizeDownmix", &stremio::qt::SettingsController::audioNormalizeDownmix, 1, 1},
            {"settingsSwitchAudioPitchCorrection", &stremio::qt::SettingsController::audioPitchCorrection, 1, 1},
            {"settingsSwitchSubFixTiming", &stremio::qt::SettingsController::subFixTiming, 1, 3},
            {"settingsSwitchDiscordRpcEnabled", &stremio::qt::SettingsController::discordRpcEnabled, 3},
            {"settingsSwitchTidbShowIntro", &stremio::qt::SettingsController::tidbShowIntro, 3},
            {"settingsSwitchTidbShowRecap", &stremio::qt::SettingsController::tidbShowRecap, 3},
            {"settingsSwitchTidbShowCredits", &stremio::qt::SettingsController::tidbShowCredits, 3},
            {"settingsSwitchTidbShowPreview", &stremio::qt::SettingsController::tidbShowPreview, 3},
            {"settingsSwitchProxyStreamsEnabled", &stremio::qt::SettingsController::proxyStreamsEnabled, 4},
            {"settingsSwitchSeedingEnabled", &stremio::qt::SettingsController::seedingEnabled, 4},
            {"settingsSwitchDhtEnabled", &stremio::qt::SettingsController::dhtEnabled, 4},
            {"settingsSwitchPexEnabled", &stremio::qt::SettingsController::pexEnabled, 4},
            {"settingsSwitchLsdEnabled", &stremio::qt::SettingsController::lsdEnabled, 4},
            {"settingsSwitchBtAnonymousMode", &stremio::qt::SettingsController::btAnonymousMode, 4},
            {"settingsSwitchBtAllowMultipleConnectionsPerIp",
             &stremio::qt::SettingsController::btAllowMultipleConnectionsPerIp, 4},
            {"settingsSwitchBtValidateHttpsTrackers", &stremio::qt::SettingsController::btValidateHttpsTrackers, 4},
            {"settingsSwitchBtSsrfMitigation", &stremio::qt::SettingsController::btSsrfMitigation, 4},
            {"settingsSwitchBtProxyHostnames", &stremio::qt::SettingsController::btProxyHostnames, 4},
            {"settingsSwitchBtProxyPeerConnections", &stremio::qt::SettingsController::btProxyPeerConnections, 4},
            {"settingsSwitchBtProxyTrackerConnections", &stremio::qt::SettingsController::btProxyTrackerConnections, 4},
            {"settingsSwitchBtProxySendHostInConnect", &stremio::qt::SettingsController::btProxySendHostInConnect, 4},
        };

        auto* flickable = page->findChild<QQuickItem*>(QStringLiteral("settingsFlickable"));
        int previousSection = -1;
        int previousPlaybackSection = -1;
        for (const SwitchCase& switchCase : switchCases) {
            page->setProperty("activeSection", switchCase.section);
            if (switchCase.playbackSection >= 0) {
                page->setProperty("activePlaybackSection", switchCase.playbackSection);
            }
            auto* item = findSwitch(switchCase.objectName);
            QVERIFY2(item != nullptr, switchCase.objectName);
            QTRY_VERIFY_WITH_TIMEOUT(item->width() > 0 && item->height() > 0, 5000);
            if (switchCase.section != previousSection || switchCase.playbackSection != previousPlaybackSection) {
                previousSection = switchCase.section;
                previousPlaybackSection = switchCase.playbackSection;
                // Wait for the newly shown section's ColumnLayout and
                // Flickable contentHeight to polish before mapping coordinates.
                QTest::qWait(50);
            }
            if (flickable != nullptr) {
                const QPointF inFlick = item->mapToItem(flickable, QPointF(0, 0));
                const qreal currentY = flickable->property("contentY").toReal();
                const qreal itemTop = inFlick.y() + currentY;
                const qreal maxY =
                    std::max(qreal(0), flickable->property("contentHeight").toReal() - flickable->height());
                flickable->setProperty("contentY", std::clamp(itemTop - flickable->height() / 2.0, qreal(0), maxY));
            }
            const bool before = (settings->*switchCase.getter)();
            clickItem(item);
            QTRY_VERIFY2_WITH_TIMEOUT((settings->*switchCase.getter)() == !before, switchCase.objectName, 5000);
            QCOMPARE(item->property("checked").toBool(), !before);
        }
    }

    void settingsPageCombosReflectSyncedValuesAndServerUrlSelection() {
        // Combo currentText/currentIndex bindings must mirror the
        // controller values (including values appended outside the
        // advertised options), and clicking a server-URL radio must
        // select exactly that URL through the controller.
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        QVERIFY(bridge != nullptr);
        bridge->setForcedDispatchResultForTest(true);
        auto* settings = engine.singletonInstance<stremio::qt::SettingsController*>(
            QStringLiteral("Stremio"), QStringLiteral("SettingsController"));
        QVERIFY(settings != nullptr);

        stremio::qt::SettingsBootstrapState bootstrap;
        bootstrap.interfaceLanguageOptions = {QStringLiteral("English"), QStringLiteral("Deutsch"),
                                              QStringLiteral("Français"), QStringLiteral("Español")};
        emit bridge->settingsBootstrapped(bootstrap);

        stremio::qt::SettingsSyncState sync;
        sync.interfaceLanguage = QStringLiteral("Deutsch");
        sync.subtitlesLanguage = QStringLiteral("Français");
        sync.audioLanguage = QStringLiteral("English");
        sync.streamingServerUrl = QStringLiteral("http://127.0.0.1:11470/");
        sync.streamingServerUrls = {QStringLiteral("http://127.0.0.1:11470/"),
                                    QStringLiteral("https://server.example:11470/")};
        sync.streamingServerStatus = QStringLiteral("Online");
        sync.streamingHttpsEndpoint = QStringLiteral("https://gw.example");
        sync.streamingHttpsEndpointOptions = {QStringLiteral("Disabled"), QStringLiteral("https://gw.example")};
        sync.streamingTranscodeProfile = QStringLiteral("quicksync");
        sync.streamingTranscodeProfileOptions = {QStringLiteral("Disabled"), QStringLiteral("quicksync")};
        emit bridge->settingsSynced(sync);

        stremio::qt::StreamingServerConfigState config;
        config.torrentProfile = QStringLiteral("Fast");
        config.cacheSize = QStringLiteral("7.5 GB");
        config.btEncryptionMode = QStringLiteral("Require");
        config.btProxyType = QStringLiteral("SOCKS5 (Password)");
        emit bridge->streamingServerConfigUpdated(config);

        QQuickWindow window;
        window.resize(1400, 4000);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/SettingsPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        auto* page = qobject_cast<QQuickItem*>(component.create(engine.rootContext()));
        QVERIFY(page != nullptr);
        page->setParentItem(window.contentItem());
        page->setWidth(1400);
        page->setHeight(4000);
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        const auto findItem = [page](const char* objectName) -> QQuickItem* {
            auto* item = page->findChild<QQuickItem*>(QLatin1String(objectName));
            if (item == nullptr) {
                qWarning().noquote() << "missing objectName:" << objectName;
                QTest::qFail(objectName, __FILE__, __LINE__);
            }
            return item;
        };
        const auto comboShows = [](QQuickItem* combo, const char* expected) {
            if (combo == nullptr) {
                return false;
            }
            for (int attempt = 0; attempt < 500; ++attempt) {
                if (combo->property("currentText").toString() == QString::fromUtf8(expected)) {
                    return true;
                }
                QTest::qWait(10);
            }
            qWarning().noquote() << "combo still shows" << combo->property("currentText").toString() << "index"
                                 << combo->property("currentIndex").toInt() << "expected" << expected;
            return false;
        };
        const auto delegateUrlFor = [](QQuickItem* item) {
            // Visual ancestors, not QObject parents: repeater
            // delegates are only parented into the item tree.
            for (QQuickItem* ancestor = item; ancestor != nullptr; ancestor = ancestor->parentItem()) {
                const QVariant modelData = ancestor->property("modelData");
                if (modelData.isValid()) {
                    return modelData.toString();
                }
            }
            return QString();
        };

        page->setProperty("activeSection", 0);
        QVERIFY2(comboShows(findItem("settingsInterfaceLanguageCombo"), "Deutsch"), "interface language combo");
        QVERIFY2(comboShows(findItem("settingsSubtitlesLanguageCombo"), "Français"), "subtitles language combo");
        QVERIFY2(comboShows(findItem("settingsAudioLanguageCombo"), "English"), "audio language combo");

        page->setProperty("activeSection", 4);
        auto* torrentCombo = findItem("settingsTorrentProfileCombo");
        QVERIFY2(comboShows(torrentCombo, "Fast"), "torrent profile combo");
        // A cache size outside the advertised options is appended by
        // the controller and must still be the displayed selection.
        QVERIFY2(comboShows(findItem("settingsCacheSizeCombo"), "7.5 GB"), "cache size combo");
        QVERIFY2(comboShows(findItem("settingsHttpsEndpointCombo"), "https://gw.example"), "https endpoint combo");
        QVERIFY2(comboShows(findItem("settingsTranscodeProfileCombo"), "quicksync"), "transcode profile combo");

        // The combos follow later controller echoes, not just the
        // values present at page creation.
        config.torrentProfile = QStringLiteral("Ultra Fast");
        emit bridge->streamingServerConfigUpdated(config);
        QVERIFY2(comboShows(torrentCombo, "Ultra Fast"), "torrent profile combo after echo");
        emit bridge->torrentCacheSizeUpdated(QStringLiteral("Infinite"));
        QVERIFY2(comboShows(findItem("settingsCacheSizeCombo"), "Infinite"), "cache size combo after echo");

        page->setProperty("showAdvancedTorrent", true);
        QVERIFY2(comboShows(findItem("settingsBtEncryptionCombo"), "Require"), "bt encryption combo");
        QVERIFY2(comboShows(findItem("settingsBtProxyTypeCombo"), "SOCKS5 (Password)"), "bt proxy type combo");

        // Server URL radios: the default URL starts selected, its
        // delete button is disabled, and clicking the other radio
        // selects that URL through the controller.
        // Repeater delegates are visual children of the layout, not
        // QObject descendants of the page, so findChildren() misses
        // them; walk the item tree instead. Delegates in a
        // newly-visible section may also incubate asynchronously.
        const auto collectByObjectName = [](QQuickItem* root, const char* name) {
            QList<QQuickItem*> found;
            QList<QQuickItem*> stack {root};
            while (!stack.isEmpty()) {
                QQuickItem* item = stack.takeLast();
                if (item->objectName() == QLatin1String(name)) {
                    found.append(item);
                }
                for (QQuickItem* child : item->childItems()) {
                    stack.append(child);
                }
            }
            return found;
        };
        QList<QQuickItem*> radios;
        for (int attempt = 0; attempt < 500; ++attempt) {
            radios = collectByObjectName(page, "settingsServerUrlSelectRadio");
            if (radios.size() == 2) {
                break;
            }
            // Offscreen windows may not render frames (and thus polish
            // repeaters in newly-visible sections) on their own; drive
            // the incubation controller the render loop normally pumps.
            page->polish();
            window.contentItem()->polish();
            window.requestUpdate();
            if (auto* incubation = engine.incubationController()) {
                incubation->incubateFor(16);
            }
            QTest::qWait(10);
        }
        QCOMPARE(radios.size(), 2);
        QQuickItem* exampleRadio = nullptr;
        QQuickItem* defaultRadio = nullptr;
        for (QQuickItem* radio : radios) {
            const QString url = delegateUrlFor(radio);
            if (url == QStringLiteral("https://server.example:11470/")) {
                exampleRadio = radio;
            } else if (url == QStringLiteral("http://127.0.0.1:11470/")) {
                defaultRadio = radio;
            }
        }
        QVERIFY(exampleRadio != nullptr);
        QVERIFY(defaultRadio != nullptr);
        QVERIFY(defaultRadio->property("checked").toBool());
        QVERIFY(!exampleRadio->property("checked").toBool());

        const QList<QQuickItem*> deleteButtons = collectByObjectName(page, "settingsServerUrlDeleteButton");
        QCOMPARE(deleteButtons.size(), 2);
        for (QQuickItem* button : deleteButtons) {
            const bool isDefault = delegateUrlFor(button) == QStringLiteral("http://127.0.0.1:11470/");
            QCOMPARE(button->property("enabled").toBool(), !isDefault);
        }

        // Click the laid-out control like a user would: this only lands
        // when the radio has a real hit target (non-zero size from its
        // indicator and padding), unlike a programmatic click().
        QTRY_VERIFY_WITH_TIMEOUT(exampleRadio->width() > 0 && exampleRadio->height() > 0, 5000);
        const QPointF radioCenter =
            exampleRadio->mapToItem(window.contentItem(), exampleRadio->boundingRect().center());
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, radioCenter.toPoint());
        QTRY_VERIFY_WITH_TIMEOUT(settings->streamingServerUrl() == QStringLiteral("https://server.example:11470/") &&
                                     settings->streamingServerStatus() == QStringLiteral("Loading"),
                                 5000);
        QVERIFY(exampleRadio->property("checked").toBool());
    }

    void deleteAccountDialogBlocksEmptyPasswordAndClearsOnSubmit() {
        // The dialog is the last line of defense before the Rust
        // delete_account call: submitting with no password must show
        // the validation error and stay open; a real password must
        // submit, clear the field and close.
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        QVERIFY(bridge != nullptr);
        bridge->setForcedDispatchResultForTest(true);

        QQuickWindow window;
        window.resize(1000, 700);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/DeleteAccountDialog.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QObject* dialog = component.create();
        QVERIFY(dialog != nullptr);
        dialog->setProperty("parent", QVariant::fromValue<QQuickItem*>(window.contentItem()));
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        auto* passwordInput = dialog->findChild<QQuickItem*>(QStringLiteral("deleteAccountPasswordInput"));
        auto* deleteButton = dialog->findChild<QQuickItem*>(QStringLiteral("deleteAccountDeleteButton"));
        auto* cancelButton = dialog->findChild<QQuickItem*>(QStringLiteral("deleteAccountCancelButton"));
        QVERIFY(passwordInput != nullptr);
        QVERIFY(deleteButton != nullptr);
        QVERIFY(cancelButton != nullptr);

        const auto clickItem = [&window](QQuickItem* item) {
            const QPointF center = item->mapToItem(window.contentItem(), item->boundingRect().center());
            QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
        };

        QVERIFY(QMetaObject::invokeMethod(dialog, "open"));
        QTRY_VERIFY_WITH_TIMEOUT(dialog->property("opened").toBool(), 5000);

        // Empty password: validation error, dialog stays open.
        clickItem(deleteButton);
        QTRY_VERIFY_WITH_TIMEOUT(dialog->property("validationError").toString() ==
                                     QStringLiteral("Please enter your account password to confirm."),
                                 5000);
        QVERIFY(dialog->property("opened").toBool());

        // With a password: submits (forced dispatch accepts), clears
        // the field and closes.
        passwordInput->setProperty("text", QStringLiteral("hunter2"));
        clickItem(deleteButton);
        QTRY_VERIFY_WITH_TIMEOUT(!dialog->property("opened").toBool(), 5000);
        QCOMPARE(passwordInput->property("text").toString(), QString());
        QCOMPARE(dialog->property("validationError").toString(), QString());

        // Reopening starts blank; Cancel closes and clears typed text.
        QVERIFY(QMetaObject::invokeMethod(dialog, "open"));
        QTRY_VERIFY_WITH_TIMEOUT(dialog->property("opened").toBool(), 5000);
        passwordInput->setProperty("text", QStringLiteral("typed-but-abandoned"));
        clickItem(cancelButton);
        QTRY_VERIFY_WITH_TIMEOUT(!dialog->property("opened").toBool(), 5000);
        QCOMPARE(passwordInput->property("text").toString(), QString());
    }

    void boardCatalogsBridgeSyncUpdatesModelSummaryAndResetsOnProfileSwitch() {
        stremio::qt::BridgeClient bridge;
        const std::size_t token = bridge.callbackTokenForTest();
        stremio::qt::SettingsController settings(&bridge);
        QAbstractItemModelTester modelTester(settings.boardCatalogsModel());

        QSignalSpy spy(&settings, &stremio::qt::SettingsController::boardCatalogsChanged);

        stremio::bridge::BoardCatalogEntryData movieEntry;
        movieEntry.id = rust::String("top");
        movieEntry.name = rust::String("Top");
        movieEntry.catalog_type = rust::String("movie");
        movieEntry.addon_name = rust::String("Cinemeta");
        movieEntry.addon_base = rust::String("https://v3-cinemeta.strem.io/manifest.json");
        movieEntry.title = rust::String("Popular");
        movieEntry.selected = true;
        movieEntry.selected_index = 0;
        movieEntry.is_default = true;
        movieEntry.loading = false;
        movieEntry.preview_background_url = rust::String("https://img.example/bg1.jpg");
        movieEntry.preview_logo_url = rust::String("https://img.example/logo1.png");
        movieEntry.preview_name = rust::String("First Movie");
        movieEntry.preview_count = 6;

        stremio::bridge::BoardCatalogsSyncData data;
        data.loaded = true;
        data.loaded_all = true;
        data.max_catalogs = 3;
        data.show_catalog_rows = false;
        data.has_custom_catalogs = true;
        data.preview_background_url = rust::String("https://img.example/bg1.jpg");
        data.preview_logo_url = rust::String("https://img.example/logo1.png");
        data.preview_name = rust::String("First Movie");
        data.preview_count = 6;
        data.catalogs.push_back(movieEntry);

        stremio::bridge::on_board_catalogs_synced(token, data);
        QCoreApplication::processEvents();

        QCOMPARE(spy.count(), 1);
        QVERIFY(settings.boardCatalogsLoaded());
        QVERIFY(settings.boardCatalogsLoadedAll());
        QVERIFY(settings.boardSpotlightHasCustomCatalogs());
        QCOMPARE(settings.boardSpotlightSelectedCount(), 1);
        QCOMPARE(settings.boardSpotlightMaxCatalogs(), 3);
        QCOMPARE(settings.boardSpotlightPreviewCount(), 6);
        QCOMPARE(settings.boardSpotlightPreviewName(), QStringLiteral("First Movie"));
        QVERIFY(!settings.boardSpotlightPreviewBackgroundSource().isEmpty());
        QCOMPARE(settings.boardSpotlightCatalogsSummary(), QStringLiteral("Popular (Movie)"));
        QCOMPARE(settings.boardCatalogsModel()->count(), 1);

        const QModelIndex idx = settings.boardCatalogsModel()->index(0);
        QCOMPARE(settings.boardCatalogsModel()->data(idx, stremio::qt::BoardCatalogListModel::TitleRole).toString(),
                 QStringLiteral("Popular"));
        QVERIFY(settings.boardCatalogsModel()->data(idx, stremio::qt::BoardCatalogListModel::SelectedRole).toBool());

        stremio::bridge::on_profile_switched_cleanup(token);
        QCoreApplication::processEvents();
        QVERIFY(!settings.boardCatalogsLoaded());
        QCOMPARE(settings.boardCatalogsModel()->count(), 0);
        QCOMPARE(settings.boardSpotlightSelectedCount(), 0);
    }

    void boardPageSpotlightHeroCyclesSlidesAndTogglesPause() {
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* board = engine.singletonInstance<stremio::qt::BoardController*>(QStringLiteral("Stremio"),
                                                                              QStringLiteral("BoardController"));
        QVERIFY(bridge != nullptr);
        QVERIFY(board != nullptr);

        stremio::qt::SpotlightItemEntry slide1;
        slide1.mediaId = QStringLiteral("tt1");
        slide1.mediaType = QStringLiteral("movie");
        slide1.title = QStringLiteral("First Spotlight");
        slide1.backgroundUrl = QStringLiteral("https://img.example/bg1.jpg");
        slide1.imdbRating = QStringLiteral("7.5");
        slide1.genres = {QStringLiteral("Action")};
        slide1.hasTrailer = true;

        stremio::qt::SpotlightItemEntry slide2;
        slide2.mediaId = QStringLiteral("tt2");
        slide2.mediaType = QStringLiteral("series");
        slide2.title = QStringLiteral("Second Spotlight");
        slide2.backgroundUrl = QStringLiteral("https://img.example/bg2.jpg");

        stremio::qt::MediaCardEntry cwCard;
        cwCard.mediaId = QStringLiteral("tt_cw1");
        cwCard.mediaType = QStringLiteral("movie");
        cwCard.title = QStringLiteral("Continue Movie");

        stremio::qt::BoardSyncState boardState;
        boardState.firstSyncComplete = true;
        boardState.spotlightEnabled = true;
        boardState.spotlight = {slide1, slide2};
        boardState.continueWatching = {cwCard};
        emit bridge->boardSynced(boardState);

        QQuickWindow window;
        window.resize(1280, 800);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/BoardPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        auto* page = qobject_cast<QQuickItem*>(component.create(engine.rootContext()));
        QVERIFY(page != nullptr);
        page->setParentItem(window.contentItem());
        page->setWidth(1280);
        page->setHeight(800);
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        auto* nextBtn = page->findChild<QQuickItem*>(QStringLiteral("spotlightNextButton"));
        auto* prevBtn = page->findChild<QQuickItem*>(QStringLiteral("spotlightPrevButton"));
        auto* pauseBtn = page->findChild<QQuickItem*>(QStringLiteral("spotlightPauseButton"));
        auto* hero = nextBtn != nullptr ? nextBtn->parentItem()->parentItem() : nullptr;
        QVERIFY(nextBtn != nullptr);
        QVERIFY(prevBtn != nullptr);
        QVERIFY(pauseBtn != nullptr);
        QVERIFY(hero != nullptr);
        QTRY_VERIFY_WITH_TIMEOUT(nextBtn->width() > 0 && nextBtn->height() > 0, 5000);

        const auto clickItem = [&window](QQuickItem* item) {
            const QPointF center = item->mapToItem(window.contentItem(), item->boundingRect().center());
            QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, center.toPoint());
        };

        QCOMPARE(hero->property("currentIndex").toInt(), 0);
        clickItem(nextBtn);
        QTRY_COMPARE_WITH_TIMEOUT(hero->property("currentIndex").toInt(), 1, 5000);
        clickItem(prevBtn);
        QTRY_COMPARE_WITH_TIMEOUT(hero->property("currentIndex").toInt(), 0, 5000);

        QVERIFY(!hero->property("paused").toBool());
        clickItem(pauseBtn);
        QTRY_VERIFY_WITH_TIMEOUT(hero->property("paused").toBool(), 5000);

        const auto findVisualChild = [](QQuickItem* root, const QString& name) -> QQuickItem* {
            QVector<QQuickItem*> stack {root};
            while (!stack.isEmpty()) {
                QQuickItem* current = stack.takeLast();
                if (current->objectName() == name) {
                    return current;
                }
                const auto children = current->childItems();
                for (QQuickItem* child : children) {
                    stack.append(child);
                }
            }
            return nullptr;
        };

        auto* backdrop = findVisualChild(hero, QStringLiteral("spotlightBackdropImage"));
        QVERIFY(backdrop != nullptr);
        QCOMPARE(backdrop->property("verticalAlignment").toInt(), int(Qt::AlignTop));

        auto* seeAllBtn = findVisualChild(page, QStringLiteral("catalogSeeAllButton"));
        QVERIFY(seeAllBtn != nullptr);
        QTRY_VERIFY_WITH_TIMEOUT(seeAllBtn->width() > 40.0, 5000);

        // Windowed 1280x800 uses compact 60% ratio (~480px); fullscreen / maximized / 1080p uses
        // the expanded 72% hero height (~778px at 1080p) while keeping See All inside the right margin.
        QTRY_VERIFY_WITH_TIMEOUT(hero->height() >= 460.0 && hero->height() <= 510.0, 5000);
        window.resize(1920, 1080);
        page->setWidth(1920);
        page->setHeight(1080);
        QTRY_VERIFY_WITH_TIMEOUT(hero->height() >= 750.0 && hero->height() <= 800.0, 5000);
        const qreal seeAllRight = seeAllBtn->mapToItem(page, QPointF(seeAllBtn->width(), 0)).x();
        QVERIFY2(
            seeAllRight <= page->width() - 20.0,
            qPrintable(QStringLiteral("See All overflowed right edge: %1 > %2").arg(seeAllRight).arg(page->width())));
    }

    void spotlightCatalogsDialogRendersCatalogsAndResets() {
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* settings = engine.singletonInstance<stremio::qt::SettingsController*>(
            QStringLiteral("Stremio"), QStringLiteral("SettingsController"));
        QVERIFY(bridge != nullptr);
        QVERIFY(settings != nullptr);
        bridge->setForcedDispatchResultForTest(true);

        stremio::qt::BoardCatalogEntry entry;
        entry.catalogId = QStringLiteral("top");
        entry.name = QStringLiteral("Top");
        entry.catalogType = QStringLiteral("movie");
        entry.addonName = QStringLiteral("Cinemeta");
        entry.addonBase = QStringLiteral("https://v3-cinemeta.strem.io/manifest.json");
        entry.title = QStringLiteral("Popular");
        entry.selected = true;
        entry.selectedIndex = 0;
        entry.isDefault = true;
        entry.previewCount = 6;

        stremio::qt::BoardCatalogsSyncState syncState;
        syncState.loaded = true;
        syncState.loadedAll = true;
        syncState.maxCatalogs = 3;
        syncState.hasCustomCatalogs = true;
        syncState.previewName = QStringLiteral("Featured");
        syncState.previewCount = 6;
        syncState.catalogs = {entry};
        emit bridge->boardCatalogsSynced(syncState);

        QQuickWindow window;
        window.resize(1000, 720);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/SpotlightCatalogsDialog.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QObject* dialog = component.create();
        QVERIFY(dialog != nullptr);
        dialog->setProperty("parent", QVariant::fromValue<QQuickItem*>(window.contentItem()));
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        QVERIFY(QMetaObject::invokeMethod(dialog, "open"));
        QTRY_VERIFY_WITH_TIMEOUT(dialog->property("opened").toBool(), 5000);

        auto* resetBtn = dialog->findChild<QQuickItem*>(QStringLiteral("spotlightResetCatalogsButton"));
        QVERIFY(resetBtn != nullptr);
        QVERIFY(resetBtn->isEnabled());
    }

    void windowFocusFilterClearsFocusOnEmptySpaceClick() {
        QQmlEngine engine;
        QQuickWindow window;
        window.resize(600, 400);
        new stremio::qt::WindowFocusFilter(&window);

        QQmlComponent fieldComp(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/AppTextField.qml")));
        QVERIFY2(fieldComp.isReady(), qPrintable(fieldComp.errorString()));
        QScopedPointer<QObject> fieldOwner(fieldComp.create());
        auto* field = qobject_cast<QQuickItem*>(fieldOwner.data());
        QVERIFY(field != nullptr);
        field->setParentItem(window.contentItem());
        field->setPosition(QPointF(20, 20));
        field->setWidth(240);
        field->setProperty("leadingIcon", QStringLiteral("search"));

        QQmlComponent buttonComp(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/AppButton.qml")));
        QVERIFY2(buttonComp.isReady(), qPrintable(buttonComp.errorString()));
        QScopedPointer<QObject> buttonOwner(buttonComp.create());
        auto* button = qobject_cast<QQuickItem*>(buttonOwner.data());
        QVERIFY(button != nullptr);
        button->setParentItem(window.contentItem());
        button->setPosition(QPointF(20, 100));
        button->setProperty("text", QStringLiteral("Action"));

        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        QVERIFY(QTest::qWaitForWindowActive(&window));

        auto* input = field->property("textInputItem").value<QQuickItem*>();
        QVERIFY(input != nullptr);

        // Clicking inside the text input focuses it.
        const QPoint inputCenter = input->mapToScene(QPointF(input->width() / 2.0, input->height() / 2.0)).toPoint();
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, inputCenter);
        QTRY_VERIFY(input->hasActiveFocus());

        // Clicking the padded container (e.g. leading icon) keeps focus on the input.
        const QPoint fieldLeftPadding =
            field->mapToScene(QPointF(8.0, input->mapToItem(field, QPointF(0, input->height() / 2.0)).y())).toPoint();
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, fieldLeftPadding);
        QCoreApplication::processEvents();
        QVERIFY(input->hasActiveFocus());

        // Dragging selection from inside the input to empty space keeps focus.
        const QPoint emptySpace(500, 350);
        QTest::mousePress(&window, Qt::LeftButton, Qt::NoModifier, inputCenter);
        QTest::mouseRelease(&window, Qt::LeftButton, Qt::NoModifier, emptySpace);
        QCoreApplication::processEvents();
        QVERIFY(input->hasActiveFocus());

        // Clicking empty space clears activeFocus from the text input.
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, emptySpace);
        QTRY_VERIFY(!input->hasActiveFocus());

        // Keyboard-focused button loses both activeFocus and visualFocus on empty-space click.
        button->forceActiveFocus(Qt::TabFocusReason);
        QTRY_VERIFY(button->hasActiveFocus());
        QVERIFY(button->property("visualFocus").toBool());
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, emptySpace);
        QTRY_VERIFY(!button->hasActiveFocus());
        QVERIFY(!button->property("visualFocus").toBool());
    }

    void mpvBackendPoliciesAndControllerDefaults() {
        using namespace stremio::qt;

        // Software renderers disable hwdec automatically.
        QVERIFY(isSoftwareRenderer(QStringLiteral("Mesa"), QStringLiteral("llvmpipe (LLVM 20)")));
        QVERIFY(isSoftwareRenderer(QStringLiteral("VMware"), QStringLiteral("softpipe")));
        QVERIFY(!isSoftwareRenderer(QStringLiteral("Mesa"), QStringLiteral("zink Vulkan")));
        QVERIFY(isSoftwareRenderer(QStringLiteral("Mesa"), QStringLiteral("zink Vulkan (llvmpipe)")));
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("Mesa"), QStringLiteral("zink Vulkan")),
                 QStringLiteral("vaapi,vaapi-copy"));
        QVERIFY(isSoftwareRenderer(QStringLiteral("Mesa"), QStringLiteral("swrast")));
        QVERIFY(isSoftwareRenderer(QStringLiteral("Microsoft"), QStringLiteral("Microsoft Basic Render Driver")));
        QVERIFY(isSoftwareRenderer(QStringLiteral("Microsoft"), QStringLiteral("Microsoft Basic Display Adapter")));
        QVERIFY(!isSoftwareRenderer(QStringLiteral("NVIDIA Corporation"), QStringLiteral("NVIDIA GeForce RTX 4090")));

        // Vendor-appropriate hwdec fallback chains.
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("Mesa"), QStringLiteral("llvmpipe")), QStringLiteral("no"));
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("NVIDIA Corporation"), QStringLiteral("RTX 4090")),
                 QStringLiteral("nvdec,nvdec-copy"));
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("Intel"), QStringLiteral("Mesa Intel(R) Iris(R) Xe")),
                 QStringLiteral("vaapi,vaapi-copy"));
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("AMD"), QStringLiteral("AMD Radeon RX 7800 XT (radv)")),
                 QStringLiteral("vaapi,vaapi-copy"));
        QCOMPARE(recommendedLinuxHwdecChain(QStringLiteral("UnknownVendor"), QStringLiteral("CustomGPU")),
                 QStringLiteral("auto-safe"));
        QCOMPARE(recommendedWindowsHwdecChain(QStringLiteral("Microsoft"),
                                              QStringLiteral("Microsoft Basic Render Driver"), true),
                 QStringLiteral("no"));
        QCOMPARE(recommendedWindowsHwdecChain(QStringLiteral("Microsoft"),
                                              QStringLiteral("Microsoft Basic Render Driver"), false),
                 QStringLiteral("no"));
        QCOMPARE(recommendedWindowsHwdecChain(QStringLiteral("Intel"), QStringLiteral("Intel(R) Iris(R) Xe Graphics"),
                                              false),
                 QStringLiteral("d3d11va,d3d11va-copy"));
        QCOMPARE(
            recommendedWindowsHwdecChain(QStringLiteral("NVIDIA"), QStringLiteral("NVIDIA GeForce RTX 4080"), true),
            QStringLiteral("no"));

        // Minimum OpenGL capability gate for gpu-next.
        QVERIFY(!supportsGpuNextOpenGl(GlCapabilityInfo {
            .isOpenGles = false, .majorVersion = 3, .minorVersion = 1, .vendor = {}, .renderer = {}, .version = {}}));
        QVERIFY(supportsGpuNextOpenGl(GlCapabilityInfo {
            .isOpenGles = false, .majorVersion = 3, .minorVersion = 2, .vendor = {}, .renderer = {}, .version = {}}));
        QVERIFY(supportsGpuNextOpenGl(GlCapabilityInfo {
            .isOpenGles = false, .majorVersion = 4, .minorVersion = 6, .vendor = {}, .renderer = {}, .version = {}}));
        QVERIFY(!supportsGpuNextOpenGl(GlCapabilityInfo {
            .isOpenGles = true, .majorVersion = 2, .minorVersion = 0, .vendor = {}, .renderer = {}, .version = {}}));
        QVERIFY(supportsGpuNextOpenGl(GlCapabilityInfo {
            .isOpenGles = true, .majorVersion = 3, .minorVersion = 0, .vendor = {}, .renderer = {}, .version = {}}));

        // Benign NVIDIA texture-creation log filter must stay narrow.
        QVERIFY(isBenignNvidiaTextureLog(QStringLiteral("vo/libmpv/cuda"),
                                         QStringLiteral("Failed to create texture for CUDA interop")));
        QVERIFY(!isBenignNvidiaTextureLog(QStringLiteral("ffmpeg/video"),
                                          QStringLiteral("Failed to decode frame due to invalid data")));

        // Media target redaction strips queries, credentials, and full local paths.
        QCOMPARE(sanitizeMediaTargetForLog(QStringLiteral("https://user:secret@cdn.example/video.mkv?token=abc#frag")),
                 QStringLiteral("https://cdn.example/<redacted>?<redacted>#<redacted>"));
        QCOMPARE(sanitizeMediaTargetForLog(QStringLiteral("file:///home/dev/Movies/sample.mkv")),
                 QStringLiteral("file://.../sample.mkv"));
        QCOMPARE(sanitizeMediaTargetForLog(QStringLiteral("/home/dev/Movies/sample.mkv")),
                 QStringLiteral("<path>/sample.mkv"));

        // Controller starts dormant and handles commands safely before init.
        MpvPlayerController controller;
        QCOMPARE(controller.backendAvailable(), static_cast<bool>(STREMIO_HAS_LIBMPV));
        QVERIFY(!controller.active());
        QVERIFY(!controller.hasMedia());
        QVERIFY(!controller.playing());
        controller.togglePause();
        controller.seekAbsolute(42.0);
        controller.stop();
        controller.switchRenderer(QStringLiteral("gpu"));
        QVERIFY(controller.fallbackWarning().contains(QStringLiteral("Dolby Vision Profile 5")));
        controller.switchRenderer(QStringLiteral("unknown-renderer"));
        QVERIFY(controller.fallbackWarning().contains(QStringLiteral("Dolby Vision Profile 5")));
        controller.switchRenderer(QStringLiteral("gpu-next"));
        QVERIFY(controller.fallbackWarning().isEmpty());

        // Phase 1D video engine normalization and effective hwdec resolution.
        QCOMPARE(normalizeVideoRendererName(QStringLiteral("GPU")), QStringLiteral("gpu"));
        QCOMPARE(normalizeVideoRendererName(QStringLiteral("vulkan")), QStringLiteral("gpu-next"));
        QCOMPARE(normalizeHwdecOverride(QStringLiteral("VAAPI-COPY")), QStringLiteral("vaapi-copy"));
        QCOMPARE(normalizeHwdecOverride(QStringLiteral("D3D11VA")), QStringLiteral("d3d11va"));
        QCOMPARE(normalizeHwdecOverride(QStringLiteral("d3d11va-copy")), QStringLiteral("d3d11va-copy"));
        QCOMPARE(normalizeHwdecOverride(QStringLiteral("off")), QStringLiteral("no"));
        QCOMPARE(normalizeHwdecOverride(QStringLiteral("unknown")), QStringLiteral("auto"));
        QCOMPARE(effectiveHwdecChain(QStringLiteral("auto"), QStringLiteral("vaapi,vaapi-copy"), false, true),
                 QStringLiteral("vaapi,vaapi-copy"));
        QCOMPARE(effectiveHwdecChain(QStringLiteral("nvdec"), QStringLiteral("vaapi,vaapi-copy"), false, true),
                 QStringLiteral("nvdec"));
        QCOMPARE(effectiveHwdecChain(QStringLiteral("vaapi"), QStringLiteral("vaapi,vaapi-copy"), true, true),
                 QStringLiteral("no"));
        QCOMPARE(effectiveHwdecChain(QStringLiteral("vaapi"), QStringLiteral("vaapi,vaapi-copy"), false, false),
                 QStringLiteral("no"));

        // Redacted player diagnostic summary never leaks URLs, queries, or paths.
        const VideoBackendDiagnostics sampleBackend {
            .requestedRenderer = VideoRendererPreference::GpuNext,
            .activeRenderer = VideoRendererActive::GpuNext,
            .fallbackReason = {},
            .graphicsApi = {},
            .glVendor = QStringLiteral("AMD"),
            .glRenderer = QStringLiteral("Radeon RX 570"),
            .glVersion = QStringLiteral("OpenGL 4.6"),
            .softwareRenderer = false,
            .isOpenGles = false,
            .glMajor = 4,
            .glMinor = 6,
            .targetPixelSize = QSize(1920, 1080),
            .targetBitDepth = 8,
            .hwdecChain = QStringLiteral("vaapi,vaapi-copy"),
            .displayRefreshRate = 75.0,
        };
        PlayerEngineDiagnosticsInfo diagInfo;
        diagInfo.activeHwdec = QStringLiteral("vaapi");
        diagInfo.configuredHwdec = QStringLiteral("vaapi,vaapi-copy");
        diagInfo.hardwareDecodingEnabled = true;
        diagInfo.videoSyncMode = QStringLiteral("audio");
        diagInfo.effectiveInterpolationMode = QStringLiteral("off");
        diagInfo.dvP7ElFallback = true;
        diagInfo.scalingProfile = QStringLiteral("battery");
        diagInfo.toneMapping = QStringLiteral("bt.2390");
        diagInfo.targetPeak = QStringLiteral("standard");
        diagInfo.effectiveDebandPreset = QStringLiteral("low");
        diagInfo.deinterlaceMode = QStringLiteral("auto");
        diagInfo.audioDeviceState = QStringLiteral("custom");
        diagInfo.audioPassthroughActive = false;
        diagInfo.audioChannels = QStringLiteral("5.1");
        diagInfo.audioLoudnessPreset = QStringLiteral("night");
        diagInfo.volumeMax = 200;
        diagInfo.audioPitchCorrection = true;
        diagInfo.effectiveSubAssOverride = QStringLiteral("scale");
        diagInfo.subHdrPeak = QStringLiteral("150");
        diagInfo.subFixTiming = true;
        diagInfo.cachePreset = QStringLiteral("large");
        diagInfo.seekPrecision = QStringLiteral("exact");
        diagInfo.screenshotFormat = QStringLiteral("webp");
        diagInfo.activeCustomShaderCount = 1;
        diagInfo.activeAdvancedOptionKeys = {QStringLiteral("gamma")};
        diagInfo.lastError = QStringLiteral("https://user:pass@cdn.example/a.mkv?token=sekrit");
        diagInfo.platformName = QStringLiteral("wayland");
        diagInfo.clientApiVersion = (2UL << 16) | 7UL;
        const QString report = buildRedactedPlayerDiagnostics(sampleBackend, diagInfo);
        QVERIFY(report.contains(QStringLiteral("active_renderer: gpu-next")));
        QVERIFY(report.contains(QStringLiteral("active_hwdec: vaapi")));
        QVERIFY(report.contains(QStringLiteral("dv_p7_el_fallback: enabled")));
        QVERIFY(report.contains(QStringLiteral("scaling_profile: battery")));
        QVERIFY(report.contains(QStringLiteral("tone_mapping: bt.2390")));
        QVERIFY(report.contains(QStringLiteral("deband_preset: low")));
        QVERIFY(report.contains(QStringLiteral("volume_max: 200")));
        QVERIFY(report.contains(QStringLiteral("audio_device: custom")));
        QVERIFY(report.contains(QStringLiteral("custom_shader_count: 1")));
        QVERIFY(report.contains(QStringLiteral("advanced_option_keys: gamma")));
        QVERIFY(report.contains(QStringLiteral("target_pixel_size: 1920x1080")));
        QVERIFY(report.contains(QStringLiteral("libmpv_client_api: 2.7")));
        QVERIFY(!report.contains(QStringLiteral("sekrit")));
        QVERIFY(!report.contains(QStringLiteral("pass@")));

        const VideoBackendDiagnostics d3dBackend {
            .requestedRenderer = VideoRendererPreference::GpuNext,
            .activeRenderer = VideoRendererActive::GpuNext,
            .fallbackReason = {},
            .graphicsApi = QStringLiteral("Direct3D 11"),
            .glVendor = QStringLiteral("Intel"),
            .glRenderer = QStringLiteral("Intel(R) Iris(R) Xe Graphics"),
            .glVersion = QStringLiteral("Direct3D 11 (FL 11.1)"),
            .softwareRenderer = false,
            .isOpenGles = false,
            .glMajor = 0,
            .glMinor = 0,
            .targetPixelSize = QSize(3840, 2160),
            .targetBitDepth = 10,
            .hwdecChain = QStringLiteral("d3d11va,d3d11va-copy"),
            .displayRefreshRate = 120.0,
        };
        PlayerEngineDiagnosticsInfo d3dDiagInfo;
        d3dDiagInfo.activeHwdec = QStringLiteral("d3d11va");
        d3dDiagInfo.configuredHwdec = QStringLiteral("d3d11va,d3d11va-copy");
        d3dDiagInfo.hardwareDecodingEnabled = true;
        d3dDiagInfo.videoSyncMode = QStringLiteral("audio");
        d3dDiagInfo.platformName = QStringLiteral("windows");
        d3dDiagInfo.clientApiVersion = (2UL << 16) | 7UL;
        const QString d3dReport = buildRedactedPlayerDiagnostics(d3dBackend, d3dDiagInfo);
        QVERIFY(d3dReport.contains(QStringLiteral("graphics_api: Direct3D 11")));
        QVERIFY(d3dReport.contains(QStringLiteral("gpu_vendor: Intel")));
        QVERIFY(d3dReport.contains(QStringLiteral("gpu_renderer: Intel(R) Iris(R) Xe Graphics")));
        QVERIFY(d3dReport.contains(QStringLiteral("gpu_version: Direct3D 11 (FL 11.1)")));
        QVERIFY(!d3dReport.contains(QStringLiteral("gl_api:")));
        QVERIFY(!d3dReport.contains(QStringLiteral("OpenGL 0.0")));

        const QString ctrlSummary = controller.diagnosticSummary();
        QVERIFY(ctrlSummary.contains(QStringLiteral("requested_renderer: gpu-next")));
        controller.shutdown();
    }

    void mpvControllerBridgeSignalsRedactionAndHardPaths() {
        using namespace stremio::qt;

        // Embedded file:// URLs inside prose errors must still redact local paths.
        const VideoBackendDiagnostics backend {};
        PlayerEngineDiagnosticsInfo proseErrorInfo;
        proseErrorInfo.activeHwdec = QStringLiteral("vaapi");
        proseErrorInfo.configuredHwdec = QStringLiteral("vaapi,vaapi-copy");
        proseErrorInfo.hardwareDecodingEnabled = true;
        proseErrorInfo.lastError = QStringLiteral("Playback error: file:///home/dev/Movies/secret.mkv");
        proseErrorInfo.platformName = QStringLiteral("wayland");
        proseErrorInfo.clientApiVersion = (2UL << 16) | 7UL;
        const QString proseErrorReport = buildRedactedPlayerDiagnostics(backend, proseErrorInfo);
        QVERIFY2(!proseErrorReport.contains(QStringLiteral("/home/dev")), qPrintable(proseErrorReport));
        QVERIFY2(proseErrorReport.contains(QStringLiteral("file://<redacted>")) ||
                     proseErrorReport.contains(QStringLiteral("file://.../secret.mkv")),
                 qPrintable(proseErrorReport));

        // Embedded HTTP credentials/queries inside prose errors must stay scrubbed too.
        PlayerEngineDiagnosticsInfo proseHttpInfo;
        proseHttpInfo.activeHwdec = QStringLiteral("vaapi");
        proseHttpInfo.configuredHwdec = QStringLiteral("vaapi,vaapi-copy");
        proseHttpInfo.hardwareDecodingEnabled = true;
        proseHttpInfo.lastError =
            QStringLiteral("Open failed: https://alice:hunter2@cdn.example/video.mkv?token=sekrit#frag");
        proseHttpInfo.platformName = QStringLiteral("wayland");
        proseHttpInfo.clientApiVersion = (2UL << 16) | 7UL;
        const QString proseHttpReport = buildRedactedPlayerDiagnostics(backend, proseHttpInfo);
        QVERIFY2(!proseHttpReport.contains(QStringLiteral("hunter2")), qPrintable(proseHttpReport));
        QVERIFY2(!proseHttpReport.contains(QStringLiteral("sekrit")), qPrintable(proseHttpReport));

        BridgeClient bridge;
        MpvPlayerController controller;
        controller.attachBridge(&bridge);

        // Unknown renderer must not overwrite an existing legacy warning.
        controller.switchRenderer(QStringLiteral("gpu"));
        const QString warningBefore = controller.fallbackWarning();
        QVERIFY(!warningBefore.isEmpty());
        controller.switchRenderer(QStringLiteral("bogus-renderer"));
        QCOMPARE(controller.fallbackWarning(), warningBefore);
        controller.switchRenderer(QStringLiteral("gpu-next"));
        QVERIFY(controller.fallbackWarning().isEmpty());

        // Opening clears prior error, flattens multiline title, and picks first non-empty stream line.
        emit bridge.playerErrorReceived(QStringLiteral("previous error"));
        QCOMPARE(controller.lastError(), QStringLiteral("previous error"));
        emit bridge.playerSkipSegmentUpdated(true, QStringLiteral("Skip Intro"));
        QVERIFY(controller.skipSegmentVisible());
        emit bridge.playerOpening(PlayerOpeningEntry {
            .title = QStringLiteral("  Show Name \n\n  Episode 1  "),
            .streamName = QStringLiteral("\n  \n  4K HDR REMUX \n Torrentio"),
            .isSeries = true,
            .activeVideoId = QStringLiteral("tt1:1:1"),
        });
        QVERIFY(controller.lastError().isEmpty());
        QVERIFY(!controller.skipSegmentVisible());
        QCOMPARE(controller.openingTitle(), QStringLiteral("Show Name · Episode 1"));
        QCOMPARE(controller.streamLabel(), QStringLiteral("4K HDR REMUX"));

        // Sleep timer label clearing resets the selected mode to 0.
        controller.setSleepMode(-1);
        QCOMPARE(controller.sleepTimerMode(), -1);
        emit bridge.playerSleepTimerLabelUpdated(QStringLiteral("End of episode"));
        QCOMPARE(controller.sleepTimerLabel(), QStringLiteral("End of episode"));
        emit bridge.playerSleepTimerLabelUpdated(QString());
        QCOMPARE(controller.sleepTimerMode(), 0);

        // Episode summary updates next-episode state.
        emit bridge.playerEpisodeSummaryUpdated(PlayerEpisodeSummaryEntry {
            .hasEpisodeSelector = true,
            .metaId = QStringLiteral("tt1"),
            .activeSeason = 1,
            .activeEpisodeIdx = 0,
            .activeVideoId = QStringLiteral("tt1:1:1"),
            .hasNextEpisode = true,
            .nextEpisodeTitle = QStringLiteral("S1E2 — Next"),
            .seriesName = QStringLiteral("Show Name"),
        });
        QVERIFY(controller.hasNextEpisode());
        QCOMPARE(controller.nextEpisodeTitle(), QStringLiteral("S1E2 — Next"));

        // Stream stats clamp bad inputs, clear when unavailable, and do not emit spuriously when still unavailable.
        QSignalSpy statsSpy(&controller, &MpvPlayerController::streamStatsChanged);
        emit bridge.streamingStatsUpdated(true, QStringLiteral("5 MB/s"), QStringLiteral("1 MB/s"), -4,
                                          std::numeric_limits<double>::quiet_NaN());
        QVERIFY(controller.hasStreamStats());
        QCOMPARE(controller.streamPeerCount(), 0);
        QCOMPARE(controller.streamProgress(), 0.0);
        QCOMPARE(statsSpy.count(), 1);

        emit bridge.streamingStatsUpdated(true, QStringLiteral("5 MB/s"), QStringLiteral("1 MB/s"), 12, 150.0);
        QCOMPARE(controller.streamPeerCount(), 12);
        QCOMPARE(controller.streamProgress(), 100.0);
        QCOMPARE(statsSpy.count(), 2);

        emit bridge.streamingStatsUpdated(false, QStringLiteral("9 MB/s"), QStringLiteral("2 MB/s"), 99, 50.0);
        QVERIFY(!controller.hasStreamStats());
        QVERIFY(controller.streamDownloadSpeed().isEmpty());
        QVERIFY(controller.streamUploadSpeed().isEmpty());
        QCOMPARE(controller.streamPeerCount(), 0);
        QCOMPARE(controller.streamProgress(), 0.0);
        QCOMPARE(statsSpy.count(), 3);

        emit bridge.streamingStatsUpdated(false, QStringLiteral("7 MB/s"), QStringLiteral("3 MB/s"), 5, 25.0);
        QCOMPARE(statsSpy.count(), 3);

        // Subtitle bottom margin clamps to [22, 160].
        controller.setSubtitleBottomMargin(-10);
        QCOMPARE(controller.subtitleBottomMargin(), 22);
        controller.setSubtitleBottomMargin(500);
        QCOMPARE(controller.subtitleBottomMargin(), 160);

        // Video engine settings enforce interpolation_mode off when displayResampleSync is false.
        VideoEngineSettingsState engineOff;
        engineOff.videoRenderer = QStringLiteral("gpu-next");
        engineOff.hwdecOverride = QStringLiteral("vaapi");
        engineOff.displayResampleSync = false;
        engineOff.interpolationMode = QStringLiteral("blend");
        engineOff.dvP7ElFallback = true;
        engineOff.debandPreset = QStringLiteral("high");
        engineOff.scalingProfile = QStringLiteral("battery");
        engineOff.volumeMax = 200;
        emit bridge.videoEngineSettingsUpdated(engineOff);
        QString summary = controller.diagnosticSummary();
        QVERIFY(summary.contains(QStringLiteral("video_sync: audio")));
        QVERIFY(summary.contains(QStringLiteral("interpolation_mode: off")));
        QVERIFY(summary.contains(QStringLiteral("configured_hwdec: vaapi")));
        QVERIFY(summary.contains(QStringLiteral("deband_preset: low")));
        QVERIFY(controller.debandSuppressedForBattery());
        QCOMPARE(controller.volumeMax(), 200);

        // Enable display-resample + motion; test graceful fallback when unsupported.
        controller.setMotionSupportedOverrideForTest(false);
        VideoEngineSettingsState engineMotion;
        engineMotion.videoRenderer = QStringLiteral("gpu-next");
        engineMotion.hwdecOverride = QStringLiteral("vaapi");
        engineMotion.displayResampleSync = true;
        engineMotion.interpolationMode = QStringLiteral("motion");
        engineMotion.dvP7ElFallback = false;
        engineMotion.debandPreset = QStringLiteral("medium");
        engineMotion.scalingProfile = QStringLiteral("balanced");
        emit bridge.videoEngineSettingsUpdated(engineMotion);
        summary = controller.diagnosticSummary();
        QVERIFY(summary.contains(QStringLiteral("video_sync: display-resample")));
        QVERIFY(summary.contains(QStringLiteral("interpolation_mode: blend")));
        QVERIFY(summary.contains(QStringLiteral("motion_interpolation_fallback: yes")));
        QVERIFY(controller.motionFallbackActive());
        QVERIFY(!controller.debandSuppressedForBattery());

        // Passthrough locks effective sync to audio and disables interpolation, then restores on disable.
        controller.setMotionSupportedOverrideForTest(true);
        VideoEngineSettingsState enginePassthrough;
        enginePassthrough.videoRenderer = QStringLiteral("gpu-next");
        enginePassthrough.hwdecOverride = QStringLiteral("vaapi");
        enginePassthrough.displayResampleSync = true;
        enginePassthrough.interpolationMode = QStringLiteral("motion");
        enginePassthrough.audioPassthroughEnabled = true;
        enginePassthrough.audioPassthroughCodecs = {QStringLiteral("ac3"), QStringLiteral("truehd")};
        enginePassthrough.customShaderPaths = {QStringLiteral("/home/dev/private-shaders/secret_shader.glsl")};
        enginePassthrough.advancedMpvOptions = {QStringLiteral("--vo=gpu"), QStringLiteral("gamma=5"),
                                                QStringLiteral("secret-opt=hunter2")};
        emit bridge.videoEngineSettingsUpdated(enginePassthrough);
        QVERIFY(controller.passthroughOverridingSync());
        summary = controller.diagnosticSummary();
        QVERIFY(summary.contains(QStringLiteral("video_sync: audio")));
        QVERIFY(summary.contains(QStringLiteral("passthrough_sync_override: active")));
        QVERIFY(summary.contains(QStringLiteral("interpolation_mode: off")));
        QVERIFY(summary.contains(QStringLiteral("custom_shader_count: 1")));
        QVERIFY(!summary.contains(QStringLiteral("secret_shader.glsl")));
        QVERIFY(!summary.contains(QStringLiteral("hunter2")));
        QVERIFY(!summary.contains(QStringLiteral("advanced_option_keys: vo")));

        enginePassthrough.audioPassthroughEnabled = false;
        enginePassthrough.audioPassthroughCodecs = {QStringLiteral("ac3")};
        enginePassthrough.customShaderPaths.clear();
        enginePassthrough.advancedMpvOptions.clear();
        emit bridge.videoEngineSettingsUpdated(enginePassthrough);
        QVERIFY(!controller.passthroughOverridingSync());
        summary = controller.diagnosticSummary();
        QVERIFY(summary.contains(QStringLiteral("video_sync: display-resample")));
        QVERIFY(summary.contains(QStringLiteral("interpolation_mode: motion")));

        // sub-ass-override: auto defers to synced assStyling; explicit overrides win.
        PlayerSubtitleStyleEntry subStyle;
        subStyle.assStyling = true;
        emit bridge.playerSubtitleStyleSynced(subStyle);
        QCOMPARE(controller.effectiveSubAssOverrideForTest(), QStringLiteral("no"));
        subStyle.assStyling = false;
        emit bridge.playerSubtitleStyleSynced(subStyle);
        QCOMPARE(controller.effectiveSubAssOverrideForTest(), QStringLiteral("scale"));
        VideoEngineSettingsState engineAss;
        engineAss.subAssOverride = QStringLiteral("strip");
        emit bridge.videoEngineSettingsUpdated(engineAss);
        QCOMPARE(controller.effectiveSubAssOverrideForTest(), QStringLiteral("strip"));

        // Global hardwareAcceleration=false forces configured_hwdec to no despite explicit override.
        SettingsSyncState settings;
        settings.hardwareAcceleration = false;
        emit bridge.settingsSynced(settings);
        QVERIFY(controller.diagnosticSummary().contains(QStringLiteral("configured_hwdec: no")));

        // Blocklist helper catches renderer, ICC, motion-debug, knee, and curl variants.
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("--NO-VO")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("no-icc-profile-auto")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("tone-mapping-knee-default")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("--curl-ssl-verify")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("motion-algo")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("scripts-append")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("http-header-fields-append")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("vo-toggle")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("http-header-fields-set")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("scripts-add")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("http-header-fields-pre")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("vo-clr")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("scripts-del")));
        QVERIFY(isBlocklistedMpvOption(QStringLiteral("http-header-fields-remove")));
        QVERIFY(!isBlocklistedMpvOption(QStringLiteral("gamma")));
        QVERIFY(!isBlocklistedMpvOption(QStringLiteral("contrast-append")));

        // Ephemeral session controls clamp inputs and reset on stop().
        controller.setAspectRatioOverride(QStringLiteral("21:9"));
        controller.setPanscan(2.5);
        controller.setVideoRotation(90);
        controller.stepAudioDelay(0.15);
        controller.stepSubDelay(-0.3);
        controller.setSessionDeinterlaceOverride(QStringLiteral("yes"));
        controller.setSessionDebandEnabled(true);
        QCOMPARE(controller.aspectRatioOverride(), QStringLiteral("21:9"));
        QCOMPARE(controller.panscan(), 1.0);
        QCOMPARE(controller.videoRotation(), 90);
        QCOMPARE(controller.audioDelaySecs(), 0.15);
        QCOMPARE(controller.subDelaySecs(), -0.3);
        QCOMPARE(controller.sessionDeinterlaceOverride(), QStringLiteral("yes"));
        QVERIFY(controller.sessionDebandActive());

        // Export without an active session sets a clear status rather than crashing.
        controller.exportDiagnostics();
        QVERIFY(controller.diagnosticsExportStatus().contains(QStringLiteral("not ready")));

        // stop() clears transient playback, stats, episode, skip, sleep, and session video state.
        controller.stop();
        QVERIFY(!controller.hasStreamStats());
        QVERIFY(controller.openingTitle().isEmpty());
        QVERIFY(controller.streamLabel().isEmpty());
        QVERIFY(!controller.skipSegmentVisible());
        QVERIFY(!controller.hasNextEpisode());
        QCOMPARE(controller.sleepTimerMode(), 0);
        QVERIFY(controller.sleepTimerLabel().isEmpty());
        QCOMPARE(controller.aspectRatioOverride(), QStringLiteral("auto"));
        QCOMPARE(controller.panscan(), 0.0);
        QCOMPARE(controller.videoRotation(), 0);
        QCOMPARE(controller.audioDelaySecs(), 0.0);
        QCOMPARE(controller.subDelaySecs(), 0.0);
        QVERIFY(controller.sessionDeinterlaceOverride().isEmpty());

        controller.shutdown();
    }

    void audioDeviceListParsingAndFallback() {
#if STREMIO_HAS_LIBMPV
        using namespace stremio::qt;

        BridgeClient bridge;
        MpvPlayerController controller;
        controller.attachBridge(&bridge);

        auto makeStr = [](const char* s) {
            mpv_node n {};
            n.format = MPV_FORMAT_STRING;
            n.u.string = const_cast<char*>(s);
            return n;
        };
        auto makeMap = [](char** keys, mpv_node* vals, int num, mpv_node_list* storage) {
            storage->num = num;
            storage->keys = keys;
            storage->values = vals;
            mpv_node n {};
            n.format = MPV_FORMAT_NODE_MAP;
            n.u.list = storage;
            return n;
        };

        // Save a USB DAC that is present initially, then disappears on unplug.
        VideoEngineSettingsState audioState;
        audioState.audioDevice = QStringLiteral("pipewire/usb-dac-1");
        emit bridge.videoEngineSettingsUpdated(audioState);

        char* devKeys[] = {const_cast<char*>("name"), const_cast<char*>("description")};
        mpv_node d1Vals[] = {makeStr("auto"), makeStr("Autoselect device")};
        mpv_node d2Vals[] = {makeStr("pipewire/usb-dac-1"), makeStr("  USB   DAC  ")};
        mpv_node d3Vals[] = {makeStr("pipewire/usb-dac-1"), makeStr("Duplicate USB DAC")};
        mpv_node_list l1 {}, l2 {}, l3 {};
        mpv_node entries[] = {makeMap(devKeys, d1Vals, 2, &l1), makeMap(devKeys, d2Vals, 2, &l2),
                              makeMap(devKeys, d3Vals, 2, &l3)};
        mpv_node_list rootList {};
        rootList.num = 3;
        rootList.values = entries;
        mpv_node root {};
        root.format = MPV_FORMAT_NODE_ARRAY;
        root.u.list = &rootList;

        controller.updateAudioDeviceListForTest(&root);
        QCOMPARE(controller.audioDeviceIds(),
                 (QStringList {QStringLiteral("auto"), QStringLiteral("pipewire/usb-dac-1")}));
        QCOMPARE(controller.audioDeviceLabels(),
                 (QStringList {QStringLiteral("Automatic"), QStringLiteral("USB DAC")}));
        QCOMPARE(controller.effectiveAudioDevice(), QStringLiteral("pipewire/usb-dac-1"));
        QVERIFY(!controller.audioDeviceMissing());

        // Simulate unplugging the USB DAC: fallback to auto without overwriting saved preference.
        mpv_node dOnlyVals[] = {makeStr("pipewire/speakers"), makeStr("Internal Speakers")};
        mpv_node_list lOnly {};
        mpv_node entriesUnplugged[] = {makeMap(devKeys, dOnlyVals, 2, &lOnly)};
        rootList.num = 1;
        rootList.values = entriesUnplugged;

        controller.updateAudioDeviceListForTest(&root);
        QCOMPARE(controller.audioDeviceIds(),
                 (QStringList {QStringLiteral("auto"), QStringLiteral("pipewire/speakers")}));
        QCOMPARE(controller.effectiveAudioDevice(), QStringLiteral("auto"));
        QVERIFY(controller.audioDeviceMissing());

        controller.shutdown();
#endif
    }

    void mpvTracksAndResumeRecoveryStateTransitions() {
        using namespace stremio::qt;

        BridgeClient bridge;
        MpvPlayerController controller;
        controller.attachBridge(&bridge);

        // 1. Addon subtitles assign negative IDs preserving list index, skip empty URLs,
        //    format labels, and suppress spurious tracksChanged on identical re-emits.
        QSignalSpy tracksSpy(&controller, &MpvPlayerController::tracksChanged);
        const QVector<PlayerSubtitleEntry> subs {
            PlayerSubtitleEntry {
                .id = QStringLiteral("s1"),
                .lang = QStringLiteral("eng"),
                .label = QStringLiteral("English"),
                .url = QStringLiteral("https://subs.example/en.srt"),
            },
            PlayerSubtitleEntry {
                .id = QStringLiteral("s2"),
                .lang = QStringLiteral("fra"),
                .label = QStringLiteral("French"),
                .url = QString(),
            },
            PlayerSubtitleEntry {
                .id = QStringLiteral("s3"),
                .lang = QStringLiteral("jpn"),
                .label = QStringLiteral("Japanese"),
                .url = QStringLiteral("https://subs.example/ja.srt"),
            },
        };
        emit bridge.playerSubtitlesUpdated(subs);
        QCOMPARE(tracksSpy.count(), 1);
        QCOMPARE(controller.subtitleTrackIds(), (QList<int> {-1, -3}));
        QCOMPARE(controller.subtitleTrackLabels(),
                 (QStringList {QStringLiteral("English • Addon"), QStringLiteral("Japanese • JPN • Addon")}));

        emit bridge.playerSubtitlesUpdated(subs);
        QCOMPARE(tracksSpy.count(), 1);

        // Marking an addon URL as already requested drops it from the pending list.
        controller.markAddonSubtitleRequestedForTest(QStringLiteral("https://subs.example/en.srt"));
        QCOMPARE(tracksSpy.count(), 2);
        QCOMPARE(controller.subtitleTrackIds(), (QList<int> {-3}));

#if STREMIO_HAS_LIBMPV
        // 2. updateTrackList parses valid audio/sub nodes, ignores video/negative IDs,
        //    and appends remaining pending addon subtitles after embedded ones.
        auto makeStr = [](const char* value) {
            mpv_node node {};
            node.format = MPV_FORMAT_STRING;
            node.u.string = const_cast<char*>(value);
            return node;
        };
        auto makeInt = [](std::int64_t value) {
            mpv_node node {};
            node.format = MPV_FORMAT_INT64;
            node.u.int64 = value;
            return node;
        };
        auto makeFlag = [](int value) {
            mpv_node node {};
            node.format = MPV_FORMAT_FLAG;
            node.u.flag = value;
            return node;
        };
        auto makeMap = [](char** keys, mpv_node* values, int count, mpv_node_list* list) {
            list->num = count;
            list->keys = keys;
            list->values = values;
            mpv_node node {};
            node.format = MPV_FORMAT_NODE_MAP;
            node.u.list = list;
            return node;
        };

        char* audioKeys[] = {const_cast<char*>("type"), const_cast<char*>("id"), const_cast<char*>("title"),
                             const_cast<char*>("lang"), const_cast<char*>("codec")};
        mpv_node audioVals[] = {makeStr("audio"), makeInt(1), makeStr("Main"), makeStr("eng"), makeStr("eac3")};
        mpv_node_list audioList {};

        char* videoKeys[] = {const_cast<char*>("type"), const_cast<char*>("id")};
        mpv_node videoVals[] = {makeStr("video"), makeInt(1)};
        mpv_node_list videoList {};

        char* badSubKeys[] = {const_cast<char*>("type"), const_cast<char*>("id")};
        mpv_node badSubVals[] = {makeStr("sub"), makeInt(-1)};
        mpv_node_list badSubList {};

        char* extSubKeys[] = {const_cast<char*>("type"), const_cast<char*>("id"), const_cast<char*>("title"),
                              const_cast<char*>("lang"), const_cast<char*>("external")};
        mpv_node extSubVals[] = {makeStr("sub"), makeInt(2), makeStr("English"), makeStr("eng"), makeFlag(1)};
        mpv_node_list extSubList {};

        mpv_node entries[] = {
            makeMap(audioKeys, audioVals, 5, &audioList),
            makeMap(videoKeys, videoVals, 2, &videoList),
            makeMap(badSubKeys, badSubVals, 2, &badSubList),
            makeMap(extSubKeys, extSubVals, 5, &extSubList),
        };
        mpv_node_list rootList {};
        rootList.num = 4;
        rootList.values = entries;
        mpv_node root {};
        root.format = MPV_FORMAT_NODE_ARRAY;
        root.u.list = &rootList;

        const int beforeTrackUpdate = tracksSpy.count();
        controller.updateTrackListForTest(&root);
        QVERIFY(tracksSpy.count() > beforeTrackUpdate);
        QCOMPARE(controller.audioTrackIds(), (QList<int> {1}));
        QCOMPARE(controller.audioTrackLabels(), (QStringList {QStringLiteral("Main • ENG • EAC3")}));
        QCOMPARE(controller.subtitleTrackIds(), (QList<int> {2, -3}));
        QCOMPARE(controller.subtitleTrackLabels(),
                 (QStringList {QStringLiteral("English • Addon"), QStringLiteral("Japanese • JPN • Addon")}));

        // Identical track list must not emit a duplicate tracksChanged signal.
        const int afterTrackUpdate = tracksSpy.count();
        controller.updateTrackListForTest(&root);
        QCOMPARE(tracksSpy.count(), afterTrackUpdate);
#endif

        // stop() clears embedded and pending addon subtitle tracks.
        controller.stop();
        QVERIFY(controller.subtitleTrackIds().isEmpty());
        QVERIFY(controller.subtitleTrackLabels().isEmpty());

        // 3. Resume recovery snapshot ignores inactive/no-media states, refuses to overwrite
        //    an already-pending snapshot, and waits for a real active renderer before clearing.
        controller.seedRecoveryStateForTest(false, false, 10.0, false);
        controller.triggerContextInvalidatedForTest();
        QVERIFY(!controller.resumeRecoveryPendingForTest());

        controller.seedRecoveryStateForTest(true, true, 42.5, false);
        controller.triggerContextInvalidatedForTest();
        QVERIFY(controller.resumeRecoveryPendingForTest());
        QCOMPARE(controller.resumeRecoveryPositionForTest(), 42.5);
        QCOMPARE(controller.resumeRecoveryWasPausedForTest(), false);

        // Moving position and suspending while recovery is pending must NOT overwrite the snapshot.
        controller.seedRecoveryStateForTest(true, true, 99.0, true);
        controller.triggerContextInvalidatedForTest();
        QCOMPARE(controller.resumeRecoveryPositionForTest(), 42.5);
        QCOMPARE(controller.resumeRecoveryWasPausedForTest(), false);

        // VideoRendererActive::None must leave the snapshot pending until the backend recovers.
        controller.triggerContextRecoveryForTest(VideoRendererActive::None);
        QVERIFY(controller.resumeRecoveryPendingForTest());

        // A real active renderer consumes the recovery snapshot exactly once.
        controller.triggerContextRecoveryForTest(VideoRendererActive::GpuNext);
        QVERIFY(!controller.resumeRecoveryPendingForTest());

        // System suspend saves the snapshot even if playback was running.
        controller.seedRecoveryStateForTest(true, true, 120.0, false);
        controller.triggerSystemSuspendingForTest();
        QVERIFY(controller.resumeRecoveryPendingForTest());
        QCOMPARE(controller.resumeRecoveryPositionForTest(), 120.0);
        QCOMPARE(controller.resumeRecoveryWasPausedForTest(), false);

        controller.shutdown();
    }

    void playerUrlValidationSubtitleProxyAndHudFocus() {
        using namespace stremio::qt;

        // Non-public addon media/subtitle hosts are rejected; configured
        // streaming server origins remain playable even on loopback/LAN.
        for (const QString& allowed :
             {QStringLiteral("https://cdn.example/video.mkv"), QStringLiteral("http://8.8.8.8/video"),
              QStringLiteral("http://[2606:4700:4700::1111]/video")}) {
            QVERIFY2(MpvPlayerController::isAllowedAddonSubtitleUrl(allowed), qPrintable(allowed));
            QVERIFY2(MpvPlayerController::isAllowedPlaybackUrl(allowed, QString()), qPrintable(allowed));
        }
        for (const QString& rejected :
             {QStringLiteral("http://127.0.0.1:11470/x"), QStringLiteral("http://localhost/x"),
              QStringLiteral("http://foo.localhost/x"), QStringLiteral("http://10.0.0.1/x"),
              QStringLiteral("http://172.16.0.1/x"), QStringLiteral("http://192.168.1.1/x"),
              QStringLiteral("http://169.254.169.254/x"), QStringLiteral("http://100.64.0.1/x"),
              QStringLiteral("http://192.0.2.1/x"), QStringLiteral("http://[::1]/x"),
              QStringLiteral("http://[fe80::1]/x"), QStringLiteral("http://[fd00::1]/x"),
              QStringLiteral("http://[2001:db8::1]/x"), QStringLiteral("http://[::ffff:127.0.0.1]/x"),
              QStringLiteral("ftp://example.com/x"), QStringLiteral("file:///etc/passwd")}) {
            QVERIFY2(!MpvPlayerController::isAllowedAddonSubtitleUrl(rejected), qPrintable(rejected));
            QVERIFY2(!MpvPlayerController::isAllowedPlaybackUrl(rejected, QString()), qPrintable(rejected));
        }
        QVERIFY(MpvPlayerController::isAllowedPlaybackUrl(QStringLiteral("http://192.168.1.50:11470/abc/0"),
                                                          QStringLiteral("http://192.168.1.50:11470/")));
        QVERIFY(MpvPlayerController::isAllowedPlaybackUrl(QStringLiteral("http://127.0.0.1:11470/abc/0"),
                                                          QStringLiteral("http://127.0.0.1:11470")));
        QVERIFY(!MpvPlayerController::isAllowedPlaybackUrl(QStringLiteral("http://192.168.1.50:11471/abc/0"),
                                                           QStringLiteral("http://192.168.1.50:11470/")));
        QVERIFY(!MpvPlayerController::isAllowedPlaybackUrl(QStringLiteral("http://127.0.0.1:11470/abc/0"), QString()));
        QVERIFY(MpvPlayerController::isAllowedVerifiedLocalUrl(
            QStringLiteral("http://127.0.0.1:11470/ipc/downloader/stream?id=abc")));
        QVERIFY(MpvPlayerController::isAllowedVerifiedLocalUrl(
            QStringLiteral("http://[::1]:11470/ipc/downloader/asset?id=abc&key=subtitles-0")));
        QVERIFY(!MpvPlayerController::isAllowedVerifiedLocalUrl(
            QStringLiteral("http://user:pass@127.0.0.1:11470/ipc/downloader/stream?id=abc")));
        QVERIFY(!MpvPlayerController::isAllowedVerifiedLocalUrl(
            QStringLiteral("http://192.168.1.50:11470/ipc/downloader/stream?id=abc")));
        QVERIFY(!MpvPlayerController::isAllowedVerifiedLocalUrl(
            QStringLiteral("https://127.0.0.1:11470/ipc/downloader/stream?id=abc")));

        // Addon subtitles with active HTTP headers are fetched through the local
        // streaming server proxy URL, preserving the original URL as the query value.
        const QString proxy = MpvPlayerController::proxiedSubtitleUrl(QStringLiteral("http://127.0.0.1:11470/"),
                                                                      QStringLiteral("https://subs.example/en.srt"));
        QVERIFY(!proxy.isEmpty());
        const QUrl proxyUrl(proxy);
        QCOMPARE(proxyUrl.scheme(), QStringLiteral("http"));
        QCOMPARE(proxyUrl.host(), QStringLiteral("127.0.0.1"));
        QCOMPARE(proxyUrl.port(), 11470);
        QCOMPARE(proxyUrl.path(), QStringLiteral("/subtitles.vtt"));
        QCOMPARE(QUrlQuery(proxyUrl).queryItemValue(QStringLiteral("from")),
                 QStringLiteral("https://subs.example/en.srt"));
        QVERIFY(MpvPlayerController::proxiedSubtitleUrl(QStringLiteral("not a url"),
                                                        QStringLiteral("https://subs.example/en.srt"))
                    .isEmpty());
        QVERIFY(MpvPlayerController::proxiedSubtitleUrl(QStringLiteral("http://127.0.0.1:11470/"),
                                                        QStringLiteral("http://127.0.0.1/private.srt"))
                    .isEmpty());

        // A focused HUD control keeps auto-hide disabled until focus returns to the page root.
        QQmlEngine engine;
        registerStremioImageProviders(engine);
        auto* qmlPlayer = engine.singletonInstance<MpvPlayerController*>(QStringLiteral("Stremio"),
                                                                         QStringLiteral("MpvPlayerController"));
        QVERIFY(qmlPlayer != nullptr);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/PlayerPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QQuickWindow window;
        window.resize(800, 600);
        QScopedPointer<QQuickItem> page(qobject_cast<QQuickItem*>(component.create(engine.rootContext())));
        QVERIFY(!page.isNull());
        page->setParentItem(window.contentItem());
        page->setSize(QSizeF(window.width(), window.height()));
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        QVERIFY(QTest::qWaitForWindowActive(&window));
        page->forceActiveFocus(Qt::OtherFocusReason);
        QTRY_VERIFY(!page->property("anyControlFocused").toBool());
        QQuickItem* focusableControl = nullptr;
        const auto children = page->findChildren<QQuickItem*>();
        for (QQuickItem* child : children) {
            if (child != page.data() && child->isVisible() &&
                child->property("iconName").toString() == QStringLiteral("chevron-back")) {
                focusableControl = child;
                break;
            }
        }
        QVERIFY(focusableControl != nullptr);
        focusableControl->forceActiveFocus(Qt::TabFocusReason);
        QTRY_VERIFY(focusableControl->hasActiveFocus());
        QTRY_VERIFY(page->property("anyControlFocused").toBool());
        QVERIFY(!page->property("canAutoHideControls").toBool());
        page->forceActiveFocus(Qt::OtherFocusReason);
        QTRY_VERIFY(!page->property("anyControlFocused").toBool());
        page.reset();
        window.hide();
        qmlPlayer->shutdown();
    }

    void playerPlaceholderPageFormattingAndEscapePrecedence() {
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* settings = engine.singletonInstance<stremio::qt::SettingsController*>(
            QStringLiteral("Stremio"), QStringLiteral("SettingsController"));
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* player = engine.singletonInstance<stremio::qt::MpvPlayerController*>(
            QStringLiteral("Stremio"), QStringLiteral("MpvPlayerController"));
        QVERIFY(settings != nullptr);
        QVERIFY(bridge != nullptr);
        QVERIFY(player != nullptr);
        bridge->setForcedDispatchResultForTest(true);
        player->attachBridge(bridge);

        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/PlayerPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QScopedPointer<QQuickItem> page(qobject_cast<QQuickItem*>(component.create(engine.rootContext())));
        QVERIFY(!page.isNull());

        // shouldUseFfmpegStream routes only local streaming server HTTP(S) URLs through ffmpeg://.
        QVERIFY(stremio::qt::MpvPlayerController::shouldUseFfmpegStream(
            QStringLiteral("http://127.0.0.1:11470/infohash/0"), QString()));
        QVERIFY(stremio::qt::MpvPlayerController::shouldUseFfmpegStream(
            QStringLiteral("http://localhost:11470/infohash/0"), QString()));
        QVERIFY(stremio::qt::MpvPlayerController::shouldUseFfmpegStream(QStringLiteral("http://[::1]:11470/infohash/0"),
                                                                        QString()));
        QVERIFY(stremio::qt::MpvPlayerController::shouldUseFfmpegStream(
            QStringLiteral("http://192.168.1.50:11470/infohash/0"), QStringLiteral("http://192.168.1.50:11470/")));
        QVERIFY(!stremio::qt::MpvPlayerController::shouldUseFfmpegStream(
            QStringLiteral("https://cdn.debrid.example/movie.mkv"), QStringLiteral("http://127.0.0.1:11470/")));
        QVERIFY(!stremio::qt::MpvPlayerController::shouldUseFfmpegStream(
            QStringLiteral("https://192.168.1.50:11470/movie.mkv"), QStringLiteral("http://192.168.1.50:11470/")));
        QVERIFY(!stremio::qt::MpvPlayerController::shouldUseFfmpegStream(QStringLiteral("/tmp/movie.mkv"), QString()));

        const auto callFormatTime = [&page](double seconds) {
            QString result;
            QMetaObject::invokeMethod(page.data(), "formatTime", Q_RETURN_ARG(QString, result), Q_ARG(double, seconds));
            return result;
        };
        QCOMPARE(callFormatTime(-5.0), QStringLiteral("0:00"));
        QCOMPARE(callFormatTime(std::numeric_limits<double>::quiet_NaN()), QStringLiteral("0:00"));
        QCOMPARE(callFormatTime(std::numeric_limits<double>::infinity()), QStringLiteral("0:00"));
        QCOMPARE(callFormatTime(0.0), QStringLiteral("0:00"));
        QCOMPARE(callFormatTime(9.9), QStringLiteral("0:09"));
        QCOMPARE(callFormatTime(65.0), QStringLiteral("1:05"));
        QCOMPARE(callFormatTime(3661.0), QStringLiteral("1:01:01"));

        const auto callFormatAccessibleTime = [&page](double seconds) {
            QString result;
            QMetaObject::invokeMethod(page.data(), "formatAccessibleTime", Q_RETURN_ARG(QString, result),
                                      Q_ARG(double, seconds));
            return result;
        };
        QCOMPARE(callFormatAccessibleTime(-5.0), QStringLiteral("0 seconds"));
        QCOMPARE(callFormatAccessibleTime(0.0), QStringLiteral("0 seconds"));
        QCOMPARE(callFormatAccessibleTime(1.0), QStringLiteral("1 second"));
        QCOMPARE(callFormatAccessibleTime(860.0), QStringLiteral("14 minutes 20 seconds"));
        QCOMPARE(callFormatAccessibleTime(3661.0), QStringLiteral("1 hour 1 minute 1 second"));
        QCOMPARE(callFormatAccessibleTime(7200.0), QStringLiteral("2 hours"));

        // Opening a stream before hasMedia becomes true shows the loading state rather than the empty card.
        QCOMPARE(page->property("isOpeningStream").toBool(), false);
        stremio::qt::PlayerOpeningEntry opening;
        opening.title = QStringLiteral("Test Movie");
        emit bridge->playerOpening(opening);
        QCOMPARE(page->property("isOpeningStream").toBool(), true);
        emit bridge->playerErrorReceived(QStringLiteral("Stream failed"));
        QCOMPARE(page->property("isOpeningStream").toBool(), false);
        player->clearError();

        // Toggling keepControlsVisible pins controls on screen.
        QCOMPARE(page->property("keepControlsVisible").toBool(), false);
        QMetaObject::invokeMethod(page.data(), "toggleKeepControlsVisible");
        QCOMPARE(page->property("keepControlsVisible").toBool(), true);
        QCOMPARE(page->property("controlsVisible").toBool(), true);
        QMetaObject::invokeMethod(page.data(), "toggleKeepControlsVisible");
        QCOMPARE(page->property("keepControlsVisible").toBool(), false);

        const auto callFormatSpeed = [&page](double bytesPerSec) {
            QString result;
            QMetaObject::invokeMethod(page.data(), "formatSpeed", Q_RETURN_ARG(QString, result),
                                      Q_ARG(double, bytesPerSec));
            return result;
        };
        QCOMPARE(callFormatSpeed(0.0), QString());
        QCOMPARE(callFormatSpeed(-100.0), QString());
        QCOMPARE(callFormatSpeed(512.0), QStringLiteral("512 B/s"));
        QCOMPARE(callFormatSpeed(2048.0), QStringLiteral("2 KB/s"));
        QCOMPARE(callFormatSpeed(1572864.0), QStringLiteral("1.5 MB/s"));

        // Stream stats text formats clamped progress, download speed, and peer count.
        emit bridge->streamingStatsUpdated(true, QStringLiteral("4 MB/s"), QString(), 8, 120.0);
        QString torrentText;
        QMetaObject::invokeMethod(page.data(), "torrentStatsText", Q_RETURN_ARG(QString, torrentText));
        QCOMPARE(torrentText, QStringLiteral("100% • 4 MB/s • 8 peers"));

        emit bridge->streamingStatsUpdated(false, QString(), QString(), 0, 0.0);
        QMetaObject::invokeMethod(page.data(), "torrentStatsText", Q_RETURN_ARG(QString, torrentText));
        QCOMPARE(torrentText, QString());

        // When fullscreen and escExitFullscreen is enabled, handleBackOrEscape emits
        // fullscreenToggleRequested rather than navigating back.
        settings->setEscExitFullscreen(true);
        page->setProperty("isFullscreen", true);
        QSignalSpy fullscreenSpy(page.data(), SIGNAL(fullscreenToggleRequested()));
        QMetaObject::invokeMethod(page.data(), "handleBackOrEscape");
        QCOMPARE(fullscreenSpy.count(), 1);
    }

    void playerChaptersParsingNavigationSkipSegmentsAndHoverPreview() {
        stremio::qt::MpvPlayerController controller;
        QSignalSpy chaptersSpy(&controller, &stremio::qt::MpvPlayerController::chaptersChanged);
        QSignalSpy currentChapterSpy(&controller, &stremio::qt::MpvPlayerController::currentChapterChanged);
        QSignalSpy navigatedSpy(&controller, &stremio::qt::MpvPlayerController::chapterNavigated);
        QSignalSpy skipSegmentsSpy(&controller, &stremio::qt::MpvPlayerController::skipSegmentsChanged);

#if STREMIO_HAS_LIBMPV
        auto makeStr = [](const char* value) {
            mpv_node node {};
            node.format = MPV_FORMAT_STRING;
            node.u.string = const_cast<char*>(value);
            return node;
        };
        auto makeDouble = [](double value) {
            mpv_node node {};
            node.format = MPV_FORMAT_DOUBLE;
            node.u.double_ = value;
            return node;
        };
        auto makeInt = [](std::int64_t value) {
            mpv_node node {};
            node.format = MPV_FORMAT_INT64;
            node.u.int64 = value;
            return node;
        };
        auto makeMap = [](char** keys, mpv_node* values, int count, mpv_node_list* list) {
            list->num = count;
            list->keys = keys;
            list->values = values;
            mpv_node node {};
            node.format = MPV_FORMAT_NODE_MAP;
            node.u.list = list;
            return node;
        };

        char* timeTitleKeys[] = {const_cast<char*>("time"), const_cast<char*>("title")};
        // Out-of-order, missing title, duplicate timestamp (titled wins), integer time, negative, NaN.
        mpv_node c1Vals[] = {makeDouble(120.0), makeStr("  Act\tOne \n")};
        mpv_node_list c1List {};
        mpv_node c2Vals[] = {makeDouble(0.0), makeStr("")};
        mpv_node_list c2List {};
        mpv_node c3Vals[] = {makeDouble(0.0002), makeStr("Prologue")};
        mpv_node_list c3List {};
        mpv_node c4Vals[] = {makeInt(60), makeStr("   ")};
        mpv_node_list c4List {};
        mpv_node cBadNegVals[] = {makeDouble(-10.0), makeStr("Negative")};
        mpv_node_list cBadNegList {};
        mpv_node cBadNanVals[] = {makeDouble(std::numeric_limits<double>::quiet_NaN()), makeStr("NaN")};
        mpv_node_list cBadNanList {};

        mpv_node entries[] = {
            makeMap(timeTitleKeys, c1Vals, 2, &c1List),           makeMap(timeTitleKeys, c2Vals, 2, &c2List),
            makeMap(timeTitleKeys, c3Vals, 2, &c3List),           makeMap(timeTitleKeys, c4Vals, 2, &c4List),
            makeMap(timeTitleKeys, cBadNegVals, 2, &cBadNegList), makeMap(timeTitleKeys, cBadNanVals, 2, &cBadNanList),
        };
        mpv_node_list rootList {};
        rootList.num = 6;
        rootList.values = entries;
        mpv_node root {};
        root.format = MPV_FORMAT_NODE_ARRAY;
        root.u.list = &rootList;

        controller.updateChapterListForTest(&root);
        QCOMPARE(chaptersSpy.count(), 1);
        QCOMPARE(controller.chapterCount(), 3);
        QCOMPARE(controller.chapterTimes(), (QList<double> {0.0, 60.0, 120.0}));
        QCOMPARE(controller.chapterTitles(),
                 (QStringList {QStringLiteral("Prologue"), QStringLiteral("Chapter 2"), QStringLiteral("Act One")}));

        // Duplicate identical update must not emit chaptersChanged again.
        controller.updateChapterListForTest(&root);
        QCOMPARE(chaptersSpy.count(), 1);

        // Chapter lookup & navigation boundaries.
        controller.seedPositionAndDurationForTest(0.0, 300.0);
        QCOMPARE(controller.currentChapterIndex(), 0);
        QCOMPARE(controller.chapterTitleAt(-1.0), QString());
        QCOMPARE(controller.chapterTitleAt(std::numeric_limits<double>::quiet_NaN()), QString());
        QCOMPARE(controller.chapterTitleAt(0.0), QStringLiteral("Prologue"));
        QCOMPARE(controller.chapterTitleAt(59.99), QStringLiteral("Prologue"));
        QCOMPARE(controller.chapterTitleAt(60.0), QStringLiteral("Chapter 2"));
        QCOMPARE(controller.chapterTitleAt(250.0), QStringLiteral("Act One"));

        // Navigating forward from chapter 0 lands on chapter 1; from last chapter is a no-op.
        QVERIFY(controller.nextChapter());
        QCOMPARE(controller.currentChapterIndex(), 1);
        QCOMPARE(navigatedSpy.count(), 1);
        controller.seedPositionAndDurationForTest(150.0, 300.0);
        QVERIFY(!controller.nextChapter());
        QCOMPARE(controller.currentChapterIndex(), 2);

        // Navigating backward >3s into a chapter restarts that chapter; <=3s goes to previous.
        QVERIFY(controller.previousChapter());
        QCOMPARE(controller.currentChapterIndex(), 2);
        controller.seedPositionAndDurationForTest(121.0, 300.0);
        QVERIFY(controller.previousChapter());
        QCOMPARE(controller.currentChapterIndex(), 1);
        QVERIFY(currentChapterSpy.count() > 0);
#endif

        // Skip-segment updates filter invalid entries and suppress duplicates.
        const QVector<stremio::qt::PlayerSkipSegmentEntry> segments {
            {.kind = QStringLiteral("recap"), .label = QStringLiteral("Recap"), .startSecs = 10.0, .endSecs = 45.0},
            {.kind = QStringLiteral("intro"), .label = QStringLiteral("Intro"), .startSecs = 60.0, .endSecs = 120.0},
            {.kind = QStringLiteral("credits"), .label = QStringLiteral("Bad"), .startSecs = 90.0, .endSecs = 90.0},
            {.kind = QStringLiteral("preview"),
             .label = QStringLiteral("NaN"),
             .startSecs = std::numeric_limits<double>::quiet_NaN(),
             .endSecs = 200.0},
        };
        controller.setSkipSegmentsForTest(segments);
        QCOMPARE(skipSegmentsSpy.count(), 1);
        QCOMPARE(controller.skipSegmentCount(), 2);
        controller.setSkipSegmentsForTest(segments);
        QCOMPARE(skipSegmentsSpy.count(), 1);

        QCOMPARE(controller.skipSegmentKindAt(5.0), QString());
        QCOMPARE(controller.skipSegmentKindAt(std::numeric_limits<double>::quiet_NaN()), QString());
        QCOMPARE(controller.skipSegmentKindAt(10.0), QStringLiteral("recap"));
        QCOMPARE(controller.skipSegmentLabelAt(10.0), QStringLiteral("Recap"));
        QCOMPARE(controller.skipSegmentKindAt(44.999), QStringLiteral("recap"));
        QCOMPARE(controller.skipSegmentKindAt(45.0), QString());
        QCOMPARE(controller.skipSegmentKindAt(75.0), QStringLiteral("intro"));

        // stop() clears both chapter state and skip segments.
        controller.stop();
        QCOMPARE(controller.chapterCount(), 0);
        QCOMPARE(controller.currentChapterIndex(), -1);
        QCOMPARE(controller.skipSegmentCount(), 0);
        QCOMPARE(controller.chapterTitleAt(10.0), QString());
        QCOMPARE(controller.skipSegmentKindAt(10.0), QString());

        // Hover preview text formatting inside PlayerPage.qml.
        QQmlEngine engine;
        stremio::qt::registerStremioImageProviders(engine);
        auto* bridge = engine.singletonInstance<stremio::qt::BridgeClient*>(QStringLiteral("Stremio"),
                                                                            QStringLiteral("BridgeClient"));
        auto* qmlPlayer = engine.singletonInstance<stremio::qt::MpvPlayerController*>(
            QStringLiteral("Stremio"), QStringLiteral("MpvPlayerController"));
        QVERIFY(bridge != nullptr);
        QVERIFY(qmlPlayer != nullptr);
        qmlPlayer->attachBridge(bridge);
        QQmlComponent component(&engine, QUrl(QStringLiteral("qrc:/qt/qml/Stremio/PlayerPage.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));
        QScopedPointer<QQuickItem> page(qobject_cast<QQuickItem*>(component.create(engine.rootContext())));
        QVERIFY(!page.isNull());

        qmlPlayer->setSkipSegmentsForTest(segments);
#if STREMIO_HAS_LIBMPV
        qmlPlayer->updateChapterListForTest(&root);
#endif
        const auto callPreview = [&page](double seconds) {
            QString result;
            QMetaObject::invokeMethod(page.data(), "seekPreviewTextForTime", Q_RETURN_ARG(QString, result),
                                      Q_ARG(double, seconds));
            return result;
        };
        QCOMPARE(callPreview(-5.0), QStringLiteral("0:00"));
        QCOMPARE(callPreview(std::numeric_limits<double>::quiet_NaN()), QStringLiteral("0:00"));
#if STREMIO_HAS_LIBMPV
        QCOMPARE(callPreview(20.0), QStringLiteral("Recap • Prologue • 0:20"));
        QCOMPARE(callPreview(150.0), QStringLiteral("Act One • 2:30"));

        // Identical chapter title and skip segment label must not duplicate in the pill.
        mpv_node dupChapVals[] = {makeDouble(60.0), makeStr("Intro")};
        mpv_node_list dupChapList {};
        mpv_node dupChapEntries[] = {makeMap(timeTitleKeys, dupChapVals, 2, &dupChapList)};
        mpv_node_list dupRootList {};
        dupRootList.num = 1;
        dupRootList.values = dupChapEntries;
        mpv_node dupRoot {};
        dupRoot.format = MPV_FORMAT_NODE_ARRAY;
        dupRoot.u.list = &dupRootList;
        qmlPlayer->updateChapterListForTest(&dupRoot);
        QCOMPARE(callPreview(70.0), QStringLiteral("Intro • 1:10"));
#else
        QCOMPARE(callPreview(20.0), QStringLiteral("Recap • 0:20"));
#endif
        // Opening a new stream clears chapters and skip segments before loadMedia arrives.
        stremio::qt::PlayerOpeningEntry nextOpening;
        nextOpening.title = QStringLiteral("Next Episode");
        emit bridge->playerOpening(nextOpening);
        QCOMPARE(qmlPlayer->chapterCount(), 0);
        QCOMPARE(qmlPlayer->skipSegmentCount(), 0);
        QCOMPARE(callPreview(20.0), QStringLiteral("0:20"));

        // shutdown() also clears both chapter state and skip segments.
        qmlPlayer->setSkipSegmentsForTest(segments);
#if STREMIO_HAS_LIBMPV
        qmlPlayer->updateChapterListForTest(&root);
#endif
        qmlPlayer->shutdown();
        QCOMPARE(qmlPlayer->chapterCount(), 0);
        QCOMPARE(qmlPlayer->skipSegmentCount(), 0);

        controller.shutdown();
    }

    void smoothWheelHandlerScrollsResponsively() {
        QQmlEngine engine;
        QQmlComponent component(&engine);
        component.setData(QByteArrayLiteral(R"QML(
            import QtQuick
            import Stremio

            Flickable {
                id: flick
                width: 400
                height: 300
                contentWidth: 400
                contentHeight: 2000
                flickDeceleration: 3200
                maximumFlickVelocity: 4500
                boundsBehavior: Flickable.StopAtBounds

                SmoothWheelHandler {
                    targetFlickable: flick
                }
            }
        )QML"),
                          QUrl(QStringLiteral("qrc:/qt/qml/Stremio/TestSmoothWheel.qml")));
        QVERIFY2(component.isReady(), qPrintable(component.errorString()));

        QQuickWindow window;
        window.resize(400, 300);
        QScopedPointer<QObject> obj(component.create());
        auto* flick = qobject_cast<QQuickItem*>(obj.data());
        QVERIFY(flick != nullptr);
        flick->setParentItem(window.contentItem());
        window.show();
        QVERIFY(QTest::qWaitForWindowExposed(&window));

        const QPointF localPos(200.0, 150.0);
        const QPointF globalPos = window.mapToGlobal(localPos);

        const auto waitForScrollSettle = [flick]() {
            QTest::qWait(220);
            qreal prev = flick->property("contentY").toReal();
            for (int i = 0; i < 10; ++i) {
                QTest::qWait(25);
                const qreal cur = flick->property("contentY").toReal();
                if (qAbs(cur - prev) < 0.01 && !flick->property("flicking").toBool()) {
                    return;
                }
                prev = cur;
            }
        };

        // One discrete mouse-wheel notch down settles crisply past Qt's 72px
        // default without touchpad-like flick coasting.
        {
            QWheelEvent down(localPos, globalPos, QPoint(), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                             Qt::NoScrollPhase, false);
            QCoreApplication::sendEvent(&window, &down);
            QVERIFY(down.isAccepted());
        }
        QVERIFY(!flick->property("flicking").toBool());
        waitForScrollSettle();
        const qreal afterOneDown = flick->property("contentY").toReal();
        QVERIFY2(afterOneDown >= 90.0 && afterOneDown <= 150.0,
                 qPrintable(QStringLiteral("Unexpected single-notch scroll distance: %1").arg(afterOneDown)));

        // Wayland discrete mouse wheels can report device.type == TouchPad (4)
        // and non-zero pixelDelta (e.g. ±15px) alongside angleDelta ±120 with
        // Qt::NoScrollPhase; they must still use the boosted mouse path.
        QPointingDevice waylandWheelDevice(QStringLiteral("wayland-wheel"), 42, QInputDevice::DeviceType::TouchPad,
                                           QPointingDevice::PointerType::Generic, QInputDevice::Capability::Scroll, 1,
                                           0, QStringLiteral("seat0"));
        {
            QWheelEvent waylandDown(localPos, globalPos, QPoint(0, -15), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                                    Qt::NoScrollPhase, false, Qt::MouseEventNotSynthesized, &waylandWheelDevice);
            QCoreApplication::sendEvent(&window, &waylandDown);
            QVERIFY(waylandDown.isAccepted());
        }
        QVERIFY(!flick->property("flicking").toBool());
        waitForScrollSettle();
        const qreal afterWaylandDown = flick->property("contentY").toReal() - afterOneDown;
        QVERIFY2(
            afterWaylandDown >= 90.0 && afterWaylandDown <= 150.0,
            qPrintable(QStringLiteral("Unexpected Wayland discrete wheel scroll distance: %1").arg(afterWaylandDown)));

        // Consecutive notches accumulate cleanly to 2x step without coasting.
        const qreal beforeBurst = flick->property("contentY").toReal();
        {
            QWheelEvent down1(localPos, globalPos, QPoint(), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                              Qt::NoScrollPhase, false);
            QWheelEvent down2(localPos, globalPos, QPoint(), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                              Qt::NoScrollPhase, false);
            QCoreApplication::sendEvent(&window, &down1);
            QCoreApplication::sendEvent(&window, &down2);
        }
        waitForScrollSettle();
        const qreal afterTwoMore = flick->property("contentY").toReal() - beforeBurst;
        QVERIFY2(qAbs(afterTwoMore - afterOneDown * 2.0) < 2.0,
                 qPrintable(QStringLiteral("Expected two notches (%1) to match 2x one notch (%2)")
                                .arg(afterTwoMore)
                                .arg(afterOneDown)));

        // One discrete notch up pivots cleanly back toward 0.
        const qreal beforeUp = flick->property("contentY").toReal();
        {
            QWheelEvent up(localPos, globalPos, QPoint(), QPoint(0, 120), Qt::NoButton, Qt::NoModifier,
                           Qt::NoScrollPhase, false);
            QCoreApplication::sendEvent(&window, &up);
            QVERIFY(up.isAccepted());
        }
        waitForScrollSettle();
        QVERIFY(qAbs((beforeUp - flick->property("contentY").toReal()) - afterOneDown) < 2.0);

        // Phased touchpad pixelDelta events scroll 1:1 without kinetic flick.
        const qreal beforeTouch = flick->property("contentY").toReal();
        {
            QWheelEvent touch(localPos, globalPos, QPoint(0, -40), QPoint(0, -120), Qt::NoButton, Qt::NoModifier,
                              Qt::ScrollUpdate, false);
            QCoreApplication::sendEvent(&window, &touch);
            QVERIFY2(touch.isAccepted(), "Expected Flickable to accept touchpad pixelDelta event");
        }
        QCoreApplication::processEvents();
        QVERIFY(!flick->property("flicking").toBool());
        const qreal afterTouch = flick->property("contentY").toReal();
        QVERIFY2(qAbs(afterTouch - (beforeTouch + 40.0)) < 0.5,
                 qPrintable(QStringLiteral("touch pixelDelta contentY=%1 expected=%2 (afterOneDown=%3, beforeUp=%4)")
                                .arg(afterTouch)
                                .arg(beforeTouch + 40.0)
                                .arg(afterOneDown)
                                .arg(beforeUp)));
    }
};

int main(int argc, char* argv[]) {
    try {
        if (stremio::bridge::run_crash_reporter_from_args()) {
            return 0;
        }
    } catch (const std::exception& error) {
        std::fprintf(stderr, "failed to run crash reporter: %s\n", error.what());
        return 1;
    }

    QGuiApplication app(argc, argv);
    BridgeSmokeTest test;
    return QTest::qExec(&test, argc, argv);
}

#include "test_bridge.moc"
