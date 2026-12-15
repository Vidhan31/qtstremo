pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.Button {
    id: navBtn

    required property int sectionIndex
    required property string iconName
    // The settings page's active section, bound by the usage site so
    // the active state stays reactive without reaching into page ids.
    required property int pageActiveSection

    readonly property bool isActive: navBtn.pageActiveSection === navBtn.sectionIndex

    signal activated(int sectionIndex)

    Layout.fillWidth: true
    implicitHeight: Math.max(Theme.touchTargetMin, Math.round(42 * Theme.uiScale))
    leftPadding: Theme.spaceMd
    rightPadding: Theme.spaceMd
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.PageTab
    Accessible.name: text
    Accessible.selectable: true
    Accessible.selected: isActive
    onClicked: navBtn.activated(navBtn.sectionIndex)

    background: Rectangle {
        radius: Theme.radiusPill
        color: {
            if (navBtn.isActive) {
                return navBtn.hovered ? Theme.surfaceHover : Theme.surface;
            }
            return navBtn.down ? Theme.overlayPressed : (navBtn.hovered ? Theme.overlayHover : "transparent");
        }
        border.color: navBtn.visualFocus ? Theme.focusRingColor : (navBtn.isActive ? Theme.border : "transparent")
        border.width: navBtn.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

        Behavior on color {
            enabled: !Theme.reducedMotion
            ColorAnimation {
                duration: Theme.animFast
            }
        }
    }

    contentItem: RowLayout {
        spacing: Theme.spaceMd

        AppIcon {
            iconName: navBtn.iconName
            iconSize: Theme.iconLg
            tintColor: navBtn.isActive ? Theme.textPrimary : Theme.textSecondary
            Layout.alignment: Qt.AlignVCenter
        }

        Text {
            Layout.fillWidth: true
            text: navBtn.text
            color: navBtn.isActive ? Theme.textPrimary : Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            font.weight: navBtn.isActive ? Font.DemiBold : Font.Medium
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }
    }
}
