#include "ThemeHelper.h"

#include <QAccessibilityHints>
#include <QAccessible>
#include <QAccessibleAnnouncementEvent>
#include <QByteArray>
#include <QFont>
#include <QGuiApplication>
#include <QStyleHints>
#include <QUrlQuery>
#include <QWindow>
#include <QtMath>

#include <algorithm>

#if defined(Q_OS_WIN)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#elif defined(STREMIO_HAS_WAYLAND_WINDOW_MENU)
#include <QtGui/qguiapplication_platform.h>
#include <QtGui/qpa/qplatformwindow_p.h>
#include <QtWaylandClient/private/wayland-xdg-shell-client-protocol.h>
#endif

using namespace Qt::StringLiterals;

namespace stremio::qt {

namespace {

const QAccessibilityHints* accessibilityHints() {
    if (qGuiApp == nullptr || qGuiApp->styleHints() == nullptr) {
        return nullptr;
    }
    return qGuiApp->styleHints()->accessibility();
}

bool reducedMotionFromHints(const QAccessibilityHints* hints) {
    return hints != nullptr && hints->motionPreference() == Qt::MotionPreference::ReducedMotion;
}

bool highContrastFromHints(const QAccessibilityHints* hints) {
    return hints != nullptr && hints->contrastPreference() == Qt::ContrastPreference::HighContrast;
}

} // namespace

namespace {

double platformBaselinePointSize() {
#if defined(Q_OS_WIN)
    return 9.0;
#elif defined(Q_OS_MACOS)
    return 13.0;
#else
    return 10.0;
#endif
}

double fontScaleFromAppFont() {
    if (qGuiApp == nullptr) {
        return 1.0;
    }
    const qreal pointSize = qGuiApp->font().pointSizeF();
    if (pointSize <= 0) {
        return 1.0;
    }
    return std::clamp(pointSize / platformBaselinePointSize(), 0.85, 1.5);
}

} // namespace

ThemeHelper::ThemeHelper(QObject* parent)
    : QObject(parent) {
    m_systemFontScale = fontScaleFromAppFont();
    if (qGuiApp != nullptr) {
        // Qt 6 removed QGuiApplication::fontChanged; the platform theme
        // font arrives as QEvent::ApplicationFontChange instead.
        qGuiApp->installEventFilter(this);
    }
    const QAccessibilityHints* hints = accessibilityHints();
    m_systemReducedMotion = reducedMotionFromHints(hints);
    m_systemHighContrast = highContrastFromHints(hints);
    m_systemRightToLeft = qGuiApp != nullptr && QGuiApplication::layoutDirection() == Qt::RightToLeft;
    if (qGuiApp != nullptr) {
        connect(qGuiApp, &QGuiApplication::layoutDirectionChanged, this, [this](Qt::LayoutDirection direction) {
            const bool rightToLeft = direction == Qt::RightToLeft;
            if (rightToLeft == m_systemRightToLeft) {
                return;
            }
            m_systemRightToLeft = rightToLeft;
            emit systemRightToLeftChanged();
        });
    }
    if (hints == nullptr) {
        return;
    }
    connect(hints, &QAccessibilityHints::motionPreferenceChanged, this, [this](Qt::MotionPreference preference) {
        const bool reducedMotion = preference == Qt::MotionPreference::ReducedMotion;
        if (reducedMotion == m_systemReducedMotion) {
            return;
        }
        m_systemReducedMotion = reducedMotion;
        emit systemReducedMotionChanged();
    });
    connect(hints, &QAccessibilityHints::contrastPreferenceChanged, this, [this](Qt::ContrastPreference preference) {
        const bool highContrast = preference == Qt::ContrastPreference::HighContrast;
        if (highContrast == m_systemHighContrast) {
            return;
        }
        m_systemHighContrast = highContrast;
        emit systemHighContrastChanged();
    });
}

bool ThemeHelper::eventFilter(QObject* watched, QEvent* event) {
    if (watched == qGuiApp && event->type() == QEvent::ApplicationFontChange) {
        const double scale = fontScaleFromAppFont();
        if (scale != m_systemFontScale) {
            m_systemFontScale = scale;
            emit systemFontScaleChanged();
        }
    }
    return QObject::eventFilter(watched, event);
}

bool ThemeHelper::systemReducedMotion() const {
    return m_systemReducedMotion;
}

bool ThemeHelper::systemHighContrast() const {
    return m_systemHighContrast;
}

bool ThemeHelper::systemRightToLeft() const {
    return m_systemRightToLeft;
}

double ThemeHelper::systemFontScale() const {
    return m_systemFontScale;
}

bool ThemeHelper::announce(QObject* item, const QString& message, bool assertive) const {
    if (item == nullptr || message.trimmed().isEmpty() || !QAccessible::isActive()) {
        return false;
    }
    QAccessibleAnnouncementEvent event(item, message);
    event.setPoliteness(assertive ? QAccessible::AnnouncementPoliteness::Assertive
                                  : QAccessible::AnnouncementPoliteness::Polite);
    QAccessible::updateAccessibility(&event);
    return true;
}

QUrl ThemeHelper::iconUrl(const QString& name, const QColor& tintColor) const {
    const QString trimmed = name.trimmed();
    if (trimmed.isEmpty()) {
        return {};
    }
    const QString hex = tintColor.isValid() ? tintColor.name(QColor::HexArgb).mid(1) : QStringLiteral("ffffffff");
    return QUrl(u"image://icon/%1?color=%2"_s.arg(trimmed, hex));
}

QString encodeMediaImageUrl(const QString& rawUrl) {
    const QString trimmed = rawUrl.trimmed();
    if (trimmed.isEmpty()) {
        return {};
    }
    const QByteArray encoded =
        trimmed.toUtf8().toBase64(QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals);
    return u"image://stremio/b64/%1"_s.arg(QString::fromLatin1(encoded));
}

QUrl ThemeHelper::mediaImageUrl(const QString& rawUrl) const {
    const QString url = encodeMediaImageUrl(rawUrl);
    return url.isEmpty() ? QUrl {} : QUrl(url);
}

int ThemeHelper::avatarPresetCount() const {
    return kAvatarPresetCount;
}

int ThemeHelper::wheelScrollLines() const {
    if (qGuiApp == nullptr || qGuiApp->styleHints() == nullptr) {
        return 3;
    }
    return std::max(1, qGuiApp->styleHints()->wheelScrollLines());
}

QString ThemeHelper::avatarPresetUrl(int index) const {
    return avatarPresetImageUrl(index);
}

QString ThemeHelper::profileAvatarSource(const QString& gravatar, int avatarIndex) const {
    return profileAvatarImageSource(gravatar, avatarIndex);
}

QString avatarPresetImageUrl(int index) {
    if (index < 0 || index >= kAvatarPresetCount) {
        return {};
    }
    return u"https://www.stremio.com/images/avatars/avatar-%1.png"_s.arg(index);
}

QString profileAvatarImageSource(const QString& gravatar, int avatarIndex) {
    const QString trimmed = gravatar.trimmed();
    if (!trimmed.isEmpty()) {
        const QString preset = avatarPresetImageUrl(avatarIndex);
        if (!preset.isEmpty()) {
            // Gravatar serves the `d` URL when the address has no
            // picture, so a linked email without one still shows the
            // preset instead of failing to the letter fallback.
            QUrl url(trimmed);
            QUrlQuery query(url);
            if (!query.hasQueryItem(QStringLiteral("d"))) {
                query.addQueryItem(QStringLiteral("d"), preset);
                url.setQuery(query);
            }
            return encodeMediaImageUrl(url.toString());
        }
        return encodeMediaImageUrl(trimmed);
    }
    return encodeMediaImageUrl(avatarPresetImageUrl(avatarIndex));
}

int ThemeHelper::cappedLogicalSize(int logicalSize, qreal dpr, int maxPhysicalPixels) const {
    qreal logical = logicalSize;
    if (maxPhysicalPixels > 0) {
        logical = std::min(logical, maxPhysicalPixels / std::clamp(dpr, qreal(1.0), qreal(3.0)));
    }
    return std::max(1, qFloor(logical));
}

bool ThemeHelper::showWindowSystemMenu(QWindow* window, const QPointF& localPos) const {
    if (window == nullptr) {
        return false;
    }
#if defined(Q_OS_WIN)
    const HWND hwnd = reinterpret_cast<HWND>(window->winId());
    if (hwnd == nullptr) {
        return false;
    }
    HMENU menu = GetSystemMenu(hwnd, FALSE);
    if (menu == nullptr) {
        return false;
    }
    const bool maximized = window->visibility() == QWindow::Maximized;
    EnableMenuItem(menu, SC_RESTORE, MF_BYCOMMAND | (maximized ? MF_ENABLED : MF_GRAYED));
    EnableMenuItem(menu, SC_MOVE, MF_BYCOMMAND | (maximized ? MF_GRAYED : MF_ENABLED));
    EnableMenuItem(menu, SC_SIZE, MF_BYCOMMAND | (maximized ? MF_GRAYED : MF_ENABLED));
    EnableMenuItem(menu, SC_MINIMIZE, MF_BYCOMMAND | MF_ENABLED);
    EnableMenuItem(menu, SC_MAXIMIZE, MF_BYCOMMAND | (maximized ? MF_GRAYED : MF_ENABLED));
    const qreal dpr = window->devicePixelRatio();
    POINT screenPt {qRound(localPos.x() * dpr), qRound(localPos.y() * dpr)};
    if (!ClientToScreen(hwnd, &screenPt)) {
        return false;
    }
    const UINT cmd =
        TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, screenPt.x, screenPt.y, 0, hwnd, nullptr);
    if (cmd != 0) {
        PostMessage(hwnd, WM_SYSCOMMAND, static_cast<WPARAM>(cmd), 0);
    }
    return true;
#elif defined(STREMIO_HAS_WAYLAND_WINDOW_MENU)
    if (qGuiApp != nullptr) {
        if (auto* waylandApp = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>()) {
            if (auto* waylandWin = window->nativeInterface<QNativeInterface::Private::QWaylandWindow>()) {
                auto* toplevel = waylandWin->surfaceRole<xdg_toplevel>();
                auto* seat = waylandApp->lastInputSeat();
                const uint32_t serial = waylandApp->lastInputSerial();
                if (toplevel != nullptr && seat != nullptr && serial != 0) {
                    xdg_toplevel_show_window_menu(toplevel, seat, serial, qRound(localPos.x()), qRound(localPos.y()));
                    return true;
                }
            }
        }
    }
    return false;
#else
    Q_UNUSED(localPos)
    return false;
#endif
}

} // namespace stremio::qt
