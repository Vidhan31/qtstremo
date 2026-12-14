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

    spacing: Theme.spaceSm

    Accessible.role: Accessible.Grouping
    Accessible.name: title

    RowLayout {
        Layout.fillWidth: true
        visible: cardRoot.title.length > 0 || cardRoot.badgeText.length > 0
        spacing: Theme.spaceSm

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2

            Text {
                visible: cardRoot.title.length > 0
                text: cardRoot.title
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: Font.DemiBold
                Accessible.role: Accessible.Heading
            }

            Text {
                Layout.fillWidth: true
                visible: cardRoot.subtitle.length > 0
                text: cardRoot.subtitle
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.WordWrap
            }
        }

        Rectangle {
            visible: cardRoot.badgeText.length > 0
            radius: Theme.radiusPill
            color: Theme.overlay
            border.color: Theme.borderSubtle
            border.width: Theme.borderWidth
            implicitWidth: badgeLabel.implicitWidth + Theme.spaceMd * 2
            implicitHeight: 24

            Text {
                id: badgeLabel

                anchors.centerIn: parent
                text: cardRoot.badgeText
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                font.weight: Font.Medium
            }
        }
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: innerColumn.implicitHeight
        radius: Theme.radiusLg
        color: Theme.surface
        border.color: Theme.borderSubtle
        border.width: Theme.borderWidth

        ColumnLayout {
            id: innerColumn

            anchors.left: parent.left
            anchors.right: parent.right
            spacing: 0
        }
    }
}
