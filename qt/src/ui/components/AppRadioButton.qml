pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

// Radio counterpart to AppCheckBox: circular indicator with a filled
// dot when checked, focus ring on the indicator, optional text label.
T.RadioButton {
    id: appRadioButtonRoot

    property string accessibleDescription: ""

    focusPolicy: Qt.StrongFocus
    spacing: Theme.spaceSm
    leftPadding: implicitIndicatorWidth + spacing
    Accessible.role: Accessible.RadioButton
    Accessible.name: text
    Accessible.description: accessibleDescription
    Accessible.checkable: true
    Accessible.checked: checked

    implicitHeight: Math.max(Theme.touchTargetMin, implicitIndicatorHeight, implicitContentHeight)
    implicitWidth: implicitIndicatorWidth + (text.length > 0 ? spacing + implicitContentWidth : 0)

    indicator: Rectangle {
        implicitWidth: Math.max(18, Math.round(20 * Theme.uiScale))
        implicitHeight: Math.max(18, Math.round(20 * Theme.uiScale))
        y: appRadioButtonRoot.height / 2 - height / 2
        radius: implicitHeight / 2
        color: !appRadioButtonRoot.enabled ? Theme.surface : (appRadioButtonRoot.hovered ? Theme.controlHover :
                                                                                           "transparent")

        border.color: appRadioButtonRoot.visualFocus ? Theme.focusRingColor : (appRadioButtonRoot.checked
                                                                               ? Theme.accent : Theme.borderStrong)
        border.width: appRadioButtonRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

        Rectangle {
            anchors.centerIn: parent
            visible: appRadioButtonRoot.checked
            width: Math.max(6, Math.round(8 * Theme.uiScale))
            height: width
            radius: width / 2
            color: Theme.accent
            Accessible.ignored: true
        }
    }

    contentItem: Text {
        visible: appRadioButtonRoot.text.length > 0
        text: appRadioButtonRoot.text
        color: appRadioButtonRoot.enabled ? Theme.textSecondary : Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        verticalAlignment: Text.AlignVCenter
        wrapMode: Text.WordWrap
    }
}
