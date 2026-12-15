pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

// Small pill/soft badge with an optional status dot. Height comes from
// Theme.badgeHeight so badges scale with the interface instead of
// clipping micro text at large scales. Set Accessible.ignored at call
// sites where the surrounding control already announces the same text.
Rectangle {
    id: appBadgeRoot

    property string text: ""
    property color fillColor: Theme.overlay
    property color labelColor: Theme.textSecondary
    property color borderColor: Theme.borderSubtle
    property color dotColor: "transparent"
    property int badgeRadius: Theme.radiusPill
    property int horizontalPadding: Theme.spaceMd
    property int verticalPadding: 0
    property int labelWeight: Font.Medium

    radius: badgeRadius
    color: fillColor
    border.color: borderColor
    border.width: Theme.borderWidth
    implicitWidth: badgeRow.implicitWidth + horizontalPadding * 2
    implicitHeight: Math.max(Theme.badgeHeight, badgeRow.implicitHeight + verticalPadding * 2)
    Accessible.role: Accessible.StaticText
    Accessible.name: text

    RowLayout {
        id: badgeRow

        anchors.centerIn: parent
        spacing: Theme.spaceXs

        Rectangle {
            visible: appBadgeRoot.dotColor.a > 0
            implicitWidth: 7
            implicitHeight: 7
            radius: width / 2
            color: appBadgeRoot.dotColor
            Accessible.ignored: true
        }

        Text {
            text: appBadgeRoot.text
            textFormat: Text.PlainText
            color: appBadgeRoot.labelColor
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMicro
            font.weight: appBadgeRoot.labelWeight
            Accessible.ignored: true
        }
    }
}
