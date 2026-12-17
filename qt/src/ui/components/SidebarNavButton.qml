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
    implicitHeight: Math.max(Theme.touchTargetMin, Math.round(44 * Theme.uiScale))
    leftPadding: Theme.spaceLg
    rightPadding: Theme.spaceLg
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
                return navBtn.hovered ? Theme.settingsControlHover : Theme.settingsSidebarActive;
            }
            return navBtn.down ? Theme.overlayPressed : (navBtn.hovered ? Theme.overlayHover : "transparent");
        }
        border.color: navBtn.visualFocus ? Theme.focusRingColor : (Theme.highContrast && navBtn.isActive ? Theme.border :
                                                                                                           "transparent")

        border.width: navBtn.visualFocus ? Theme.focusRingWidth : (Theme.highContrast ? Theme.borderWidth : 0)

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
            iconSize: Theme.iconMd
            tintColor: navBtn.isActive ? Theme.textPrimary : Theme.textMuted
            Layout.alignment: Qt.AlignVCenter
        }

        Text {
            Layout.fillWidth: true
            text: navBtn.text
            color: navBtn.isActive ? Theme.textPrimary : Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            font.weight: navBtn.isActive ? Font.Medium : Font.Normal
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }
    }
}
