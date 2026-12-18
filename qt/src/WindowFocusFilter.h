#pragma once

#include <QEvent>
#include <QObject>
#include <QPointF>
#include <QPointer>

class QQuickItem;
class QQuickWindow;

namespace stremio::qt {

/// Clears `activeFocus` from the currently focused item when the user clicks on
/// empty space in the window, so focus rings and text-input borders disappear
/// instead of lingering until another interactive control is clicked.
class WindowFocusFilter final : public QObject {
    Q_OBJECT

public:
    explicit WindowFocusFilter(QQuickWindow* window);

protected:
    bool eventFilter(QObject* watched, QEvent* event) override;

private:
    QPointer<QQuickWindow> m_window;
    QPointer<QQuickItem> m_pressFocusItem;
    QPointF m_pressScenePos;
    bool m_hasPress = false;
};

} // namespace stremio::qt
