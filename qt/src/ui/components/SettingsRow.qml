pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

ColumnLayout {
    id: rowRoot

    property string title: ""
    property string description: ""
    property bool showDivider: true
    // Explicit control to label; when null, a single slotted control
    // is wired automatically.
    property Item labelledControl: null
    default property alias controlData: controlSlot.data

    Layout.fillWidth: true
    spacing: 0

    function wireControl(): void {
        if (labelledControl !== null) {
            applyToControl(labelledControl);
            return;
        }
        if (controlSlot.data.length === 1) {
            applyToControl(controlSlot.data[0]);
        }
    }

    function applyToControl(control: Item): void {
        // Skip labelledBy when the control already carries a meaningful
        // name (e.g. a combo box's "Label: current value"): a labelled-by
        // relation can replace that name in assistive technology.
        if (control.Accessible.name.length === 0) {
            control.Accessible.labelledBy = titleText;
        }
        if (description.length > 0) {
            control.Accessible.description = description;
        }
    }

    Component.onCompleted: wireControl()
    onDescriptionChanged: wireControl()
    onLabelledControlChanged: wireControl()

    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: Theme.spaceXl
        Layout.rightMargin: Theme.spaceXl
        Layout.topMargin: Theme.spaceLg
        Layout.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceXl

        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            spacing: Theme.spaceXs

            Text {
                id: titleText

                Layout.fillWidth: true
                text: rowRoot.title
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: Font.Normal
                wrapMode: Text.WordWrap
            }

            Text {
                id: descriptionText

                Layout.fillWidth: true
                visible: rowRoot.description.length > 0
                text: rowRoot.description
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                lineHeight: Theme.lineHeightBody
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
        Layout.leftMargin: Theme.spaceXl
        Layout.rightMargin: Theme.spaceXl
        visible: rowRoot.showDivider
        implicitHeight: Theme.highContrast ? Theme.borderWidth : 1
        color: Theme.settingsRowDivider
    }
}
