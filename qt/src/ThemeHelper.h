#pragma once

#include <QColor>
#include <QEvent>
#include <QObject>
#include <QPointF>
#include <QString>
#include <QUrl>
#include <QWindow>
#include <QtQml/qqmlregistration.h>

namespace stremio::qt {

class ThemeHelper : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

    Q_PROPERTY(bool systemReducedMotion READ systemReducedMotion NOTIFY systemReducedMotionChanged FINAL)
    Q_PROPERTY(bool systemHighContrast READ systemHighContrast NOTIFY systemHighContrastChanged FINAL)
    Q_PROPERTY(bool systemRightToLeft READ systemRightToLeft NOTIFY systemRightToLeftChanged FINAL)
    Q_PROPERTY(int avatarPresetCount READ avatarPresetCount CONSTANT FINAL)
    Q_PROPERTY(int wheelScrollLines READ wheelScrollLines CONSTANT FINAL)
    // OS application-font point size relative to the bundled-font baseline
    // (12pt), clamped to [0.85, 1.5]. Lets the OS text-size setting reach
    // pixelSize-based QML typography. 1.0 when no GUI application exists.
    Q_PROPERTY(double systemFontScale READ systemFontScale NOTIFY systemFontScaleChanged FINAL)

public:
    explicit ThemeHelper(QObject* parent = nullptr);

    bool systemReducedMotion() const;
    bool systemHighContrast() const;
    bool systemRightToLeft() const;

    double systemFontScale() const;

    // AOT-safe screen-reader announcement: QML calls this instead of newer
    // attached Accessibility methods that qmlcachegen may not support yet.
    // Returns false when the announcement was not handed to an assistive
    // technology (no item, empty message, or accessibility inactive), so
    // callers can avoid marking a message as already announced.
    Q_INVOKABLE bool announce(QObject* item, const QString& message, bool assertive = false) const;

    Q_INVOKABLE QUrl iconUrl(const QString& name, const QColor& tintColor) const;
    Q_INVOKABLE QUrl mediaImageUrl(const QString& rawUrl) const;

    int avatarPresetCount() const;
    int wheelScrollLines() const;
    /// Upstream-hosted preset picture URL for `index`
    /// (0..avatarPresetCount-1), or empty when out of range.
    Q_INVOKABLE QString avatarPresetUrl(int index) const;
    /// Encoded image source for a cloud profile picture: the Gravatar
    /// URL when one is set, otherwise the preset picture for
    /// `avatarIndex`, otherwise empty (callers fall back to a letter).
    Q_INVOKABLE QString profileAvatarSource(const QString& gravatar, int avatarIndex) const;

    /// Logical `sourceSize` for an `image://` source of `logicalSize`
    /// layout pixels. Qt multiplies `sourceSize` by the device pixel
    /// ratio exactly once for scalable (including `image://`) formats
    /// before asking the provider, so QML must pass logical sizes. When
    /// `maxPhysicalPixels` > 0 the logical size is reduced so the
    /// resulting physical request (logical * clamped dpr) never exceeds
    /// the cap. Returns at least 1.
    Q_INVOKABLE int cappedLogicalSize(int logicalSize, qreal dpr, int maxPhysicalPixels = 0) const;

    /// Opens the OS native window system menu (Move, Resize, Minimize,
    /// Maximize, Close, etc.) at `localPos` inside `window` when supported
    /// by the platform (Wayland xdg_toplevel, Windows GetSystemMenu).
    /// Returns false if the platform does not support it.
    Q_INVOKABLE bool showWindowSystemMenu(QWindow* window, const QPointF& localPos) const;

signals:
    void systemReducedMotionChanged();
    void systemHighContrastChanged();
    void systemRightToLeftChanged();
    void systemFontScaleChanged();

protected:
    bool eventFilter(QObject* watched, QEvent* event) override;

private:
    bool m_systemReducedMotion = false;
    bool m_systemHighContrast = false;
    bool m_systemRightToLeft = false;
    double m_systemFontScale = 1.0;
};

QString encodeMediaImageUrl(const QString& rawUrl);

/// Number of upstream cloud-profile avatar presets (indices 0..11).
inline constexpr int kAvatarPresetCount = 12;

/// Upstream-hosted preset picture URL for `index`, or empty when the
/// index is outside 0..kAvatarPresetCount-1.
QString avatarPresetImageUrl(int index);

/// Encoded image source for a cloud profile picture: `gravatar` when
/// set, otherwise the preset for `avatarIndex`, otherwise empty.
QString profileAvatarImageSource(const QString& gravatar, int avatarIndex);

} // namespace stremio::qt
