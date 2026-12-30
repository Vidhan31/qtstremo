pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Button {
    id: navRailButtonRoot

    required property int tabIndex
    required property string activeIcon
    required property string inactiveIcon
    required property string label

    readonly property bool isCurrent: NavigationState.activeTab === tabIndex

    implicitWidth: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
    implicitHeight: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.PageTab
    Accessible.name: label
    Accessible.selectable: true
    Accessible.selected: isCurrent
    Accessible.onPressAction: navRailButtonRoot.click()
    onClicked: NavigationState.selectTab(tabIndex)

    background: Rectangle {
        radius: Theme.radiusMd
        color: navRailButtonRoot.down ? Theme.overlayPressed : (navRailButtonRoot.hovered ? Theme.overlayHover :
                                                                                            "transparent")
        border.color: navRailButtonRoot.visualFocus ? Theme.focusRingColor : "transparent"
        border.width: navRailButtonRoot.visualFocus ? Theme.focusRingWidth : 0
    }

    contentItem: Item {
        AppIcon {
            anchors.centerIn: parent
            iconName: navRailButtonRoot.isCurrent ? navRailButtonRoot.activeIcon : navRailButtonRoot.inactiveIcon
            iconSize: Theme.icon3xl
            tintColor: navRailButtonRoot.isCurrent ? Theme.accentHover : (navRailButtonRoot.hovered ? Theme.textPrimary :
                                                                                                      Theme.textMuted)
        }
    }
}
