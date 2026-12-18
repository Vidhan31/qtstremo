pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: customizationDialogRoot

    titleText: qsTr("Customize Catalogs")
    firstFocusItem: customizationPane.searchInputItem
    firstTrapItem: closeCustomizationButton
    lastTrapItem: doneCustomizationButton
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(Theme.dialogWidth2xl, parent ? parent.width - Theme.spaceXl * 2 : Theme.dialogWidth2xl)
    height: Math.min(Theme.dialogHeightXl, parent ? parent.height - Theme.spaceXl * 2 : Theme.dialogHeightXl)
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
                font.weight: Font.DemiBold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeCustomizationButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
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

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                visible: ContentSettingsController.canCustomize
                text: qsTr("Tip: Use Ctrl+Up / Ctrl+Down on a row to reorder")
                textFormat: Text.PlainText
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                elide: Text.ElideRight
            }

            Item {
                Layout.fillWidth: true
                visible: !ContentSettingsController.canCustomize
            }

            AppButton {
                id: doneCustomizationButton

                variant: "primary"
                buttonRadius: Theme.radiusPill
                text: qsTr("Done")
                onClicked: customizationDialogRoot.close()
            }
        }
    }
}
