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
    property int badgeCount: 0

    readonly property bool isCurrent: NavigationState.activeTab === tabIndex

    implicitWidth: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
    implicitHeight: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.PageTab
    Accessible.name: badgeCount > 0 ? qsTr("%1 (%2 active)").arg(label).arg(badgeCount) : label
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

        Rectangle {
            visible: navRailButtonRoot.badgeCount > 0
            anchors.top: parent.top
            anchors.right: parent.right
            anchors.topMargin: Math.round(6 * Theme.uiScale)
            anchors.rightMargin: Math.round(6 * Theme.uiScale)
            height: Math.round(18 * Theme.uiScale)
            width: Math.max(height, badgeText.implicitWidth + Math.round(8 * Theme.uiScale))
            radius: height / 2
            color: Theme.accent
            Accessible.ignored: true

            Text {
                id: badgeText

                anchors.centerIn: parent
                text: navRailButtonRoot.badgeCount > 99 ? qsTr("99+") : qsTr("%1").arg(navRailButtonRoot.badgeCount)
                color: Theme.textOnAccent
                font.family: Theme.fontFamily
                font.pixelSize: Math.max(10, Math.round(10 * Theme.uiScale))
                font.weight: Font.Bold
                Accessible.ignored: true
            }
        }
    }
}
