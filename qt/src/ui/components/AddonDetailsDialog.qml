pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: addonDetailsDialogRoot

    property bool confirmUninstall: false
    property bool confirmUninstallAllProfiles: false
    property bool detailsWereLoading: false
    property bool manifestUrlCopied: false

    titleText: AddonsController.addMode ? qsTr("Add Addon") : qsTr("Addon Details")
    firstFocusItem: AddonsController.addMode ? manifestUrlField.textInputItem : (primaryActionButton.enabled
                                                                                 ? primaryActionButton :
                                                                                   closeAddonButton)
    firstTrapItem: closeAddonButton
    lastTrapItem: AddonsController.detailsHasAddon ? (primaryActionButton.enabled ? primaryActionButton : (
                                                                                        upgradeAddonButton.visible
                                                                                        ? upgradeAddonButton : (
                                                                                              configureAddonButton.visible
                                                                                              ? configureAddonButton : (
                                                                                                    allProfilesCheck.visible
                                                                                                    ? allProfilesCheck :
                                                                                                      (copyManifestUrlButton.visible
                                                                                                       ? copyManifestUrlButton :
                                                                                                         detailsPreviewFlickable))))) :
                                                     (AddonsController.addMode ? (installManifestButton.enabled
                                                                                  ? installManifestButton : (
                                                                                        loadManifestButton.enabled
                                                                                        ? loadManifestButton : (
                                                                                              manifestUrlField.text.length
                                                                                              > 0 ? manifestUrlField.clearButtonItem :
                                                                                                    manifestUrlField.textInputItem))) :
                                                                                 closeAddonButton)
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(Theme.dialogWidthLg, parent ? parent.width - Theme.spaceXl * 2 : Theme.dialogWidthLg)
    height: Math.min(contentItem.implicitHeight + padding * 2, parent ? parent.height - Theme.spaceXl * 2 : contentItem.implicitHeight
                                                                        + padding * 2)
    padding: Theme.spaceXl

    // Forward Tab from the manifest input goes to the visible Clear
    // button when the field has text, then to the first enabled action
    // (Load, then Install), or Close when both are disabled, instead of
    // relying on the implicit focus chain. An empty field goes straight
    // to Close, since Clear is not visible then.
    function uninstallConfirmMessage(allProfiles: bool): string {
        if (allProfiles) {
            return qsTr("Press again to uninstall %1 from all profiles").arg(AddonsController.detailsName);
        }
        return qsTr("Press again to uninstall %1").arg(AddonsController.detailsName);
    }

    function resetUninstallConfirmation(): void {
        uninstallConfirmTimer.stop();
        if (addonDetailsDialogRoot.confirmUninstall) {
            const previousMessage = addonDetailsDialogRoot.uninstallConfirmMessage(
                      addonDetailsDialogRoot.confirmUninstallAllProfiles);
            addonDetailsDialogRoot.confirmUninstall = false;
            addonDetailsDialogRoot.confirmUninstallAllProfiles = false;
            A11y.reset(previousMessage);
        }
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

    function linkFocusItem(prev: Item, next: Item): void {
        if (prev === manifestUrlField.textInputItem) {
            manifestUrlField.setInputKeyNavigationTab(next);
        } else {
            prev.KeyNavigation.tab = next;
        }
        if (next === manifestUrlField.textInputItem) {
            manifestUrlField.setInputKeyNavigationBacktab(prev);
        } else {
            next.KeyNavigation.backtab = prev;
        }
    }

    function updateManifestInputTab(): void {
        const showPreview = AddonsController.detailsHasAddon;
        const hasCopy = showPreview && AddonsController.detailsTransportUrl.length > 0 && copyManifestUrlButton.enabled;
        const hasAllProfiles = showPreview && allProfilesCheck.visible && allProfilesCheck.enabled;
        const hasConfigure = showPreview && configureAddonButton.visible && configureAddonButton.enabled;
        const hasUpgrade = showPreview && upgradeAddonButton.visible && upgradeAddonButton.enabled;
        const hasPrimary = showPreview && primaryActionButton.visible && primaryActionButton.enabled;

        let last = closeAddonButton;
        if (AddonsController.addMode) {
            addonDetailsDialogRoot.linkFocusItem(last, manifestUrlField.textInputItem);
            last = manifestUrlField.textInputItem;
            if (manifestUrlField.text.length > 0) {
                addonDetailsDialogRoot.linkFocusItem(last, manifestUrlField.clearButtonItem);
                last = manifestUrlField.clearButtonItem;
            }
            if (loadManifestButton.enabled) {
                addonDetailsDialogRoot.linkFocusItem(last, loadManifestButton);
                last = loadManifestButton;
            }
            if (installManifestButton.enabled) {
                addonDetailsDialogRoot.linkFocusItem(last, installManifestButton);
                last = installManifestButton;
            }
        }
        if (showPreview) {
            addonDetailsDialogRoot.linkFocusItem(last, detailsPreviewFlickable);
            last = detailsPreviewFlickable;
            if (hasCopy) {
                addonDetailsDialogRoot.linkFocusItem(last, copyManifestUrlButton);
                last = copyManifestUrlButton;
            }
            if (hasAllProfiles) {
                addonDetailsDialogRoot.linkFocusItem(last, allProfilesCheck);
                last = allProfilesCheck;
            }
            if (hasConfigure) {
                addonDetailsDialogRoot.linkFocusItem(last, configureAddonButton);
                last = configureAddonButton;
            }
            if (hasUpgrade) {
                addonDetailsDialogRoot.linkFocusItem(last, upgradeAddonButton);
                last = upgradeAddonButton;
            }
            if (hasPrimary) {
                addonDetailsDialogRoot.linkFocusItem(last, primaryActionButton);
                last = primaryActionButton;
            }
        }
        addonDetailsDialogRoot.linkFocusItem(last, closeAddonButton);
    }

    Component.onCompleted: addonDetailsDialogRoot.updateManifestInputTab()

    Timer {
        id: uninstallConfirmTimer

        interval: 5000
        repeat: false
        onTriggered: addonDetailsDialogRoot.resetUninstallConfirmation()
    }

    Timer {
        id: manifestCopiedTimer

        interval: 2000
        repeat: false
        onTriggered: addonDetailsDialogRoot.manifestUrlCopied = false
    }

    Connections {
        target: addonDetailsDialogRoot

        function onOpened(): void {
            addonDetailsDialogRoot.confirmUninstall = false;
            allProfilesCheck.checked = false;
            addonDetailsDialogRoot.manifestUrlCopied = false;
            uninstallConfirmTimer.stop();
            manifestCopiedTimer.stop();
            if (AddonsController.addMode) {
                manifestUrlField.clearInput();
                addonDetailsDialogRoot.updateManifestInputTab();
            }
        }

        function onClosed(): void {
            addonDetailsDialogRoot.confirmUninstall = false;
            addonDetailsDialogRoot.manifestUrlCopied = false;
            uninstallConfirmTimer.stop();
            manifestCopiedTimer.stop();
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
                font.weight: Font.DemiBold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeAddonButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close")
                KeyNavigation.backtab: AddonsController.addMode ? (installManifestButton.enabled
                                                                   ? installManifestButton :
                                                                     manifestUrlField.textInputItem) :
                                                                  primaryActionButton
                onClicked: addonDetailsDialogRoot.close()
            }
        }

        // Manifest URL entry when opened via "Add Addon"
        ColumnLayout {
            visible: AddonsController.addMode
            Layout.fillWidth: true
            spacing: Theme.spaceMd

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

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    id: loadManifestButton

                    variant: "secondary"
                    buttonRadius: Theme.radiusPill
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
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Install")
                    Accessible.defaultButton: true
                    KeyNavigation.tab: closeAddonButton
                    enabled: manifestUrlField.text.length > 0 && AddonsController.canMutateAddons
                    onClicked: {
                        if (allProfilesCheck.visible && allProfilesCheck.checked) {
                            AddonsController.installAddonAllProfiles(manifestUrlField.text);
                        } else {
                            AddonsController.installAddon(manifestUrlField.text);
                        }
                        addonDetailsDialogRoot.close();
                    }
                }
            }
        }

        // Loading indicator
        RowLayout {
            visible: AddonsController.detailsLoading
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            AppBusyIndicator {
                Layout.preferredWidth: Theme.iconLg
                Layout.preferredHeight: Theme.iconLg
            }

            Text {
                Layout.fillWidth: true
                text: qsTr("Loading addon manifest...")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
            }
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
            T.ScrollBar.vertical: AppScrollBar {
                id: detailsPreviewScrollBar
            }

            SmoothWheelHandler {
                targetFlickable: detailsPreviewFlickable
                verticalScrollBar: detailsPreviewScrollBar
            }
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
                        Layout.preferredWidth: Math.round(64 * Theme.uiScale)
                        Layout.preferredHeight: Math.round(64 * Theme.uiScale)
                        radius: Theme.radiusLg
                        color: Theme.overlay
                        border.color: Theme.highContrast ? Theme.border : Theme.settingsCardBorder
                        border.width: Theme.borderWidth
                        clip: true

                        Image {
                            id: detailsLogoImage

                            anchors.fill: parent
                            anchors.margins: Theme.spaceSm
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
                            iconSize: Theme.icon3xl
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
                                Layout.fillWidth: true
                                text: AddonsController.detailsName
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontH2
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            AppBadge {
                                visible: AddonsController.detailsOfficial
                                text: qsTr("Official")
                                fillColor: Theme.accentSoft
                                labelColor: Theme.accentBright
                                borderColor: "transparent"
                                labelWeight: Font.DemiBold
                                horizontalPadding: Theme.spaceSm
                                Accessible.ignored: true
                            }

                            AppBadge {
                                visible: AddonsController.detailsVersion.length > 0
                                text: AddonsController.detailsVersion
                                fillColor: Theme.overlay
                                labelColor: Theme.textMuted
                                borderColor: Theme.highContrast ? Theme.borderSubtle : "transparent"
                                horizontalPadding: Theme.spaceSm
                                Accessible.ignored: true
                            }
                        }

                        Text {
                            Layout.fillWidth: true
                            text: AddonsController.detailsTypesLabel
                            textFormat: Text.PlainText
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Medium
                            elide: Text.ElideRight
                        }
                    }
                }

                Text {
                    Layout.fillWidth: true
                    visible: AddonsController.detailsDescription.length > 0
                    text: AddonsController.detailsDescription
                    textFormat: Text.PlainText
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    lineHeight: Theme.lineHeightBody
                    wrapMode: Text.WordWrap
                }

                Rectangle {
                    visible: AddonsController.detailsTransportUrl.length > 0
                    Layout.fillWidth: true
                    implicitHeight: manifestRow.implicitHeight + Theme.spaceMd * 2
                    radius: Theme.radiusMd
                    color: Theme.settingsCardBackground
                    border.color: Theme.highContrast ? Theme.borderSubtle : Theme.settingsCardBorder
                    border.width: Theme.borderWidth

                    RowLayout {
                        id: manifestRow

                        anchors.fill: parent
                        anchors.margins: Theme.spaceMd
                        spacing: Theme.spaceSm

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceXxs

                            Text {
                                text: qsTr("MANIFEST URL")
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMicro
                                font.weight: Font.DemiBold
                                font.letterSpacing: Theme.trackingEyebrow
                                Accessible.ignored: true
                            }

                            Text {
                                Layout.fillWidth: true
                                text: AddonsController.detailsTransportUrl
                                textFormat: Text.PlainText
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                wrapMode: Text.WrapAnywhere
                                Accessible.selectableText: true
                                Accessible.name: qsTr("Manifest URL: %1").arg(AddonsController.detailsTransportUrl)
                            }
                        }

                        AppIconButton {
                            id: copyManifestUrlButton

                            iconName: addonDetailsDialogRoot.manifestUrlCopied ? "checkmark" : "link"
                            iconSize: Theme.iconMd
                            buttonSize: Theme.touchTargetMin
                            iconColor: addonDetailsDialogRoot.manifestUrlCopied ? Theme.success : Theme.textSecondary
                            tooltipText: addonDetailsDialogRoot.manifestUrlCopied ? qsTr("Copied") : qsTr(
                                                                                        "Copy manifest URL")
                            accessibleName: addonDetailsDialogRoot.manifestUrlCopied ? qsTr("Copied") : qsTr(
                                                                                           "Copy manifest URL")
                            onClicked: {
                                if (AddonsController.shareAddon(AddonsController.detailsTransportUrl)) {
                                    addonDetailsDialogRoot.manifestUrlCopied = true;
                                    manifestCopiedTimer.restart();
                                    A11y.say(addonDetailsDialogRoot.contentItem, qsTr("Manifest URL copied"), false);
                                }
                            }
                        }
                    }
                }

                Rectangle {
                    visible: AddonsController.detailsConfigurationRequired
                    Layout.fillWidth: true
                    implicitHeight: configNoticeRow.implicitHeight + Theme.spaceMd * 2
                    radius: Theme.radiusMd
                    color: Theme.overlay
                    border.color: Theme.warningBorder
                    border.width: Theme.borderWidth

                    RowLayout {
                        id: configNoticeRow

                        anchors.fill: parent
                        anchors.margins: Theme.spaceMd
                        spacing: Theme.spaceSm

                        AppIcon {
                            iconName: "warning"
                            iconSize: Theme.iconMd
                            tintColor: Theme.warning
                        }

                        Text {
                            Layout.fillWidth: true
                            text: qsTr("This addon requires configuration before use.")
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            wrapMode: Text.WordWrap
                        }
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

        Rectangle {
            visible: AddonsController.detailsHasAddon
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: Theme.settingsRowDivider
        }

        AppCheckBox {
            id: allProfilesCheck

            visible: AddonsController.detailsHasAddon && AddonsController.isMasterAccount
                     && AddonsController.canMutateAddons && (!AddonsController.detailsIsInstalled ||
                                                             !AddonsController.detailsProtectedAddon) && (
                         !AddonsController.detailsConfigurationRequired || AddonsController.detailsIsInstalled)
            Layout.fillWidth: true
            text: qsTr("Apply to all profiles")
            onCheckedChanged: addonDetailsDialogRoot.resetUninstallConfirmation()
        }

        RowLayout {
            visible: AddonsController.detailsHasAddon
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            AppButton {
                id: configureAddonButton

                visible: AddonsController.detailsConfigurable
                variant: "overlay"
                buttonRadius: Theme.radiusPill
                iconName: "settings"
                trailingIconName: "external-link"
                iconSize: Theme.iconSm
                text: qsTr("Configure")
                onClicked: AddonsController.configureAddon(AddonsController.detailsConfigurationUrl)
            }

            AppButton {
                id: upgradeAddonButton

                visible: AddonsController.detailsIsInstalled && AddonsController.canMutateAddons
                variant: "overlay"
                buttonRadius: Theme.radiusPill
                iconName: "download"
                iconSize: Theme.iconSm
                text: qsTr("Upgrade")
                onClicked: AddonsController.upgradeAddon(AddonsController.detailsTransportUrl)
            }

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                id: primaryActionButton

                variant: AddonsController.detailsIsInstalled ? (addonDetailsDialogRoot.confirmUninstall ? "danger" :
                                                                                                          "overlay") :
                                                               "primary"
                buttonRadius: Theme.radiusPill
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
                trailingIconName: (!AddonsController.detailsIsInstalled
                                   && AddonsController.detailsConfigurationRequired) ? "external-link" : ""
                iconSize: Theme.iconSm
                text: AddonsController.detailsIsInstalled ? (addonDetailsDialogRoot.confirmUninstall ? (
                                                                                                           addonDetailsDialogRoot.confirmUninstallAllProfiles
                                                                                                           ? qsTr("Confirm uninstall from all profiles?") :
                                                                                                             qsTr("Confirm uninstall?")) :
                                                                                                       qsTr("Uninstall")) :
                                                            (AddonsController.detailsConfigurationRequired ? qsTr(
                                                                                                                 "Configure") :
                                                                                                             qsTr("Install"))
                accessibleName: AddonsController.detailsIsInstalled ? (addonDetailsDialogRoot.confirmUninstall ? (
                                                                                                                     addonDetailsDialogRoot.confirmUninstallAllProfiles
                                                                                                                     ? qsTr("Confirm uninstall from all profiles?") :
                                                                                                                       qsTr("Confirm uninstall?")) :
                                                                                                                 qsTr("Uninstall")) :
                                                                      ""
                onClicked: {
                    if (AddonsController.detailsIsInstalled) {
                        const applyAll = allProfilesCheck.visible && allProfilesCheck.checked;
                        if (!addonDetailsDialogRoot.confirmUninstall
                                || addonDetailsDialogRoot.confirmUninstallAllProfiles !== applyAll) {
                            addonDetailsDialogRoot.confirmUninstall = true;
                            addonDetailsDialogRoot.confirmUninstallAllProfiles = applyAll;
                            uninstallConfirmTimer.restart();
                            A11y.say(addonDetailsDialogRoot.contentItem, addonDetailsDialogRoot.uninstallConfirmMessage(
                                         applyAll), false);
                        } else {
                            addonDetailsDialogRoot.resetUninstallConfirmation();
                            if (applyAll) {
                                AddonsController.uninstallAddonAllProfiles(AddonsController.detailsTransportUrl);
                            } else {
                                AddonsController.uninstallAddon(AddonsController.detailsTransportUrl);
                            }
                        }
                    } else if (AddonsController.detailsConfigurationRequired) {
                        AddonsController.configureAddon(AddonsController.detailsConfigurationUrl);
                    } else {
                        if (allProfilesCheck.visible && allProfilesCheck.checked) {
                            AddonsController.installAddonAllProfiles(AddonsController.detailsTransportUrl);
                        } else {
                            AddonsController.installAddon(AddonsController.detailsTransportUrl);
                        }
                    }
                }
            }
        }
    }
}
