pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: customizationDialogRoot

    titleText: qsTr("Customize Catalogs")
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(760, parent ? parent.width - Theme.spaceXl * 2 : 760)
    height: Math.min(680, parent ? parent.height - Theme.spaceXl * 2 : 680)
    padding: Theme.spaceXl

    Component.onCompleted: {
        if (ContentSettingsController.dialogOpen) {
            customizationDialogRoot.open();
        }
    }

    Connections {
        target: customizationDialogRoot

        function onOpened(): void {
            customizationPane.focusSearchField();
        }

        function onClosed(): void {
            if (ContentSettingsController.dialogOpen) {
                ContentSettingsController.close();
            }
            ContentSettingsController.clearTargetProfile();
        }
    }

    Connections {
        target: ContentSettingsController

        function onDialogOpenChanged(): void {
            if (ContentSettingsController.dialogOpen && !customizationDialogRoot.opened) {
                customizationDialogRoot.open();
            } else if (!ContentSettingsController.dialogOpen && customizationDialogRoot.opened) {
                customizationDialogRoot.close();
            }
        }
    }

    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.borderStrong
        border.width: Theme.borderWidth
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: customizationDialogRoot.titleText
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: qsTr("Customize Catalogs")
                textFormat: Text.PlainText
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.Bold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeCustomizationButton

                iconName: "close"
                iconSize: 16
                buttonSize: 32
                tooltipText: qsTr("Close")
                onClicked: customizationDialogRoot.close()
            }
        }

        Text {
            visible: ContentSettingsController.targetProfileId.length > 0
            Layout.fillWidth: true
            text: qsTr("Customizing %1").arg(ContentSettingsController.targetProfileName)
            textFormat: Text.PlainText
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
        }

        CatalogCustomizationPane {
            id: customizationPane

            Layout.fillWidth: true
            Layout.fillHeight: true
        }
    }
}
