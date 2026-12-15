pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: addonDetailsDialogRoot

    property bool confirmUninstall: false
    property bool detailsWereLoading: false

    titleText: AddonsController.addMode ? qsTr("Add Addon") : qsTr("Addon Details")
    firstFocusItem: AddonsController.addMode ? manifestUrlField.textInputItem : primaryActionButton
    firstTrapItem: manifestUrlField.textInputItem
    lastTrapItem: closeAddonButton
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(540, parent ? parent.width - Theme.spaceXl * 2 : 540)
    height: Math.min(contentItem.implicitHeight + padding * 2, parent ? parent.height - Theme.spaceXl * 2 : contentItem.implicitHeight
                                                                        + padding * 2)
    padding: Theme.spaceXl

    // Forward Tab from the manifest input goes to the visible Clear
    // button when the field has text, then to the first enabled action
    // (Load, then Install), or Close when both are disabled, instead of
    // relying on the implicit focus chain. An empty field goes straight
    // to Close, since Clear is not visible then.
    function uninstallConfirmMessage(): string {
        return qsTr("Press again to uninstall %1").arg(AddonsController.detailsName);
    }

    // The preview texts carry no accessible names of their own, so the
    // dialog description aggregates them for assistive-tech users.
    function detailsSummary(): string {
        var summary = AddonsController.detailsName;
        if (AddonsController.detailsVersion.length > 0) {
            summary += ", " + AddonsController.detailsVersion;
        }
        if (AddonsController.detailsTypesLabel.length > 0) {
            summary += ", " + AddonsController.detailsTypesLabel;
        }
        if (AddonsController.detailsDescription.length > 0) {
            summary += ", " + AddonsController.detailsDescription;
        }
        if (AddonsController.detailsTransportUrl.length > 0) {
            summary += ", " + qsTr("Manifest URL: %1").arg(AddonsController.detailsTransportUrl);
        }
        return summary;
    }

    function updateManifestInputTab(): void {
        const nextAction = loadManifestButton.enabled ? loadManifestButton : (installManifestButton.enabled
                                                                              ? installManifestButton :
                                                                                closeAddonButton);
        manifestUrlField.setInputKeyNavigationTab(manifestUrlField.text.length > 0 ? manifestUrlField.clearButtonItem :
                                                                                     nextAction);
        manifestUrlField.clearButtonItem.KeyNavigation.tab = nextAction;
        manifestUrlField.clearButtonItem.KeyNavigation.backtab = manifestUrlField.textInputItem;
        const showPreview = AddonsController.detailsHasAddon;
        const afterPreview = configureAddonButton.visible ? configureAddonButton : primaryActionButton;
        detailsPreviewFlickable.KeyNavigation.backtab = AddonsController.addMode ? installManifestButton :
                                                                                   closeAddonButton;
        detailsPreviewFlickable.KeyNavigation.tab = AddonsController.addMode ? closeAddonButton : afterPreview;
        if (AddonsController.addMode) {
            installManifestButton.KeyNavigation.tab = showPreview ? detailsPreviewFlickable : closeAddonButton;
            closeAddonButton.KeyNavigation.tab = manifestUrlField.textInputItem;
        } else {
            configureAddonButton.KeyNavigation.tab = primaryActionButton;
            closeAddonButton.KeyNavigation.tab = showPreview ? detailsPreviewFlickable : afterPreview;
        }
    }

    Component.onCompleted: addonDetailsDialogRoot.updateManifestInputTab()

    Timer {
        id: uninstallConfirmTimer

        interval: 5000
        repeat: false
        onTriggered: {
            addonDetailsDialogRoot.confirmUninstall = false;
            A11y.reset(addonDetailsDialogRoot.uninstallConfirmMessage());
        }
    }

    Connections {
        target: addonDetailsDialogRoot

        function onOpened(): void {
            addonDetailsDialogRoot.confirmUninstall = false;
            uninstallConfirmTimer.stop();
            if (AddonsController.addMode) {
                manifestUrlField.clearInput();
                addonDetailsDialogRoot.updateManifestInputTab();
            }
        }

        function onClosed(): void {
            addonDetailsDialogRoot.confirmUninstall = false;
            uninstallConfirmTimer.stop();
            if (AddonsController.detailsOpen) {
                AddonsController.closeDetails();
            }
        }
    }

    Connections {
        target: AddonsController

        function onDetailsChanged(): void {
            if (addonDetailsDialogRoot.detailsWereLoading && !AddonsController.detailsLoading
                    && AddonsController.detailsHasAddon && AddonsController.detailsName.length > 0) {
                A11y.say(addonDetailsDialogRoot.contentItem, qsTr("%1 loaded").arg(AddonsController.detailsName),
                         false);
            }
            addonDetailsDialogRoot.detailsWereLoading = AddonsController.detailsLoading;
            // detailsLoading toggles the Load button's enabled state.
            addonDetailsDialogRoot.updateManifestInputTab();
            if (AddonsController.detailsOpen && !addonDetailsDialogRoot.opened) {
                addonDetailsDialogRoot.open();
            } else if (!AddonsController.detailsOpen && addonDetailsDialogRoot.opened) {
                addonDetailsDialogRoot.close();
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
        Accessible.name: addonDetailsDialogRoot.titleText
        Accessible.description: AddonsController.detailsHasAddon ? addonDetailsDialogRoot.detailsSummary() : ""
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: AddonsController.addMode ? qsTr("Add Addon") : qsTr("Addon Details")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.Bold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeAddonButton

                iconName: "close"
                iconSize: 16
                buttonSize: 32
                tooltipText: qsTr("Close")
                KeyNavigation.backtab: AddonsController.addMode ? (installManifestButton.enabled
                                                                   ? installManifestButton :
                                                                     manifestUrlField.textInputItem) :
                                                                  primaryActionButton
                onClicked: addonDetailsDialogRoot.close()
            }
        }

        // Manifest URL entry when opened via "+ Add addon"
        RowLayout {
            visible: AddonsController.addMode
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            AppTextField {
                id: manifestUrlField

                Layout.fillWidth: true
                label: qsTr("Manifest URL")
                leadingIcon: "link"
                clearable: true
                placeholderText: qsTr("https://example.com/manifest.json or stremio://...")
                onTextChanged: addonDetailsDialogRoot.updateManifestInputTab()
                onSubmitted: AddonsController.previewManifestUrl(manifestUrlField.text)
            }

            AppButton {
                id: loadManifestButton

                variant: "secondary"
                text: qsTr("Load")
                KeyNavigation.backtab: manifestUrlField.text.length > 0 ? manifestUrlField.clearButtonItem :
                                                                          manifestUrlField.textInputItem
                KeyNavigation.tab: installManifestButton.enabled ? installManifestButton : closeAddonButton
                enabled: manifestUrlField.text.length > 0 && !AddonsController.detailsLoading
                onClicked: AddonsController.previewManifestUrl(manifestUrlField.text)
            }

            AppButton {
                id: installManifestButton

                variant: "primary"
                text: qsTr("Install")
                Accessible.defaultButton: true
                KeyNavigation.tab: closeAddonButton
                enabled: manifestUrlField.text.length > 0 && AddonsController.canMutateAddons
                onClicked: {
                    AddonsController.installAddon(manifestUrlField.text);
                    addonDetailsDialogRoot.close();
                }
            }
        }

        // Loading indicator
        Text {
            visible: AddonsController.detailsLoading
            Layout.fillWidth: true
            text: qsTr("Loading addon manifest...")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
        }

        // Error message
        PageState {
            visible: AddonsController.detailsError.length > 0
            Layout.fillWidth: true
            title: qsTr("Could not load addon details")
            description: AddonsController.detailsError
            severity: "error"
        }

        // Addon details preview
        Flickable {
            id: detailsPreviewFlickable

            visible: AddonsController.detailsHasAddon
            Layout.fillWidth: true
            Layout.fillHeight: true
            implicitHeight: Math.min(detailsContent.implicitHeight, 300)
            contentHeight: detailsContent.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            focus: true
            Keys.onUpPressed: {
                if (contentHeight > height) {
                    contentY = Math.max(0, contentY - 40);
                }
            }
            Keys.onDownPressed: {
                if (contentHeight > height) {
                    contentY = Math.min(Math.max(0, contentHeight - height), contentY + 40);
                }
            }

            ColumnLayout {
                id: detailsContent

                width: parent.width
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceLg

                    Rectangle {
                        Layout.preferredWidth: 64
                        Layout.preferredHeight: 64
                        radius: Theme.radiusMd
                        color: Theme.controlBackground
                        border.color: Theme.border
                        border.width: Theme.borderWidth
                        clip: true

                        Image {
                            id: detailsLogoImage

                            anchors.fill: parent
                            anchors.margins: 6
                            source: AddonsController.detailsLogoSource
                            fillMode: Image.PreserveAspectFit
                            asynchronous: true
                            cache: true
                            mipmap: false
                            sourceSize.width: ThemeHelper.cappedLogicalSize(52, Screen.devicePixelRatio, 128)
                            sourceSize.height: ThemeHelper.cappedLogicalSize(52, Screen.devicePixelRatio, 128)
                        }

                        AppIcon {
                            anchors.centerIn: parent
                            iconName: "addons"
                            iconSize: 28
                            tintColor: Theme.textMuted
                            visible: detailsLogoImage.status !== Image.Ready
                        }
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXxs

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceSm

                            Text {
                                text: AddonsController.detailsName
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontH2
                                font.weight: Font.Bold
                                elide: Text.ElideRight
                                Layout.maximumWidth: 300
                            }

                            Rectangle {
                                visible: AddonsController.detailsVersion.length > 0
                                implicitWidth: detailsVersionText.implicitWidth + Theme.spaceSm * 2
                                implicitHeight: 22
                                radius: Theme.radiusSm
                                color: Theme.controlBackground
                                border.color: Theme.border
                                border.width: Theme.borderWidth

                                Text {
                                    id: detailsVersionText

                                    anchors.centerIn: parent
                                    text: AddonsController.detailsVersion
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
                            text: AddonsController.detailsTypesLabel
                            textFormat: Text.PlainText
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            elide: Text.ElideRight
                        }
                    }
                }

                Text {
                    Layout.fillWidth: true
                    visible: AddonsController.detailsDescription.length > 0
                    text: AddonsController.detailsDescription
                    textFormat: Text.PlainText
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    wrapMode: Text.WordWrap
                }

                Text {
                    visible: AddonsController.detailsTransportUrl.length > 0
                    Layout.fillWidth: true
                    text: qsTr("Manifest URL: %1").arg(AddonsController.detailsTransportUrl)
                    textFormat: Text.PlainText
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    wrapMode: Text.WrapAnywhere
                    Accessible.selectableText: true
                }

                Rectangle {
                    visible: AddonsController.detailsConfigurationRequired
                    Layout.fillWidth: true
                    implicitHeight: configNoticeText.implicitHeight + Theme.spaceSm * 2
                    radius: Theme.radiusSm
                    color: Theme.surface
                    border.color: Theme.warning
                    border.width: Theme.borderWidth

                    Text {
                        id: configNoticeText

                        anchors.fill: parent
                        anchors.margins: Theme.spaceSm
                        text: qsTr("This addon requires configuration before use.")
                        color: Theme.warning
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        wrapMode: Text.WordWrap
                    }
                }
            }
        }

        Text {
            visible: AddonsController.detailsHasAddon && !AddonsController.canMutateAddons &&
                     !AddonsController.detailsConfigurationRequired
            Layout.fillWidth: true
            text: AddonsController.addonsLocked ? qsTr("Add-ons are locked for this profile.") : qsTr(
                                                      "This profile cannot manage add-ons.")
            color: Theme.warning
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            wrapMode: Text.WordWrap
        }

        RowLayout {
            visible: AddonsController.detailsHasAddon
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            AppButton {
                id: configureAddonButton

                visible: AddonsController.detailsConfigurable
                variant: "secondary"
                iconName: "settings"
                text: qsTr("Configure")
                onClicked: AddonsController.configureAddon(AddonsController.detailsConfigurationUrl)
            }

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                id: primaryActionButton

                variant: AddonsController.detailsIsInstalled ? "danger" : "primary"
                Accessible.defaultButton: true
                KeyNavigation.tab: closeAddonButton
                enabled: AddonsController.detailsIsInstalled ? (AddonsController.canMutateAddons &&
                                                                !AddonsController.detailsProtectedAddon) : (
                                                                   AddonsController.detailsConfigurationRequired
                                                                   ? AddonsController.detailsConfigurationUrl.length
                                                                     > 0 : AddonsController.canMutateAddons)
                Accessible.description: !AddonsController.detailsIsInstalled
                                        && AddonsController.detailsConfigurationRequired
                                        && AddonsController.detailsConfigurationUrl.length === 0 ? qsTr(
                                                                                                       "Configuration is required, but this addon's configuration URL is missing or untrusted, so it cannot be configured or installed.") :
                                                                                                   ""
                text: AddonsController.detailsIsInstalled ? (addonDetailsDialogRoot.confirmUninstall ? qsTr(
                                                                                                           "Confirm uninstall?") :
                                                                                                       qsTr("Uninstall")) :
                                                            (AddonsController.detailsConfigurationRequired ? qsTr(
                                                                                                                 "Configure") :
                                                                                                             qsTr("Install"))
                accessibleName: AddonsController.detailsIsInstalled ? (addonDetailsDialogRoot.confirmUninstall ? qsTr(
                                                                                                                     "Confirm uninstall?") :
                                                                                                                 qsTr("Uninstall")) :
                                                                      ""
                onClicked: {
                    if (AddonsController.detailsIsInstalled) {
                        if (!addonDetailsDialogRoot.confirmUninstall) {
                            addonDetailsDialogRoot.confirmUninstall = true;
                            uninstallConfirmTimer.restart();
                            A11y.say(addonDetailsDialogRoot.contentItem, addonDetailsDialogRoot.uninstallConfirmMessage(
                                         ), false);
                        } else {
                            uninstallConfirmTimer.stop();
                            addonDetailsDialogRoot.confirmUninstall = false;
                            A11y.reset(addonDetailsDialogRoot.uninstallConfirmMessage());
                            AddonsController.uninstallAddon(AddonsController.detailsTransportUrl);
                        }
                    } else if (AddonsController.detailsConfigurationRequired) {
                        AddonsController.configureAddon(AddonsController.detailsConfigurationUrl);
                    } else {
                        AddonsController.installAddon(AddonsController.detailsTransportUrl);
                    }
                }
            }
        }
    }
}
