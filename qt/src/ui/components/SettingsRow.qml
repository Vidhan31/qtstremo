pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

ColumnLayout {
    id: rowRoot

    property string title: ""
    property string description: ""
    property bool showDivider: true
    default property alias controlData: controlSlot.data

    Layout.fillWidth: true
    spacing: 0

    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spaceLg
        Layout.rightMargin: Theme.spaceLg
        Layout.topMargin: Theme.spaceMd
        Layout.bottomMargin: Theme.spaceMd
        spacing: Theme.spaceLg

        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            spacing: 2

            Text {
                Layout.fillWidth: true
                text: rowRoot.title
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: Font.Medium
                wrapMode: Text.WordWrap
            }

            Text {
                Layout.fillWidth: true
                visible: rowRoot.description.length > 0
                text: rowRoot.description
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.WordWrap
            }
        }

        RowLayout {
            id: controlSlot

            Layout.alignment: Qt.AlignVCenter | Qt.AlignRight
            spacing: Theme.spaceSm
        }
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spaceLg
        Layout.rightMargin: Theme.spaceLg
        visible: rowRoot.showDivider
        implicitHeight: 1
        color: Theme.borderSubtle
    }
}
