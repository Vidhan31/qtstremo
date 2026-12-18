#include "WindowFocusFilter.h"

#include <QMetaObject>
#include <QMouseEvent>
#include <QQuickItem>
#include <QQuickWindow>
#include <QVariant>

namespace stremio::qt {

namespace {

bool isInsideFocusedControl(const QQuickItem* focusedItem, const QPointF& scenePos) {
    if (focusedItem == nullptr) {
        return false;
    }
    if (focusedItem->contains(focusedItem->mapFromScene(scenePos))) {
        return true;
    }
    for (const QQuickItem* ancestor = focusedItem->parentItem(); ancestor != nullptr;
         ancestor = ancestor->parentItem()) {
        if (ancestor->property("keepFocusOnClick").toBool()) {
            return ancestor->contains(ancestor->mapFromScene(scenePos));
        }
    }
    return false;
}

} // namespace

WindowFocusFilter::WindowFocusFilter(QQuickWindow* window)
    : QObject(window)
    , m_window(window) {
    if (m_window != nullptr) {
        m_window->installEventFilter(this);
    }
}

bool WindowFocusFilter::eventFilter(QObject* watched, QEvent* event) {
    if (watched != m_window || m_window == nullptr) {
        return QObject::eventFilter(watched, event);
    }

    if (event->type() == QEvent::MouseButtonPress) {
        const auto* mouseEvent = static_cast<const QMouseEvent*>(event);
        m_pressFocusItem = m_window->activeFocusItem();
        m_pressScenePos = mouseEvent->scenePosition();
        m_hasPress = true;
    } else if (event->type() == QEvent::MouseButtonRelease && m_hasPress) {
        m_hasPress = false;
        const auto* mouseEvent = static_cast<const QMouseEvent*>(event);
        const QPointer<QQuickItem> pressFocus = m_pressFocusItem;
        const QPointF pressScenePos = m_pressScenePos;
        const QPointF releaseScenePos = mouseEvent->scenePosition();
        m_pressFocusItem.clear();

        if (pressFocus != nullptr && pressFocus != m_window->contentItem()) {
            // Defer until QQuickWindow finishes delivering the release so
            // clicked controls, popups, and focus-restoring buttons run first.
            QMetaObject::invokeMethod(
                this,
                [this, pressFocus, pressScenePos, releaseScenePos]() {
                    if (m_window == nullptr || pressFocus == nullptr) {
                        return;
                    }
                    QQuickItem* currentFocus = m_window->activeFocusItem();
                    if (currentFocus != pressFocus || currentFocus == m_window->contentItem() ||
                        currentFocus->inherits("QQuickPopupItem")) {
                        return;
                    }
                    if (isInsideFocusedControl(currentFocus, pressScenePos) ||
                        isInsideFocusedControl(currentFocus, releaseScenePos)) {
                        return;
                    }
                    currentFocus->setFocus(false);
                },
                Qt::QueuedConnection);
        }
    }

    return QObject::eventFilter(watched, event);
}

} // namespace stremio::qt
