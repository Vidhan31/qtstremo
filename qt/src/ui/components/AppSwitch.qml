pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Switch {
    id: appSwitchRoot

    property string accessibleDescription: ""

    implicitWidth: Math.max(implicitIndicatorWidth, implicitIndicatorWidth + (text.length > 0 ? spacing + implicitContentWidth :
                                                                                                0))
    implicitHeight: Math.max(Theme.touchTargetMin, implicitIndicatorHeight, implicitContentHeight)
    spacing: Theme.spaceSm
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.description: accessibleDescription
    Accessible.checkable: true
    Accessible.checked: checked

    indicator: Rectangle {
        id: track

        implicitWidth: Math.round(42 * Theme.uiScale)
        implicitHeight: Math.max(23, Math.round(23 * Theme.uiScale))
        x: appSwitchRoot.text.length > 0 ? 0 : (appSwitchRoot.width - width) / 2
        y: (appSwitchRoot.height - height) / 2
        radius: implicitHeight / 2
        color: {
            if (!appSwitchRoot.enabled) {
                return Theme.surface;
            }
            if (appSwitchRoot.checked) {
                return appSwitchRoot.hovered ? Theme.successFillHover : Theme.successFill;
            }
            return appSwitchRoot.hovered ? Theme.settingsControlHover : Theme.settingsControlBackground;
        }
        border.color: appSwitchRoot.visualFocus ? Theme.focusRingColor : (Theme.highContrast && !appSwitchRoot.checked
                                                                          ? Theme.borderStrong : "transparent")

        border.width: appSwitchRoot.visualFocus ? Theme.focusRingWidth : (Theme.highContrast ? Theme.borderWidth : 0)

        Behavior on color {
            enabled: !Theme.reducedMotion
            ColorAnimation {
                duration: Theme.animFast
            }
        }

        Rectangle {
            id: thumb

            readonly property int thumbMargin: Math.max(2, Math.round(3 * Theme.uiScale))

            width: Math.max(15, Math.round(17 * Theme.uiScale))
            height: width
            radius: width / 2
            y: (parent.height - height) / 2
            // Manual x does not follow LayoutMirroring; flip travel in RTL.
            x: appSwitchRoot.checked ? (ThemeHelper.systemRightToLeft ? thumbMargin : parent.width - width - thumbMargin) :
                                       (ThemeHelper.systemRightToLeft ? parent.width - width - thumbMargin :
                                                                        thumbMargin)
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
