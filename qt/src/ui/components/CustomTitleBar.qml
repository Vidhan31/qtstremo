pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: titleBarRoot

    required property Window targetWindow
    property bool showBrand: true
    property color fillColor: "transparent"

    readonly property bool windowActive: targetWindow !== null && targetWindow.active
    readonly property bool windowMaximized: targetWindow !== null && targetWindow.visibility === Window.Maximized
    readonly property bool interactionActive: {
        if (fallbackSystemMenu.visible) {
            return true;
        }
        const win = titleBarRoot.targetWindow;
        const activeItem = win ? win.activeFocusItem : null;
        if (!activeItem) {
            return false;
        }
        for (let item = activeItem; item; item = item.parent) {
            if (item === titleBarRoot) {
                return true;
            }
        }
        return false;
    }

    function toggleMaximized(): void {
        if (titleBarRoot.targetWindow === null) {
            return;
        }
        if (titleBarRoot.windowMaximized) {
            titleBarRoot.targetWindow.showNormal();
        } else {
            titleBarRoot.targetWindow.showMaximized();
        }
    }

    function handleRightPress(mouseX: real, mouseY: real): void {
        const winPos = dragMouseArea.mapToItem(null, mouseX, mouseY);
        if (!ThemeHelper.showWindowSystemMenu(titleBarRoot.targetWindow, winPos)) {
            const localPos = dragMouseArea.mapToItem(titleBarRoot, mouseX, mouseY);
            titleBarRoot.openFallbackSystemMenu(localPos.x, localPos.y);
        }
    }

    function openFallbackSystemMenu(localX: real, localY: real): void {
        fallbackSystemMenu.x = Math.min(Math.max(Theme.spaceXs, localX), Math.max(Theme.spaceXs, titleBarRoot.width
                                                                                  - fallbackSystemMenu.width
                                                                                  - Theme.spaceXs));
        fallbackSystemMenu.y = Math.max(Theme.spaceXs, localY);
        fallbackSystemMenu.open();
    }

    implicitHeight: Theme.titleBarHeight
    color: Theme.highContrast ? Theme.railBackground : titleBarRoot.fillColor
    LayoutMirroring.enabled: ThemeHelper.systemRightToLeft
    LayoutMirroring.childrenInherit: true

    RowLayout {
        anchors.fill: parent
        spacing: 0

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            DragHandler {
                target: null
                onActiveChanged: {
                    if (active && titleBarRoot.targetWindow !== null) {
                        titleBarRoot.targetWindow.startSystemMove();
                    }
                }
            }

            TapHandler {
                onDoubleTapped: titleBarRoot.toggleMaximized()
            }

            MouseArea {
                id: dragMouseArea

                anchors.fill: parent
                acceptedButtons: Qt.RightButton
                onPressed: mouse => {
                    if (titleBarRoot.targetWindow !== null) {
                        titleBarRoot.handleRightPress(mouse.x, mouse.y);
                    }
                }
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceMd
                anchors.rightMargin: Theme.spaceMd
                spacing: Theme.spaceSm
                visible: titleBarRoot.showBrand

                Image {
                    Layout.preferredWidth: Theme.iconMd
                    Layout.preferredHeight: Theme.iconMd
                    sourceSize.width: 32
                    sourceSize.height: 32
                    fillMode: Image.PreserveAspectFit
                    source: "qrc:/qt/qml/Stremio/assets/images/stremio-logo.svg"
                    Accessible.ignored: true
                }

                Text {
                    Layout.fillWidth: true
                    text: titleBarRoot.targetWindow !== null ? titleBarRoot.targetWindow.title : qsTr("Stremio")
                    textFormat: Text.PlainText
                    color: titleBarRoot.windowActive ? Theme.textSecondary : Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                    Accessible.ignored: true
                }
            }
        }

        RowLayout {
            id: windowControls

            Layout.fillHeight: true
            spacing: 0

            AppIconButton {
                objectName: "titleBarMinimizeButton"
                Layout.fillHeight: true
                implicitWidth: Theme.titleBarButtonWidth
                buttonSize: Theme.titleBarHeight
                buttonRadius: 0
                iconName: "window-minimize"
                iconSize: Theme.iconSm
                iconColor: titleBarRoot.windowActive ? Theme.textSecondary : Theme.textMuted
                tooltipText: qsTr("Minimize")
                accessibleName: qsTr("Minimize window")
                onClicked: {
                    if (titleBarRoot.targetWindow !== null) {
                        titleBarRoot.targetWindow.showMinimized();
                    }
                }
            }

            AppIconButton {
                objectName: "titleBarMaximizeButton"
                Layout.fillHeight: true
                implicitWidth: Theme.titleBarButtonWidth
                buttonSize: Theme.titleBarHeight
                buttonRadius: 0
                iconName: titleBarRoot.windowMaximized ? "window-restore" : "window-maximize"
                iconSize: Theme.iconSm
                iconColor: titleBarRoot.windowActive ? Theme.textSecondary : Theme.textMuted
                tooltipText: titleBarRoot.windowMaximized ? qsTr("Restore") : qsTr("Maximize")
                accessibleName: titleBarRoot.windowMaximized ? qsTr("Restore window") : qsTr("Maximize window")
                onClicked: titleBarRoot.toggleMaximized()
            }

            AppIconButton {
                objectName: "titleBarCloseButton"
                Layout.fillHeight: true
                implicitWidth: Theme.titleBarButtonWidth
                buttonSize: Theme.titleBarHeight
                buttonRadius: 0
                iconName: "close"
                iconSize: Theme.iconSm
                iconColor: hovered || down ? Theme.textOnAccent : (titleBarRoot.windowActive ? Theme.textSecondary :
                                                                                               Theme.textMuted)
                hoverColor: Theme.dangerFillHover
                pressedColor: Theme.dangerFillPressed
                tooltipText: qsTr("Close")
                accessibleName: qsTr("Close window")
                onClicked: {
                    if (titleBarRoot.targetWindow !== null) {
                        titleBarRoot.targetWindow.close();
                    }
                }
            }
        }
    }

    Rectangle {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: Theme.borderWidth
        visible: Theme.highContrast
        color: Theme.borderSubtle
        Accessible.ignored: true
    }

    // Fallback window menu when the platform backend does not expose a native
    // compositor/Win32 system menu (e.g. X11).
    component SystemMenuItem: T.ItemDelegate {
        id: menuItemRoot

        Layout.fillWidth: true
        implicitHeight: Theme.touchTargetMin
        hoverEnabled: true

        background: RowButtonBackground {
            down: menuItemRoot.down
            hovered: menuItemRoot.hovered
            focused: menuItemRoot.visualFocus
        }

        contentItem: Text {
            leftPadding: Theme.spaceSm
            rightPadding: Theme.spaceSm
            text: menuItemRoot.text
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            verticalAlignment: Text.AlignVCenter
        }
    }

    T.Popup {
        id: fallbackSystemMenu

        parent: titleBarRoot
        width: Math.round(180 * Theme.uiScale)
        padding: Theme.spaceXs
        modal: true
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside

        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceXxs

            SystemMenuItem {
                text: qsTr("Minimize")
                onClicked: {
                    fallbackSystemMenu.close();
                    if (titleBarRoot.targetWindow !== null) {
                        titleBarRoot.targetWindow.showMinimized();
                    }
                }
            }

            SystemMenuItem {
                text: titleBarRoot.windowMaximized ? qsTr("Restore") : qsTr("Maximize")
                onClicked: {
                    fallbackSystemMenu.close();
                    titleBarRoot.toggleMaximized();
                }
            }

            SystemMenuItem {
                text: qsTr("Close")
                onClicked: {
                    fallbackSystemMenu.close();
                    if (titleBarRoot.targetWindow !== null) {
                        titleBarRoot.targetWindow.close();
                    }
                }
            }
        }
    }

    // Top-edge and top-corner resize handles for frameless windowed mode.
    Item {
        id: topResizeHandles

        readonly property int edgeSize: 5

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: edgeSize
        visible: titleBarRoot.targetWindow !== null && titleBarRoot.targetWindow.visibility === Window.Windowed
        z: 10

        MouseArea {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            width: topResizeHandles.edgeSize * 2
            cursorShape: Qt.SizeFDiagCursor
            onPressed: {
                if (titleBarRoot.targetWindow !== null) {
                    titleBarRoot.targetWindow.startSystemResize(Qt.TopEdge | Qt.LeftEdge);
                }
            }
        }

        MouseArea {
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            width: topResizeHandles.edgeSize * 2
            cursorShape: Qt.SizeBDiagCursor
            onPressed: {
                if (titleBarRoot.targetWindow !== null) {
                    titleBarRoot.targetWindow.startSystemResize(Qt.TopEdge | Qt.RightEdge);
                }
            }
        }

        MouseArea {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.leftMargin: topResizeHandles.edgeSize * 2
            anchors.rightMargin: topResizeHandles.edgeSize * 2
            cursorShape: Qt.SizeVerCursor
            onPressed: {
                if (titleBarRoot.targetWindow !== null) {
                    titleBarRoot.targetWindow.startSystemResize(Qt.TopEdge);
                }
            }
        }
    }
}
