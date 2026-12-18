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
    if (window != nullptr) {
        window->installEventFilter(this);
    }
}

bool WindowFocusFilter::eventFilter(QObject* watched, QEvent* event) {
    const QEvent::Type type = event->type();
    if (type != QEvent::MouseButtonPress && type != QEvent::MouseButtonRelease) {
        return QObject::eventFilter(watched, event);
    }

    auto* window = qobject_cast<QQuickWindow*>(m_window.data());
    if (watched != window || window == nullptr) {
        return QObject::eventFilter(watched, event);
    }

    if (type == QEvent::MouseButtonPress) {
        const auto* mouseEvent = static_cast<const QMouseEvent*>(event);
        m_pressFocusItem = window->activeFocusItem();
        m_pressScenePos = mouseEvent->scenePosition();
        m_hasPress = true;
    } else if (type == QEvent::MouseButtonRelease && m_hasPress) {
        m_hasPress = false;
        const auto* mouseEvent = static_cast<const QMouseEvent*>(event);
        const QPointer<QQuickItem> pressFocus = m_pressFocusItem;
        const QPointF pressScenePos = m_pressScenePos;
        const QPointF releaseScenePos = mouseEvent->scenePosition();
        m_pressFocusItem.clear();

        if (pressFocus != nullptr && pressFocus != window->contentItem()) {
            // Defer until QQuickWindow finishes delivering the release so
            // clicked controls, popups, and focus-restoring buttons run first.
            QMetaObject::invokeMethod(
                this,
                [this, pressFocus, pressScenePos, releaseScenePos]() {
                    auto* quickWindow = qobject_cast<QQuickWindow*>(m_window.data());
                    if (quickWindow == nullptr || pressFocus == nullptr) {
                        return;
                    }
                    QQuickItem* currentFocus = quickWindow->activeFocusItem();
                    if (currentFocus != pressFocus || currentFocus == quickWindow->contentItem() ||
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
