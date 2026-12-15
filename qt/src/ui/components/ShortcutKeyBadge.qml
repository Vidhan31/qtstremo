pragma ComponentBehavior: Bound

import QtQuick
import Stremio

Rectangle {
    id: keyBadgeRoot

    required property string keyText

    radius: Theme.radiusSm
    color: Theme.controlBackground
    border.color: Theme.border
    border.width: Theme.borderWidth
    implicitWidth: keyLabel.implicitWidth + Theme.spaceMd * 2
    implicitHeight: Math.max(Math.round(28 * Theme.uiScale), keyLabel.implicitHeight + Theme.spaceSm)

    Text {
        id: keyLabel

        anchors.centerIn: parent
        text: keyBadgeRoot.keyText
        color: Theme.textPrimary
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        font.weight: Font.Medium
    }
}
