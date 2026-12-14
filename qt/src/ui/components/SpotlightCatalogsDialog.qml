pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: spotlightDialogRoot

    property bool pendingSelectionAnnouncement: false
    property int selectedCountBeforeToggle: -1

    titleText: qsTr("Spotlight Catalogs")
    firstFocusItem: doneButton
    firstTrapItem: closeSpotlightButton
    lastTrapItem: doneButton
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(720, parent ? parent.width - Theme.spaceXl * 2 : 720)
    height: Math.min(640, parent ? parent.height - Theme.spaceXl * 2 : 640)
    padding: Theme.spaceXl

    Connections {
        target: spotlightDialogRoot

        function onOpened(): void {
            SettingsController.loadBoardCatalogs(true);
        }

        function onClosed(): void {
            spotlightDialogRoot.pendingSelectionAnnouncement = false;
            SettingsController.loadBoardCatalogs(false);
        }
    }

    Connections {
        target: SettingsController

        function onBoardCatalogsChanged(): void {
            if (spotlightDialogRoot.pendingSelectionAnnouncement && SettingsController.boardSpotlightSelectedCount
                    !== spotlightDialogRoot.selectedCountBeforeToggle) {
                spotlightDialogRoot.pendingSelectionAnnouncement = false;
                A11y.say(spotlightDialogRoot.contentItem, qsTr("%1 of %2 catalogs selected").arg(
                             SettingsController.boardSpotlightSelectedCount).arg(
                             SettingsController.boardSpotlightMaxCatalogs), false);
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
        Accessible.name: spotlightDialogRoot.titleText
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                Text {
                    text: qsTr("Spotlight Catalogs")
                    textFormat: Text.PlainText
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontH2
                    font.weight: Font.Bold
                    Accessible.ignored: true
                }

                Text {
                    Layout.fillWidth: true
                    text: qsTr(
                              "Select up to %1 catalogs to feature in the Board spotlight. At least one must stay selected; use Reset to default to restore the defaults.").arg(
                              SettingsController.boardSpotlightMaxCatalogs)
                    textFormat: Text.PlainText
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    wrapMode: Text.WordWrap
                }
            }

            AppIconButton {
                id: closeSpotlightButton

                iconName: "close"
                iconSize: 16
                buttonSize: 32
                tooltipText: qsTr("Close")
                onClicked: spotlightDialogRoot.close()
            }
        }

        // Combined spotlight preview banner
        Rectangle {
            visible: SettingsController.boardSpotlightPreviewBackgroundSource.length > 0
            Layout.fillWidth: true
            Layout.preferredHeight: 132
            radius: Theme.radiusMd
            color: Theme.surface
            border.color: Theme.border
            border.width: Theme.borderWidth
            clip: true

            Image {
                anchors.fill: parent
                source: SettingsController.boardSpotlightPreviewBackgroundSource
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                cache: true
                sourceSize.width: ThemeHelper.cappedLogicalSize(720, Screen.devicePixelRatio, 1440)
                sourceSize.height: ThemeHelper.cappedLogicalSize(264, Screen.devicePixelRatio, 528)
                Accessible.ignored: true
            }

            Rectangle {
                anchors.fill: parent
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop {
                        position: 0.0
                        color: "#e6121020"
                    }
                    GradientStop {
                        position: 0.6
                        color: "#a6121020"
                    }
                    GradientStop {
                        position: 1.0
                        color: "#4d121020"
                    }
                }
            }

            RowLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceLg

                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    spacing: Theme.spaceXs

                    Image {
                        id: previewLogoImage

                        visible: SettingsController.boardSpotlightPreviewLogoSource.length > 0 && status === Image.Ready
                        Layout.maximumWidth: 220
                        Layout.preferredHeight: 42
                        source: SettingsController.boardSpotlightPreviewLogoSource
                        fillMode: Image.PreserveAspectFit
                        horizontalAlignment: Image.AlignLeft
                        asynchronous: true
                        cache: true
                        sourceSize.width: ThemeHelper.cappedLogicalSize(220, Screen.devicePixelRatio, 440)
                        sourceSize.height: ThemeHelper.cappedLogicalSize(42, Screen.devicePixelRatio, 84)
                        Accessible.ignored: true
                    }

                    Text {
                        // Show the title whenever the logo has not
                        // successfully loaded (absent, loading, or failed);
                        // hide it only once the logo itself is displayed.
                        visible: !previewLogoImage.visible
                        Layout.fillWidth: true
                        text: SettingsController.boardSpotlightPreviewName
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH2
                        font.weight: Font.Bold
                        elide: Text.ElideRight
                    }

                    Text {
                        text: qsTr("%1 featured items • %2 / %3 catalogs").arg(
                                  SettingsController.boardSpotlightPreviewCount).arg(
                                  SettingsController.boardSpotlightSelectedCount).arg(
                                  SettingsController.boardSpotlightMaxCatalogs)
                        textFormat: Text.PlainText
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                    }
                }
            }
        }

        ColumnLayout {
            visible: SettingsController.boardCatalogsModel.count === 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.spaceMd

            Item {
                Layout.fillHeight: true
            }

            AppIcon {
                Layout.alignment: Qt.AlignHCenter
                iconName: "addons-outline"
                iconSize: 36
                tintColor: Theme.textMuted
            }

            Text {
                Layout.alignment: Qt.AlignHCenter
                text: qsTr("No Board catalogs available")
                textFormat: Text.PlainText
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
            }

            Item {
                Layout.fillHeight: true
            }
        }

        ListView {
            id: catalogsList

            visible: SettingsController.boardCatalogsModel.count > 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.spaceSm
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: SettingsController.boardCatalogsModel
            Accessible.name: qsTr("Spotlight catalogs")

            T.ScrollBar.vertical: AppScrollBar {}

            delegate: T.AbstractButton {
                id: catalogRow

                required property int index
                required property string catalogId
                required property string name
                required property string catalogType
                required property string addonName
                required property string addonBase
                required property string title
                required property bool selected
                required property int selectedIndex
                required property bool isDefault
                required property bool loading
                required property string errorMessage
                required property string previewBackgroundSource
                required property int previewCount

                readonly property bool atLimit: !catalogRow.selected && SettingsController.boardSpotlightSelectedCount
                                                >= SettingsController.boardSpotlightMaxCatalogs
                // The last selected catalog cannot be toggled off; Reset
                // to default is the explicit way to restore defaults.
                readonly property bool lastSelected: catalogRow.selected
                                                     && SettingsController.boardSpotlightSelectedCount <= 1
                readonly property string displayTitle: catalogRow.title.length > 0 ? catalogRow.title : catalogRow.name
                readonly property string rowAccessibleDescription: {
                    var text = catalogRow.addonName;
                    if (catalogRow.catalogType.length > 0) {
                        text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(catalogRow.catalogType) :
                                                 catalogRow.catalogType;
                    }
                    if (catalogRow.isDefault) {
                        text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(qsTr("Default")) : qsTr("Default");
                    }
                    if (catalogRow.errorMessage.length > 0) {
                        const failedText = qsTr("Failed to load");
                        text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(failedText) : failedText;
                    } else if (catalogRow.previewCount > 0) {
                        const itemsText = qsTr("%1 items").arg(catalogRow.previewCount);
                        text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(itemsText) : itemsText;
                    }
                    if (catalogRow.atLimit) {
                        const limitText = qsTr("Maximum catalogs selected");
                        text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(limitText) : limitText;
                    }
                    if (catalogRow.lastSelected) {
                        const lastText = qsTr("At least one catalog must stay selected");
                        text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(lastText) : lastText;
                    }
                    return text;
                }

                width: ListView.view.width
                implicitHeight: 68
                enabled: !catalogRow.atLimit && !catalogRow.lastSelected
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.CheckBox
                Accessible.checkable: true
                Accessible.name: catalogRow.displayTitle
                Accessible.description: catalogRow.rowAccessibleDescription
                Accessible.checked: catalogRow.selected
                onClicked: {
                    spotlightDialogRoot.selectedCountBeforeToggle = SettingsController.boardSpotlightSelectedCount;
                    spotlightDialogRoot.pendingSelectionAnnouncement = true;
                    SettingsController.toggleBoardSpotlightCatalog(catalogRow.addonBase, catalogRow.catalogType,
                                                                   catalogRow.catalogId);
                }

                background: Rectangle {
                    radius: Theme.radiusMd
                    color: catalogRow.selected ? Theme.accentSoft : (catalogRow.hovered ? Theme.surfaceHover :
                                                                                          Theme.surface)

                    border.color: catalogRow.visualFocus ? Theme.focusRingColor : (catalogRow.selected ? Theme.accent :
                                                                                                         Theme.borderSubtle)
                    border.width: catalogRow.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                }

                contentItem: RowLayout {
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    spacing: Theme.spaceMd
                    opacity: catalogRow.atLimit || catalogRow.lastSelected ? 0.5 : 1.0

                    // Preview thumbnail
                    Rectangle {
                        Layout.preferredWidth: 84
                        Layout.preferredHeight: 46
                        radius: Theme.radiusSm
                        color: Theme.controlBackground
                        clip: true

                        Image {
                            anchors.fill: parent
                            visible: catalogRow.previewBackgroundSource.length > 0
                            source: catalogRow.previewBackgroundSource
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            cache: true
                            sourceSize.width: ThemeHelper.cappedLogicalSize(168, Screen.devicePixelRatio, 336)
                            sourceSize.height: ThemeHelper.cappedLogicalSize(92, Screen.devicePixelRatio, 184)
                            Accessible.ignored: true
                        }

                        AppBusyIndicator {
                            anchors.centerIn: parent
                            visible: catalogRow.loading && catalogRow.previewBackgroundSource.length === 0
                            implicitWidth: 20
                            implicitHeight: 20
                        }

                        AppIcon {
                            anchors.centerIn: parent
                            visible: !catalogRow.loading && catalogRow.previewBackgroundSource.length === 0
                            iconName: "discover-outline"
                            iconSize: 20
                            tintColor: Theme.textMuted
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceSm

                            Text {
                                Layout.fillWidth: true
                                text: catalogRow.displayTitle
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Rectangle {
                                visible: catalogRow.isDefault
                                radius: Theme.radiusSm
                                color: Theme.controlBackground
                                border.color: Theme.border
                                border.width: Theme.borderWidth
                                implicitWidth: defaultLabel.implicitWidth + Theme.spaceSm * 2
                                implicitHeight: defaultLabel.implicitHeight + 4

                                Text {
                                    id: defaultLabel

                                    anchors.centerIn: parent
                                    text: qsTr("Default")
                                    textFormat: Text.PlainText
                                    color: Theme.textSecondary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontMicro
                                    font.weight: Font.Medium
                                }
                            }
                        }

                        Text {
                            Layout.fillWidth: true
                            text: {
                                if (catalogRow.errorMessage.length > 0) {
                                    return qsTr("%1 • %2 • Failed to load").arg(catalogRow.addonName).arg(
                                                catalogRow.catalogType);
                                }
                                if (catalogRow.previewCount > 0) {
                                    return qsTr("%1 • %2 • %3 items").arg(catalogRow.addonName).arg(
                                                catalogRow.catalogType).arg(catalogRow.previewCount);
                                }
                                return qsTr("%1 • %2").arg(catalogRow.addonName).arg(catalogRow.catalogType);
                            }
                            textFormat: Text.PlainText
                            color: catalogRow.errorMessage.length > 0 ? Theme.danger : Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            elide: Text.ElideRight
                        }
                    }

                    // Order / selection badge
                    Rectangle {
                        Layout.preferredWidth: 28
                        Layout.preferredHeight: 28
                        radius: Theme.radiusPill
                        color: catalogRow.selected ? Theme.accent : "transparent"
                        border.color: catalogRow.selected ? Theme.accent : Theme.borderStrong
                        border.width: Theme.borderWidth

                        Text {
                            anchors.centerIn: parent
                            visible: catalogRow.selected
                            text: qsTr("%1").arg(catalogRow.selectedIndex + 1)
                            textFormat: Text.PlainText
                            color: Theme.textOnAccent
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Bold
                        }
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            AppButton {
                objectName: "spotlightResetCatalogsButton"
                variant: "ghost"
                enabled: SettingsController.boardSpotlightHasCustomCatalogs
                text: qsTr("Reset to default")
                onClicked: SettingsController.resetBoardSpotlightCatalogs()
            }

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                id: doneButton

                variant: "primary"
                text: qsTr("Done")
                onClicked: spotlightDialogRoot.close()
            }
        }
    }
}
