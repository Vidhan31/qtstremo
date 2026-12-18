pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

ColumnLayout {
    id: cardRoot

    property string title: ""
    property string subtitle: ""
    property string badgeText: ""
    default property alias cardContent: innerColumn.data

    spacing: Theme.spaceMd

    Accessible.role: Accessible.Grouping
    Accessible.name: title

    RowLayout {
        Layout.fillWidth: true
        visible: cardRoot.title.length > 0 || cardRoot.badgeText.length > 0
        spacing: Theme.spaceSm

        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceXxs

            Text {
                visible: cardRoot.title.length > 0
                text: cardRoot.title
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: Font.Medium
                Accessible.role: Accessible.Heading
            }

            Text {
                Layout.fillWidth: true
                visible: cardRoot.subtitle.length > 0
                text: cardRoot.subtitle
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                lineHeight: Theme.lineHeightBody
                wrapMode: Text.WordWrap
            }
        }

        AppBadge {
            visible: cardRoot.badgeText.length > 0
            text: cardRoot.badgeText
        }
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: innerColumn.implicitHeight
        radius: Theme.radiusLg
        color: Theme.settingsCardBackground
        border.color: Theme.settingsCardBorder
        border.width: Theme.highContrast ? Theme.borderWidth : 1

        ColumnLayout {
            id: innerColumn

            anchors.left: parent.left
            anchors.right: parent.right
            spacing: 0
        }
    }
}
