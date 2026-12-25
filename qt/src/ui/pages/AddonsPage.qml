pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: addonsPageRoot

    property string lastSyncedSearch: ""
    property string lastAnnouncedAddonFilter: ""
    property bool addonCountAnnounceReady: false
    property string pendingInstallTransportUrl: ""

    onVisibleChanged: {
        if (visible) {
            addonsGridView.checkPagination();
        }
    }

    function addonFilterKey(): string {
        return AddonsController.activeSource + "|" + AddonsController.activeType + "|"
                + AddonsController.activeCommunitySort + "|" + AddonsController.searchQuery;
    }

    function announceAddonCount(): void {
        if (!addonsPageRoot.addonCountAnnounceReady) {
            return;
        }
        if (AddonsController.activeSource === "Community" && (AddonsController.communityLoading
                                                              || AddonsController.communityRequestPending)) {
            return;
        }
        const filterKey = addonsPageRoot.addonFilterKey();
        if (filterKey === addonsPageRoot.lastAnnouncedAddonFilter) {
            return;
        }
        addonsPageRoot.lastAnnouncedAddonFilter = filterKey;
        const count = addonsGridView.count;
        // The zero-with-search message matches PageState's announcement
        // below so A11y dedupes it instead of speaking it twice.
        const message = count === 0 ? (AddonsController.searchQuery.length > 0 ? qsTr("%1: %2").arg(qsTr(
                                                                                                        "No addons found")).arg(
                                                                                     qsTr("Try clearing your search or switching filters.")) :
                                                                                 qsTr("No addons found")) : (count
                                                                                                             === 1 ? qsTr(
                                                                                                                         "%1 addon").arg(
                                                                                                                         count) : qsTr(
                                                                                                                         "%1 addons").arg(
                                                                                                                         count));
        A11y.say(addonsPageRoot, message, false);
    }

    Component.onCompleted: {
        addonsPageRoot.lastAnnouncedAddonFilter = addonsPageRoot.addonFilterKey();
        addonsPageRoot.addonCountAnnounceReady = true;
    }

    Timer {
        id: addonsSearchDebounce

        interval: 250
        repeat: false
        onTriggered: {
            addonsPageRoot.lastSyncedSearch = addonsSearchField.text;
            AddonsController.setSearch(addonsSearchField.text);
        }
    }

    Connections {
        target: AddonsController

        function onAddonsChanged(): void {
            addonsPageRoot.announceAddonCount();
            addonsGridView.checkPagination();
        }

        function onSearchQueryChanged(): void {
            if (AddonsController.searchQuery !== addonsPageRoot.lastSyncedSearch) {
                addonsPageRoot.lastSyncedSearch = AddonsController.searchQuery;
                addonsSearchField.text = AddonsController.searchQuery;
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceXl
        anchors.rightMargin: Theme.spaceXl
        anchors.topMargin: Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceLg

        // Top filter / search / action toolbar
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            AppComboBox {
                id: sourceComboBox

                model: AddonsController.sources
                currentIndex: Math.max(0, AddonsController.sources.indexOf(AddonsController.activeSource))
                Accessible.name: qsTr("Addon Source: %1").arg(AddonsController.activeSource)
                onActivated: idx => {
                    if (idx >= 0 && idx < AddonsController.sources.length) {
                        AddonsController.setSource(AddonsController.sources[idx]);
                    }
                }
            }

            AppComboBox {
                id: typeComboBox

                model: AddonsController.types
                currentIndex: Math.max(0, AddonsController.types.indexOf(AddonsController.activeType))
                Accessible.name: qsTr("Addon Type: %1").arg(AddonsController.activeType)
                onActivated: idx => {
                    if (idx >= 0 && idx < AddonsController.types.length) {
                        AddonsController.setType(AddonsController.types[idx]);
                    }
                }
            }

            AppComboBox {
                id: communitySortComboBox

                visible: AddonsController.activeSource === "Community"
                model: AddonsController.communitySortOptions
                currentIndex: Math.max(0, AddonsController.communitySortOptions.indexOf(
                                           AddonsController.activeCommunitySort))
                Accessible.name: qsTr("Community Sort: %1").arg(AddonsController.activeCommunitySort)
                onActivated: idx => {
                    if (idx >= 0 && idx < AddonsController.communitySortOptions.length) {
                        AddonsController.setCommunitySort(AddonsController.communitySortOptions[idx]);
                    }
                }
            }

            Item {
                Layout.fillWidth: true
            }

            AppTextField {
                id: addonsSearchField

                Layout.preferredWidth: Math.round(240 * Theme.uiScale)
                pill: true
                leadingIcon: "search"
                clearable: true
                searchEdit: true
                placeholderText: qsTr("Search addons")
                onTextEditedByUser: value => {
                    addonsSearchDebounce.restart();
                }
                onCleared: {
                    addonsSearchDebounce.stop();
                    addonsPageRoot.lastSyncedSearch = "";
                    AddonsController.setSearch("");
                }
                onSubmitted: {
                    addonsSearchDebounce.stop();
                    addonsPageRoot.lastSyncedSearch = addonsSearchField.text;
                    AddonsController.setSearch(addonsSearchField.text);
                }
            }

            AppButton {
                id: addAddonButton

                variant: "primary"
                iconName: "add-to-library"
                buttonRadius: Theme.radiusPill
                text: qsTr("Add Addon")
                enabled: AddonsController.canMutateAddons
                onClicked: AddonsController.openAddAddonModal()
            }
        }

        // Add-on mutation lock notice (restricted sub-profile)
        Rectangle {
            id: addonsLockedNotice

            property string noticeText: AddonsController.addonsLocked ? qsTr("Add-ons are locked for this profile.") :
                                                                        qsTr("This profile cannot manage add-ons.")

            visible: !AddonsController.canMutateAddons
            Layout.fillWidth: true
            implicitHeight: addonsLockedRow.implicitHeight + Theme.spaceMd * 2
            radius: Theme.radiusMd
            color: Theme.surface
            border.color: Theme.warning
            border.width: Theme.borderWidth
            Accessible.role: Accessible.StaticText
            Accessible.name: addonsLockedNotice.noticeText
            onVisibleChanged: {
                if (visible) {
                    A11y.say(addonsLockedNotice, addonsLockedNotice.noticeText, false);
                }
            }

            RowLayout {
                id: addonsLockedRow

                anchors.fill: parent
                anchors.margins: Theme.spaceMd
                spacing: Theme.spaceMd

                AppIcon {
                    iconName: "lock"
                    iconSize: Theme.iconLg
                    tintColor: Theme.warning
                }

                Text {
                    Layout.fillWidth: true
                    text: addonsLockedNotice.noticeText

                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    wrapMode: Text.WordWrap
                    Accessible.ignored: true
                }
            }
        }

        // Community unavailable notice
        Rectangle {
            id: communityUnavailableNotice

            property string noticeText: AddonsController.communityError.length > 0 ? AddonsController.communityError :
                                                                                     qsTr("Community addons directory is temporarily unavailable.")

            visible: AddonsController.activeSource === "Community" && !AddonsController.communityAvailable
            Layout.fillWidth: true
            implicitHeight: communityErrorRow.implicitHeight + Theme.spaceMd * 2
            radius: Theme.radiusMd
            color: Theme.surface
            border.color: Theme.warning
            border.width: Theme.borderWidth
            Accessible.role: Accessible.StaticText
            Accessible.name: communityUnavailableNotice.noticeText
            onVisibleChanged: {
                if (visible) {
                    A11y.say(communityUnavailableNotice, communityUnavailableNotice.noticeText, false);
                }
            }

            RowLayout {
                id: communityErrorRow

                anchors.fill: parent
                anchors.margins: Theme.spaceMd
                spacing: Theme.spaceMd

                AppIcon {
                    iconName: "warning"
                    iconSize: Theme.iconLg
                    tintColor: Theme.warning
                }

                Text {
                    Layout.fillWidth: true
                    text: communityUnavailableNotice.noticeText

                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    wrapMode: Text.WordWrap
                    Accessible.ignored: true
                }

                AppButton {
                    variant: "secondary"
                    text: qsTr("Open Directory")
                    trailingIconName: "external-link"
                    iconSize: Theme.iconSm
                    onClicked: AddonsController.openCommunityDirectory()
                }
            }
        }

        // Addons grid or empty/loading state
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            GridView {
                id: addonsGridView

                readonly property int scrollbarReserve: 14
                readonly property int availableWidth: Math.max(0, width - scrollbarReserve)
                readonly property int cols: Math.max(1, Math.floor((availableWidth + Theme.spaceMd) / (Math.round(440
                                                                                                                  * Theme.uiScale)
                                                                                                       + Theme.spaceMd)))

                function checkPagination(): void {
                    if (!addonsPageRoot.visible || !AddonsController.hasNextPage || AddonsController.communityLoading) {
                        return;
                    }
                    if (contentHeight <= height || contentY + height >= contentHeight - 360) {
                        AddonsController.loadNextPage();
                    }
                }

                anchors.fill: parent
                visible: addonsGridView.count > 0 || AddonsController.hasNextPage
                model: AddonsController.itemsModel
                cellWidth: Math.floor(availableWidth / cols)
                cellHeight: Math.round(204 * Theme.uiScale)
                clip: true
                cacheBuffer: 400
                boundsBehavior: Flickable.StopAtBounds
                keyNavigationEnabled: true
                highlightFollowsCurrentItem: true

                onContentYChanged: checkPagination()
                onContentHeightChanged: checkPagination()
                onCountChanged: checkPagination()

                T.ScrollBar.vertical: AppScrollBar {
                    id: addonsScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: addonsGridView
                    verticalScrollBar: addonsScrollBar
                }

                footer: Item {
                    width: addonsGridView.availableWidth
                    height: AddonsController.hasNextPage ? Math.round(56 * Theme.uiScale) : 0
                    visible: AddonsController.hasNextPage

                    AppButton {
                        anchors.centerIn: parent
                        variant: "secondary"
                        buttonRadius: Theme.radiusPill
                        text: AddonsController.communityLoading ? qsTr("Loading...") : qsTr("Load more")
                        enabled: !AddonsController.communityLoading
                        onClicked: AddonsController.loadNextPage()
                    }
                }

                delegate: Item {
                    id: addonCell

                    required property int index
                    required property string addonId
                    required property string name
                    required property string version
                    required property string description
                    required property string logoUrl
                    required property string logoSource
                    required property bool isInstalled
                    required property string transportUrl
                    required property string configurationUrl
                    required property string typesLabel
                    required property bool configurable
                    required property bool configurationRequired
                    required property bool supportsMovie
                    required property bool supportsSeries
                    required property bool supportsAnime
                    required property bool supportsTv
                    required property bool adult
                    required property bool p2p
                    required property bool official
                    required property bool protectedAddon

                    readonly property bool isLastCol: (index % addonsGridView.cols) === (addonsGridView.cols - 1)

                    width: addonsGridView.cellWidth
                    height: addonsGridView.cellHeight

                    Rectangle {
                        id: addonCard

                        readonly property bool currentCard: addonCell.GridView.isCurrentItem
                        property bool confirmUninstallPending: false

                        anchors.fill: parent
                        anchors.rightMargin: addonCell.isLastCol ? 0 : Theme.spaceMd
                        anchors.bottomMargin: Theme.spaceMd
                        radius: Theme.radiusLg
                        color: cardMouseArea.pressed ? Theme.surfacePressed : (cardMouseArea.containsMouse
                                                                               ? Theme.surfaceHover : Theme.surface)
                        border.color: addonCard.activeFocus ? Theme.focusRingColor : (Theme.highContrast ? Theme.border :
                                                                                                           Theme.settingsCardBorder)
                        border.width: addonCard.activeFocus ? Theme.focusRingWidth : Theme.borderWidth
                        focusPolicy: addonCard.currentCard ? Qt.StrongFocus : Qt.NoFocus
                        activeFocusOnTab: addonCard.currentCard
                        Accessible.role: Accessible.Button
                        Accessible.name: qsTr("%1, addon %2 of %3").arg(addonCell.name).arg(addonCell.index + 1).arg(
                                             addonsGridView.count)
                        Accessible.description: {
                            var text = addonCell.typesLabel;
                            if (addonCell.version.length > 0) {
                                text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(qsTr("Version %1").arg(
                                                                                          addonCell.version)) : qsTr(
                                                             "Version %1").arg(addonCell.version);
                            }
                            if (addonCell.official) {
                                text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(qsTr("Official")) : qsTr(
                                                             "Official");
                            }
                            if (addonCell.isInstalled) {
                                text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(qsTr("Installed")) : qsTr(
                                                             "Installed");
                            }
                            if (addonCell.description.length > 0) {
                                text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(addonCell.description) :
                                                         addonCell.description;
                            }
                            return text;
                        }
                        Accessible.onPressAction: AddonsController.openDetails(addonCell.transportUrl)

                        onActiveFocusChanged: {
                            if (activeFocus) {
                                addonsGridView.currentIndex = addonCell.index;
                                addonsGridView.positionViewAtIndex(addonCell.index, GridView.Contain);
                            }
                        }

                        Behavior on color {
                            enabled: !Theme.reducedMotion
                            ColorAnimation {
                                duration: Theme.animFast
                            }
                        }

                        Connections {
                            target: addonCell

                            function onTransportUrlChanged(): void {
                                addonCard.confirmUninstallPending = false;
                                uninstallConfirmTimer.stop();
                            }

                            function onIsInstalledChanged(): void {
                                if (addonCell.isInstalled && addonsPageRoot.pendingInstallTransportUrl
                                        === addonCell.transportUrl) {
                                    const installedName = addonCell.name;
                                    addonsPageRoot.pendingInstallTransportUrl = "";
                                    A11y.say(addonCard, qsTr("Installed %1").arg(installedName), false);
                                }
                            }
                        }

                        Timer {
                            id: uninstallConfirmTimer

                            interval: 5000
                            repeat: false
                            onTriggered: {
                                addonCard.confirmUninstallPending = false;
                                A11y.reset(qsTr("%1 will be uninstalled. Press again within 5 seconds to confirm.").arg(
                                               addonCell.name));
                            }
                        }

                        Keys.onReturnPressed: AddonsController.openDetails(addonCell.transportUrl)
                        Keys.onEnterPressed: AddonsController.openDetails(addonCell.transportUrl)
                        Keys.onSpacePressed: AddonsController.openDetails(addonCell.transportUrl)

                        MouseArea {
                            id: cardMouseArea

                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                addonCard.forceActiveFocus();
                                AddonsController.openDetails(addonCell.transportUrl);
                            }
                        }

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: Theme.spaceLg
                            spacing: Theme.spaceMd

                            // Header: logo + name + badges + types
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spaceMd

                                Rectangle {
                                    Layout.preferredWidth: Math.round(48 * Theme.uiScale)
                                    Layout.preferredHeight: Math.round(48 * Theme.uiScale)
                                    Layout.alignment: Qt.AlignVCenter
                                    radius: Theme.radiusMd
                                    color: Theme.overlay
                                    border.color: Theme.highContrast ? Theme.border : Theme.settingsCardBorder
                                    border.width: Theme.borderWidth
                                    clip: true

                                    Image {
                                        id: addonLogoImage

                                        anchors.fill: parent
                                        anchors.margins: Theme.spaceXs
                                        source: addonCell.logoSource
                                        fillMode: Image.PreserveAspectFit
                                        asynchronous: true
                                        cache: true
                                        mipmap: false
                                        sourceSize.width: ThemeHelper.cappedLogicalSize(40, Screen.devicePixelRatio,
                                                                                        128)
                                        sourceSize.height: ThemeHelper.cappedLogicalSize(40, Screen.devicePixelRatio,
                                                                                         128)
                                    }

                                    AppIcon {
                                        anchors.centerIn: parent
                                        iconName: "addons"
                                        iconSize: Theme.iconXl
                                        tintColor: Theme.textMuted
                                        visible: addonLogoImage.status !== Image.Ready
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.alignment: Qt.AlignVCenter
                                    spacing: Theme.spaceXxs

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: Theme.spaceSm

                                        Text {
                                            Layout.fillWidth: true
                                            text: addonCell.name
                                            textFormat: Text.PlainText
                                            color: Theme.textPrimary
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontBodyLg
                                            font.weight: Font.DemiBold
                                            elide: Text.ElideRight
                                        }

                                        AppBadge {
                                            visible: addonCell.official
                                            text: qsTr("Official")
                                            fillColor: Theme.accentSoft
                                            labelColor: Theme.accentBright
                                            borderColor: "transparent"
                                            labelWeight: Font.DemiBold
                                            horizontalPadding: Theme.spaceSm
                                            Accessible.ignored: true
                                        }

                                        AppBadge {
                                            visible: addonCell.version.length > 0
                                            text: addonCell.version
                                            fillColor: Theme.overlay
                                            labelColor: Theme.textMuted
                                            borderColor: Theme.highContrast ? Theme.borderSubtle : "transparent"
                                            horizontalPadding: Theme.spaceSm
                                            Accessible.ignored: true
                                        }
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: addonCell.typesLabel
                                        textFormat: Text.PlainText
                                        color: Theme.textSecondary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        font.weight: Font.Medium
                                        elide: Text.ElideRight
                                    }
                                }
                            }

                            // Description
                            Text {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                visible: addonCell.description.length > 0
                                text: addonCell.description
                                textFormat: Text.PlainText
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                lineHeight: 1.35
                                wrapMode: Text.Wrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                            }

                            Item {
                                Layout.fillHeight: true
                                visible: addonCell.description.length === 0
                            }

                            // Hairline separator
                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: 1
                                color: Theme.settingsRowDivider
                            }

                            // Action bar
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spaceSm

                                AppButton {
                                    variant: addonCell.isInstalled ? (addonCard.confirmUninstallPending ? "danger" :
                                                                                                          "overlay") :
                                                                     "primary"
                                    buttonRadius: Theme.radiusPill
                                    enabled: addonCell.isInstalled ? (AddonsController.canMutateAddons &&
                                                                      !addonCell.protectedAddon) : (
                                                                         addonCell.configurationRequired
                                                                         ? addonCell.configurationUrl.length > 0 :
                                                                           AddonsController.canMutateAddons)
                                    activeFocusOnTab: addonCard.currentCard
                                    accessibleDescription: !addonCell.isInstalled && addonCell.configurationRequired
                                                           && addonCell.configurationUrl.length === 0 ? qsTr(
                                                                                                            "Configuration is required, but this addon's configuration URL is missing or untrusted, so it cannot be configured or installed.") :
                                                                                                        addonCell.isInstalled
                                                                                                        && addonCell.protectedAddon
                                                                                                        ? qsTr("This addon cannot be removed") :
                                                                                                          !AddonsController.canMutateAddons
                                                                                                          ? (AddonsController.addonsLocked
                                                                                                             ? qsTr("Add-ons are locked for this profile.") :
                                                                                                               qsTr("This profile cannot manage add-ons.")) :
                                                                                                            ""
                                    accessibleName: addonCell.isInstalled ? (addonCard.confirmUninstallPending ? qsTr(
                                                                                                                     "Confirm uninstall %1?").arg(
                                                                                                                     addonCell.name) :
                                                                                                                 qsTr("Uninstall %1").arg(
                                                                                                                     addonCell.name)) :
                                                                            (addonCell.configurationRequired ? qsTr(
                                                                                                                   "Configure %1").arg(
                                                                                                                   addonCell.name) :
                                                                                                               qsTr("Install %1").arg(
                                                                                                                   addonCell.name))
                                    trailingIconName: (!addonCell.isInstalled && addonCell.configurationRequired)
                                                      ? "external-link" : ""
                                    iconSize: Theme.iconSm
                                    text: {
                                        if (addonCell.isInstalled) {
                                            return addonCard.confirmUninstallPending ? qsTr("Confirm uninstall?") : qsTr(
                                                                                           "Uninstall");
                                        }
                                        if (addonCell.configurationRequired) {
                                            return qsTr("Configure");
                                        }
                                        return qsTr("Install");
                                    }
                                    onClicked: {
                                        if (addonCell.isInstalled) {
                                            if (addonCard.confirmUninstallPending) {
                                                uninstallConfirmTimer.stop();
                                                addonCard.confirmUninstallPending = false;
                                                A11y.reset(qsTr(
                                                               "%1 will be uninstalled. Press again within 5 seconds to confirm.").arg(
                                                               addonCell.name));
                                                AddonsController.uninstallAddon(addonCell.transportUrl);
                                                A11y.say(addonCard, qsTr("Uninstalled %1").arg(addonCell.name), false);
                                            } else {
                                                addonCard.confirmUninstallPending = true;
                                                uninstallConfirmTimer.restart();
                                                A11y.say(addonCard, qsTr(
                                                             "%1 will be uninstalled. Press again within 5 seconds to confirm.").arg(
                                                             addonCell.name), false);
                                            }
                                        } else if (addonCell.configurationRequired) {
                                            AddonsController.configureAddon(addonCell.configurationUrl);
                                        } else {
                                            addonsPageRoot.pendingInstallTransportUrl = addonCell.transportUrl;
                                            AddonsController.installAddon(addonCell.transportUrl);
                                            A11y.say(addonCard, qsTr("Installing %1").arg(addonCell.name), false);
                                        }
                                    }
                                }

                                AppIconButton {
                                    visible: addonCell.isInstalled && AddonsController.canMutateAddons
                                    iconName: "download"
                                    iconSize: Theme.iconLg
                                    buttonSize: Theme.touchTargetMin
                                    tooltipText: qsTr("Upgrade addon")
                                    activeFocusOnTab: addonCard.currentCard
                                    accessibleName: qsTr("Upgrade %1").arg(addonCell.name)
                                    onClicked: {
                                        AddonsController.upgradeAddon(addonCell.transportUrl);
                                        A11y.say(addonCard, qsTr("Upgrading %1").arg(addonCell.name), false);
                                    }
                                }

                                AppIconButton {
                                    visible: addonCell.configurable
                                    iconName: "settings"
                                    iconSize: Theme.iconLg
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: Theme.textOnAccent
                                    fillColor: Theme.successFill
                                    hoverColor: Theme.successFillHover
                                    pressedColor: Theme.successFillPressed
                                    tooltipText: qsTr("Configure")
                                    activeFocusOnTab: addonCard.currentCard
                                    accessibleName: !addonCell.isInstalled && addonCell.configurationRequired ? qsTr(
                                                                                                                    "Settings for %1").arg(
                                                                                                                    addonCell.name) :
                                                                                                                qsTr("Configure %1").arg(
                                                                                                                    addonCell.name)
                                    onClicked: AddonsController.configureAddon(addonCell.configurationUrl)
                                }

                                Item {
                                    Layout.fillWidth: true
                                }

                                AppIconButton {
                                    iconName: "share"
                                    iconSize: Theme.iconLg
                                    buttonSize: Theme.touchTargetMin
                                    tooltipText: qsTr("Share addon")
                                    activeFocusOnTab: addonCard.currentCard
                                    accessibleName: qsTr("Share %1").arg(addonCell.name)
                                    onClicked: {
                                        addonShareDialog.shareUrl = addonCell.transportUrl;
                                        addonShareDialog.titleText = qsTr("Share %1").arg(addonCell.name);
                                        addonShareDialog.open();
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Loading skeleton for community addons
            Item {
                anchors.fill: parent
                visible: addonsGridView.count === 0 && AddonsController.activeSource === "Community"
                         && AddonsController.communityLoading
                clip: true
                Accessible.role: Accessible.ProgressBar
                Accessible.name: qsTr("Loading community addons...")

                Grid {
                    id: addonsSkeletonGrid

                    readonly property int cols: Math.max(1, Math.floor((parent.width + Theme.spaceLg) / (340
                                                                                                         + Theme.spaceLg)))
                    readonly property int cellWidth: Math.floor((parent.width - (cols - 1) * Theme.spaceLg) / cols)

                    anchors.left: parent.left
                    anchors.top: parent.top
                    columns: addonsSkeletonGrid.cols
                    columnSpacing: Theme.spaceLg
                    rowSpacing: Theme.spaceLg

                    Repeater {
                        model: 9

                        delegate: SkeletonBlock {
                            required property int index

                            width: addonsSkeletonGrid.cellWidth
                            height: 156
                            radius: Theme.radiusLg
                        }
                    }
                }
            }

            // Empty placeholder
            PageState {
                anchors.centerIn: parent
                visible: addonsGridView.count === 0 && !(AddonsController.activeSource === "Community"
                                                         && AddonsController.communityLoading)
                title: qsTr("No addons found")
                description: AddonsController.searchQuery.length > 0 ? qsTr(
                                                                           "Try clearing your search or switching filters.") :
                                                                       ""
                iconName: "addons-outline"
                announceOnShow: true
            }
        }
    }

    ShareDialog {
        id: addonShareDialog

        useCustomHandlers: true
        onCopyRequested: addonShareDialog.copySucceeded = AddonsController.shareAddon(addonShareDialog.shareUrl)
        onSocialShareRequested: platform => AddonsController.shareSocial(platform, addonShareDialog.shareUrl)
    }
}
