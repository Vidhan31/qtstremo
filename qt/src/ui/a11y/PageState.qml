pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

// One loading/empty/error block for every page: icon, title,
// description and an optional action button, with screen-reader
// semantics and a single announcement when it becomes visible.
// Errors use the AlertMessage role and assertive politeness;
// informational states are static text spoken politely.
Item {
    id: pageStateRoot

    required property string title
    property string description: ""
    property string iconName: ""
    property string severity: "info" // "info" | "error"
    property string actionLabel: ""
    property bool announceOnShow: true

    signal actionTriggered

    readonly property bool isError: severity === "error"

    implicitWidth: stateColumn.implicitWidth
    implicitHeight: stateColumn.implicitHeight

    Accessible.role: isError ? Accessible.AlertMessage : Accessible.StaticText
    Accessible.name: title
    Accessible.description: description

    function announceState(): void {
        if (visible && announceOnShow) {
            const message = description.length > 0 ? qsTr("%1: %2").arg(title).arg(description) : title;
            A11y.say(pageStateRoot, message, isError);
        }
    }

    onVisibleChanged: announceState()
    onTitleChanged: announceState()
    onDescriptionChanged: announceState()

    ColumnLayout {
        id: stateColumn

        anchors.centerIn: parent
        // Respect a width constrained by the caller (e.g. the Calendar
        // drawer); unconstrained, this is just the implicit width.
        width: pageStateRoot.width > 0 ? Math.min(implicitWidth, pageStateRoot.width) : implicitWidth
        spacing: Theme.spaceMd

        AppIcon {
            visible: pageStateRoot.iconName.length > 0
            iconName: pageStateRoot.iconName
            iconSize: Theme.icon4xl
            tintColor: Theme.textMuted
            Layout.alignment: Qt.AlignHCenter
            Accessible.ignored: true
        }

        Text {
            text: pageStateRoot.title
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH2
            font.weight: Font.DemiBold
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            Layout.alignment: Qt.AlignHCenter
            Layout.fillWidth: true
            Layout.maximumWidth: Math.round(560 * Theme.uiScale)
            Accessible.ignored: true
        }

        Text {
            visible: pageStateRoot.description.length > 0
            text: pageStateRoot.description
            textFormat: Text.PlainText
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            wrapMode: Text.WordWrap
            horizontalAlignment: Text.AlignHCenter
            Layout.alignment: Qt.AlignHCenter
            Layout.fillWidth: true
            Layout.maximumWidth: Math.round(560 * Theme.uiScale)
            Accessible.ignored: true
        }

        AppButton {
            visible: pageStateRoot.actionLabel.length > 0
            text: pageStateRoot.actionLabel
            Layout.alignment: Qt.AlignHCenter
            onClicked: pageStateRoot.actionTriggered()
        }
    }
}
