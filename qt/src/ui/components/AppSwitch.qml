pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Switch {
    id: appSwitchRoot

    property string accessibleDescription: ""

    implicitWidth: Math.max(implicitIndicatorWidth, implicitIndicatorWidth + (text.length > 0 ? spacing + implicitContentWidth :
                                                                                                0))
    implicitHeight: Math.max(36, implicitIndicatorHeight, implicitContentHeight)
    spacing: Theme.spaceSm
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.description: accessibleDescription
    Accessible.checkable: true
    Accessible.checked: checked

    indicator: Rectangle {
        id: track

        implicitWidth: Math.round(44 * Theme.uiScale)
        implicitHeight: Math.max(24, Math.round(24 * Theme.uiScale))
        x: appSwitchRoot.text.length > 0 ? 0 : (appSwitchRoot.width - width) / 2
        y: (appSwitchRoot.height - height) / 2
        radius: implicitHeight / 2
        color: {
            if (!appSwitchRoot.enabled) {
                return Theme.surface;
            }
            if (appSwitchRoot.checked) {
                return appSwitchRoot.hovered ? "#1d8a52" : Theme.successFill;
            }
            return appSwitchRoot.hovered ? Theme.controlHover : Theme.controlBackground;
        }
        border.color: appSwitchRoot.visualFocus ? Theme.focusRingColor : (appSwitchRoot.checked ? "transparent" :
                                                                                                  Theme.borderStrong)

        border.width: appSwitchRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

        Behavior on color {
            enabled: !Theme.reducedMotion
            ColorAnimation {
                duration: Theme.animFast
            }
        }

        Rectangle {
            id: thumb

            width: 18
            height: 18
            radius: 9
            y: (parent.height - height) / 2
            x: appSwitchRoot.checked ? parent.width - width - 3 : 3
            color: appSwitchRoot.enabled ? Theme.textPrimary : Theme.textMuted

            Behavior on x {
                enabled: !Theme.reducedMotion
                NumberAnimation {
                    duration: Theme.animFast
                    easing.type: Easing.OutCubic
                }
            }
        }
    }

    contentItem: Text {
        visible: appSwitchRoot.text.length > 0
        leftPadding: appSwitchRoot.indicator.width + appSwitchRoot.spacing
        text: appSwitchRoot.text
        color: appSwitchRoot.enabled ? Theme.textPrimary : Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontBody
        verticalAlignment: Text.AlignVCenter
        wrapMode: Text.WordWrap
    }
}
