pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: downloadsPageRoot

    property string pendingRemoveId: ""
    property bool pendingRemoveBulk: false
    property string pendingRemoveTitle: ""

    readonly property bool hasAnyDownloads: DownloadsController.titlesModel.count > 0

    function openSingleRemoveConfirm(downloadId: string, label: string): void {
        downloadsPageRoot.pendingRemoveId = downloadId;
        downloadsPageRoot.pendingRemoveBulk = false;
        downloadsPageRoot.pendingRemoveTitle = label;
        confirmRemovePopup.open();
    }

    function openBulkRemoveConfirm(): void {
        if (DownloadsController.selectedCount <= 0) {
            return;
        }
        downloadsPageRoot.pendingRemoveId = "";
        downloadsPageRoot.pendingRemoveBulk = true;
        downloadsPageRoot.pendingRemoveTitle = qsTr("%1 selected downloads").arg(DownloadsController.selectedCount);
        confirmRemovePopup.open();
    }

    function padTwo(value: int): string {
        return value < 10 ? "0" + value : "" + value;
    }

    function statusDisplayLabel(status: string): string {
        if (status === "running") {
            return qsTr("Downloading");
        }
        if (status === "paused") {
            return qsTr("Paused");
        }
        if (status === "error") {
            return qsTr("Error");
        }
        if (status === "finished") {
            return qsTr("Ready offline");
        }
        return status;
    }

    onVisibleChanged: {
        if (visible) {
            DownloadsController.refresh();
            A11y.say(downloadsPageRoot, qsTr("Downloads page"), false);
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceXl
        anchors.rightMargin: Theme.spaceXl
        anchors.topMargin: Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceLg

        // Header bar with storage summary and global controls
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceXxs

                Text {
                    text: qsTr("Downloads")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontH1
                    font.weight: Font.DemiBold
                    Accessible.role: Accessible.Heading
                }

                Text {
                    visible: DownloadsController.loaded && !DownloadsController.serverMismatch
                    text: {
                        const used = DownloadsController.formatBytes(DownloadsController.mediaBytes
                                                                     + DownloadsController.assetBytes);
                        let summary = qsTr("%1 used").arg(used);
                        if (DownloadsController.availableKnown) {
                            summary = qsTr("%1 · %2 free").arg(summary).arg(DownloadsController.formatBytes(
                                                                                DownloadsController.availableBytes));
                        }
                        if (DownloadsController.reservedBytes > 0) {
                            summary = qsTr("%1 · %2 reserved").arg(summary).arg(DownloadsController.formatBytes(
                                                                                    DownloadsController.reservedBytes));
                        }
                        if (DownloadsController.activeCount > 0) {
                            summary = DownloadsController.totalSpeedBytesPerSec > 0 ? qsTr("%1 · %2 active (%3)").arg(
                                                                                          summary).arg(
                                                                                          DownloadsController.activeCount).arg(
                                                                                          DownloadsController.formatSpeed(
                                                                                              DownloadsController.totalSpeedBytesPerSec)) :
                                                                                      qsTr("%1 · %2 active").arg(
                                                                                          summary).arg(
                                                                                          DownloadsController.activeCount);
                        }
                        if (!DownloadsController.driveAvailable) {
                            summary = qsTr("%1 · Drive unavailable").arg(summary);
                        }
                        return summary;
                    }
                    color: DownloadsController.driveAvailable ? Theme.textSecondary : Theme.warning
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    wrapMode: Text.WordWrap
                }
            }

            AppButton {
                visible: downloadsPageRoot.hasAnyDownloads && !DownloadsController.serverMismatch &&
                         !DownloadsController.selectionMode
                variant: "secondary"
                buttonRadius: Theme.radiusPill
                text: qsTr("Pause all")
                enabled: DownloadsController.activeCount > 0
                onClicked: DownloadsController.pauseAll()
            }

            AppButton {
                visible: downloadsPageRoot.hasAnyDownloads && !DownloadsController.serverMismatch &&
                         !DownloadsController.selectionMode
                variant: "secondary"
                buttonRadius: Theme.radiusPill
                text: qsTr("Resume all")
                onClicked: DownloadsController.resumeAll()
            }

            AppButton {
                visible: downloadsPageRoot.hasAnyDownloads && !DownloadsController.serverMismatch
                variant: DownloadsController.selectionMode ? "primary" : "secondary"
                buttonRadius: Theme.radiusPill
                text: DownloadsController.selectionMode ? qsTr("Done") : qsTr("Select")
                onClicked: DownloadsController.toggleSelectionMode()
            }

            AppIconButton {
                iconName: "episodes"
                tooltipText: qsTr("Refresh downloads")
                accessibleName: qsTr("Refresh downloads")
                onClicked: DownloadsController.refresh()
            }
        }

        // Offline notice
        Rectangle {
            visible: !DownloadsController.isOnline
            Layout.fillWidth: true
            implicitHeight: offlineNoticeRow.implicitHeight + Theme.spaceMd * 2
            radius: Theme.radiusMd
            color: Theme.overlay
            border.color: Theme.warningBorder
            border.width: Theme.borderWidth

            RowLayout {
                id: offlineNoticeRow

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
                    text: qsTr("Offline mode — saved titles remain playable.")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    wrapMode: Text.WordWrap
                }
            }
        }

        // Bulk selection bar
        Rectangle {
            visible: DownloadsController.selectionMode && downloadsPageRoot.hasAnyDownloads
            Layout.fillWidth: true
            implicitHeight: selectionBarRow.implicitHeight + Theme.spaceSm * 2
            radius: Theme.radiusMd
            color: Theme.surface
            border.color: Theme.borderSubtle
            border.width: Theme.borderWidth

            RowLayout {
                id: selectionBarRow

                anchors.fill: parent
                anchors.margins: Theme.spaceSm
                spacing: Theme.spaceMd

                Text {
                    Layout.fillWidth: true
                    text: qsTr("%1 selected").arg(DownloadsController.selectedCount)
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    font.weight: Font.Medium
                }

                AppButton {
                    variant: "secondary"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Select all")
                    onClicked: DownloadsController.selectAll()
                }

                AppButton {
                    variant: "secondary"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Clear")
                    enabled: DownloadsController.selectedCount > 0
                    onClicked: DownloadsController.clearSelection()
                }

                AppButton {
                    variant: "danger"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Remove selected")
                    enabled: DownloadsController.selectedCount > 0
                    onClicked: downloadsPageRoot.openBulkRemoveConfirm()
                }
            }
        }

        // Main content states in strict precedence order:
        // server mismatch -> failed -> loading -> empty -> titles list
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            // 1. Server mismatch
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - Theme.spaceXl * 2, Theme.dialogWidthLg)
                visible: DownloadsController.serverMismatch
                spacing: Theme.spaceMd

                AppIcon {
                    Layout.alignment: Qt.AlignHCenter
                    iconName: "warning"
                    iconSize: Theme.icon4xl
                    tintColor: Theme.warning
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: qsTr("Downloads are stored on the local server")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontH2
                    font.weight: Font.DemiBold
                    wrapMode: Text.WordWrap
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: qsTr(
                              "You are currently using a remote streaming server. Switch back to the built-in local server to view and manage offline downloads.")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    wrapMode: Text.WordWrap
                }

                AppButton {
                    Layout.alignment: Qt.AlignHCenter
                    variant: "primary"
                    text: qsTr("Switch to local server")
                    onClicked: DownloadsController.switchToLocalServer()
                }
            }

            // 2. Service error
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - Theme.spaceXl * 2, Theme.dialogWidthLg)
                visible: !DownloadsController.serverMismatch && DownloadsController.failed
                spacing: Theme.spaceMd

                AppIcon {
                    Layout.alignment: Qt.AlignHCenter
                    iconName: "warning"
                    iconSize: Theme.icon4xl
                    tintColor: Theme.danger
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: qsTr("Could not load downloads")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontH2
                    font.weight: Font.DemiBold
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: qsTr("Check that the local downloads folder is accessible and try again.")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    wrapMode: Text.WordWrap
                }

                AppButton {
                    Layout.alignment: Qt.AlignHCenter
                    variant: "primary"
                    text: qsTr("Retry")
                    onClicked: DownloadsController.refresh()
                }
            }

            // 3. Loading
            ColumnLayout {
                anchors.centerIn: parent
                visible: !DownloadsController.serverMismatch && !DownloadsController.failed &&
                         !DownloadsController.loaded
                spacing: Theme.spaceMd

                AppBusyIndicator {
                    Layout.alignment: Qt.AlignHCenter
                    implicitWidth: 32
                    implicitHeight: 32
                    accessibleLabel: qsTr("Loading downloads")
                }

                Text {
                    Layout.alignment: Qt.AlignHCenter
                    text: qsTr("Loading downloads...")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                }
            }

            // 4. Empty
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - Theme.spaceXl * 2, Theme.dialogWidthLg)
                visible: !DownloadsController.serverMismatch && !DownloadsController.failed
                         && DownloadsController.loaded && !downloadsPageRoot.hasAnyDownloads
                spacing: Theme.spaceMd

                AppIcon {
                    Layout.alignment: Qt.AlignHCenter
                    iconName: "download"
                    iconSize: Theme.icon5xl
                    tintColor: Theme.textMuted
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: qsTr("No downloads yet")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontH2
                    font.weight: Font.DemiBold
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: DownloadsController.canAdd ? qsTr(
                                                           "Open any movie or show and choose Download on a stream to save it for offline viewing.") :
                                                       qsTr("A Stremio Supporter subscription is required to start new downloads. Existing downloads remain playable here even after a subscription ends.")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    lineHeight: Theme.lineHeightBody
                    wrapMode: Text.WordWrap
                }
            }

            // 5. Grouped title cards
            ListView {
                id: titlesList

                anchors.fill: parent
                visible: !DownloadsController.serverMismatch && !DownloadsController.failed
                         && DownloadsController.loaded && downloadsPageRoot.hasAnyDownloads
                spacing: Theme.spaceLg
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                model: DownloadsController.titlesModel
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Downloaded titles")

                T.ScrollBar.vertical: AppScrollBar {
                    id: downloadsScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: titlesList
                    verticalScrollBar: downloadsScrollBar
                }

                delegate: Rectangle {
                    id: titleCard

                    required property string titleKey
                    required property string metaId
                    required property string mediaType
                    required property string title
                    required property string posterSource
                    required property bool isOwnProfile
                    required property bool isIndividualFiles
                    required property double totalBytes
                    required property double downloadedBytes
                    required property string aggregateStatus
                    required property double aggregateProgress
                    required property int finishedCount
                    required property downloadItemList items

                    width: titlesList.width
                    implicitHeight: titleCardColumn.implicitHeight + Theme.spaceLg * 2
                    radius: Theme.radiusLg
                    color: Theme.surface
                    border.color: Theme.borderSubtle
                    border.width: Theme.borderWidth

                    ColumnLayout {
                        id: titleCardColumn

                        anchors.fill: parent
                        anchors.margins: Theme.spaceLg
                        spacing: Theme.spaceMd

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceMd

                            Rectangle {
                                Layout.preferredWidth: Math.round(56 * Theme.uiScale)
                                Layout.preferredHeight: Math.round(84 * Theme.uiScale)
                                radius: Theme.radiusSm
                                color: Theme.controlBackground
                                clip: true
                                Accessible.ignored: true

                                Image {
                                    anchors.fill: parent
                                    visible: titleCard.posterSource.length > 0 && status === Image.Ready
                                    source: titleCard.posterSource
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    Accessible.ignored: true
                                }

                                AppIcon {
                                    anchors.centerIn: parent
                                    visible: titleCard.posterSource.length === 0
                                    iconName: "download"
                                    iconSize: Theme.iconXl
                                    tintColor: Theme.textMuted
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
                                        text: titleCard.title
                                        textFormat: Text.PlainText
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontH2
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }

                                    AppBadge {
                                        visible: !titleCard.isOwnProfile
                                        text: qsTr("Other profile")
                                        fillColor: Theme.overlay
                                        labelColor: Theme.textSecondary
                                        badgeRadius: Theme.radiusPill
                                    }

                                    AppBadge {
                                        text: downloadsPageRoot.statusDisplayLabel(titleCard.aggregateStatus)
                                        fillColor: titleCard.aggregateStatus === "finished" ? Theme.successFill : (
                                                                                                  titleCard.aggregateStatus
                                                                                                  === "error"
                                                                                                  ? Theme.dangerFill : (
                                                                                                        titleCard.aggregateStatus
                                                                                                        === "running"
                                                                                                        ? Theme.accentSoft :
                                                                                                          Theme.overlay))
                                        labelColor: titleCard.aggregateStatus === "finished" ? Theme.textOnAccent : (
                                                                                                   titleCard.aggregateStatus
                                                                                                   === "error"
                                                                                                   ? Theme.textOnAccent :
                                                                                                     (titleCard.aggregateStatus
                                                                                                      === "running"
                                                                                                      ? Theme.accentBright :
                                                                                                        Theme.textSecondary))
                                        badgeRadius: Theme.radiusPill
                                    }
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: {
                                        const countText = titleCard.items.count === 1 ? qsTr("1 item") : qsTr(
                                                                                            "%1 items (%2 ready)").arg(
                                                                                            titleCard.items.count).arg(
                                                                                            titleCard.finishedCount);
                                        const sizeText = titleCard.totalBytes > 0 ? qsTr("%1 / %2").arg(
                                                                                        DownloadsController.formatBytes(
                                                                                            titleCard.downloadedBytes)).arg(
                                                                                        DownloadsController.formatBytes(
                                                                                            titleCard.totalBytes)) :
                                                                                    DownloadsController.formatBytes(
                                                                                        titleCard.downloadedBytes);
                                        return qsTr("%1 · %2").arg(countText).arg(sizeText);
                                    }
                                    color: Theme.textSecondary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontCaption
                                }

                                // Group progress bar when unfinished
                                Rectangle {
                                    visible: titleCard.aggregateStatus !== "finished"
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 6
                                    Layout.topMargin: Theme.spaceXxs
                                    radius: 3
                                    color: Theme.controlBackground
                                    Accessible.ignored: true

                                    Rectangle {
                                        height: parent.height
                                        width: Math.max(0, Math.min(parent.width, parent.width * (
                                                                        titleCard.aggregateProgress / 100.0)))
                                        radius: 3
                                        color: titleCard.aggregateStatus === "error" ? Theme.danger : Theme.accent
                                    }
                                }
                            }

                            AppButton {
                                visible: titleCard.aggregateStatus !== "finished" && !DownloadsController.selectionMode
                                variant: "secondary"
                                buttonRadius: Theme.radiusPill
                                text: titleCard.aggregateStatus === "running" ? qsTr("Pause") : qsTr("Resume")
                                onClicked: DownloadsController.toggleTitle(titleCard.titleKey)
                            }
                        }

                        // Individual item / episode rows
                        Repeater {
                            model: titleCard.items.count

                            delegate: Rectangle {
                                id: itemRow

                                required property int index
                                readonly property downloadItemEntry entry: titleCard.items.itemAt(index)
                                readonly property string reasonText: DownloadsController.queueReasonLabel(
                                                                         itemRow.entry.queueReason)
                                readonly property bool itemSelected: DownloadsController.isSelected(itemRow.entry.id)
                                readonly property string displayTitle: {
                                    if (itemRow.entry.season > 0 || itemRow.entry.episode > 0) {
                                        const epCode = qsTr("S%1E%2").arg(downloadsPageRoot.padTwo(
                                                                              itemRow.entry.season)).arg(
                                                  downloadsPageRoot.padTwo(itemRow.entry.episode));
                                        return itemRow.entry.episodeTitle.length > 0 ? qsTr("%1 · %2").arg(epCode).arg(
                                                                                           itemRow.entry.episodeTitle) :
                                                                                       epCode;
                                    }
                                    if (itemRow.entry.fileName.length > 0 && titleCard.isIndividualFiles) {
                                        return itemRow.entry.fileName;
                                    }
                                    return itemRow.entry.title.length > 0 ? itemRow.entry.title :
                                                                            itemRow.entry.fileName;
                                }

                                Layout.fillWidth: true
                                implicitHeight: itemRowLayout.implicitHeight + Theme.spaceMd * 2
                                radius: Theme.radiusMd
                                color: itemRow.itemSelected ? Theme.accentSoft : Theme.overlay
                                border.color: itemRow.itemSelected ? Theme.accent : "transparent"
                                border.width: itemRow.itemSelected ? Theme.borderWidth : 0

                                RowLayout {
                                    id: itemRowLayout

                                    anchors.fill: parent
                                    anchors.margins: Theme.spaceMd
                                    spacing: Theme.spaceMd

                                    AppCheckBox {
                                        visible: DownloadsController.selectionMode
                                        checked: itemRow.itemSelected
                                        Accessible.name: qsTr("Select %1").arg(itemRow.displayTitle)
                                        onToggled: DownloadsController.toggleSelected(itemRow.entry.id)
                                    }

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: Theme.spaceXxs

                                        Text {
                                            Layout.fillWidth: true
                                            text: itemRow.displayTitle
                                            textFormat: Text.PlainText
                                            color: Theme.textPrimary
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontBody
                                            font.weight: Font.Medium
                                            elide: Text.ElideRight
                                        }

                                        Text {
                                            Layout.fillWidth: true
                                            text: {
                                                let out = "";
                                                if (itemRow.entry.status === "running") {
                                                    out = itemRow.entry.totalBytes > 0 ? qsTr("%1% (%2 / %3)").arg(Math.round(
                                                                                                                       itemRow.entry.progress)).arg(
                                                                                             DownloadsController.formatBytes(
                                                                                                 itemRow.entry.downloadedBytes)).arg(
                                                                                             DownloadsController.formatBytes(
                                                                                                 itemRow.entry.totalBytes)) :
                                                                                         DownloadsController.formatBytes(
                                                                                             itemRow.entry.downloadedBytes);
                                                    if (itemRow.entry.speedBytesPerSec > 0) {
                                                        out = qsTr("%1 · %2").arg(out).arg(
                                                                    DownloadsController.formatSpeed(
                                                                        itemRow.entry.speedBytesPerSec));
                                                    }
                                                } else if (itemRow.entry.status === "finished") {
                                                    out = DownloadsController.formatBytes(itemRow.entry.totalBytes > 0
                                                                                          ? itemRow.entry.totalBytes :
                                                                                            itemRow.entry.downloadedBytes);
                                                    if (itemRow.entry.watched) {
                                                        out = qsTr("%1 · %2").arg(out).arg(qsTr("Watched"));
                                                    } else if (itemRow.entry.playbackProgress > 0.01) {
                                                        out = qsTr("%1 · %2% watched").arg(out).arg(Math.round(
                                                                                                        itemRow.entry.playbackProgress
                                                                                                        * 100));
                                                    }
                                                } else {
                                                    out = downloadsPageRoot.statusDisplayLabel(itemRow.entry.status);
                                                    if (itemRow.entry.totalBytes > 0) {
                                                        out = qsTr("%1 · %2%").arg(out).arg(Math.round(
                                                                                                itemRow.entry.progress));
                                                    }
                                                }
                                                if (itemRow.reasonText.length > 0) {
                                                    out = qsTr("%1 · %2").arg(out).arg(itemRow.reasonText);
                                                }
                                                return out;
                                            }
                                            color: itemRow.entry.status === "error" ? Theme.danger : Theme.textSecondary
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontCaption
                                            wrapMode: Text.WordWrap
                                        }

                                        Text {
                                            visible: itemRow.entry.error.length > 0
                                            Layout.fillWidth: true
                                            text: itemRow.entry.error
                                            textFormat: Text.PlainText
                                            color: Theme.danger
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontMicro
                                            wrapMode: Text.WordWrap
                                        }

                                        // Offline audio/subtitle track availability badges
                                        Flow {
                                            Layout.fillWidth: true
                                            visible: itemRow.entry.status === "finished" && (
                                                         itemRow.entry.audioLanguages.length > 0
                                                         || itemRow.entry.subtitleLanguages.length > 0
                                                         || itemRow.entry.missingPreferredAudio
                                                         || itemRow.entry.missingPreferredSubtitle
                                                         || itemRow.entry.failedAssetCount > 0)
                                            spacing: Theme.spaceXs

                                            AppBadge {
                                                visible: itemRow.entry.audioLanguages.length > 0
                                                text: qsTr("Audio: %1").arg(itemRow.entry.audioLanguages.join(", "))
                                                fillColor: Theme.controlBackground
                                                labelColor: Theme.textSecondary
                                                badgeRadius: Theme.radiusPill
                                            }

                                            AppBadge {
                                                visible: itemRow.entry.subtitleLanguages.length > 0
                                                text: qsTr("Subs: %1").arg(itemRow.entry.subtitleLanguages.join(", "))
                                                fillColor: Theme.controlBackground
                                                labelColor: Theme.textSecondary
                                                badgeRadius: Theme.radiusPill
                                            }

                                            AppBadge {
                                                visible: itemRow.entry.missingPreferredAudio
                                                text: qsTr("Preferred audio missing offline")
                                                fillColor: Theme.warningBorder
                                                labelColor: Theme.warning
                                                badgeRadius: Theme.radiusPill
                                            }

                                            AppBadge {
                                                visible: itemRow.entry.missingPreferredSubtitle
                                                text: qsTr("Preferred subtitles missing offline")
                                                fillColor: Theme.warningBorder
                                                labelColor: Theme.warning
                                                badgeRadius: Theme.radiusPill
                                            }
                                        }

                                        Rectangle {
                                            visible: itemRow.entry.status === "running" || itemRow.entry.status
                                                     === "paused"
                                            Layout.fillWidth: true
                                            Layout.preferredHeight: 4
                                            Layout.topMargin: Theme.spaceXxs
                                            radius: 2
                                            color: Theme.controlBackground
                                            clip: true
                                            Accessible.ignored: true

                                            Rectangle {
                                                height: parent.height
                                                radius: 2
                                                color: itemRow.entry.status === "running" ? Theme.accent :
                                                                                            Theme.textMuted
                                                width: itemRow.entry.totalBytes > 0 ? Math.max(0, Math.min(parent.width,
                                                                                                           parent.width
                                                                                                           * (itemRow.entry.progress
                                                                                                              / 100.0))) :
                                                                                      parent.width * 0.35
                                            }
                                        }
                                    }

                                    AppButton {
                                        visible: !DownloadsController.selectionMode && itemRow.entry.failedAssetCount
                                                 > 0
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Retry subtitles")
                                        onClicked: DownloadsController.retryMissingAssets(itemRow.entry.id)
                                    }

                                    AppIconButton {
                                        visible: !DownloadsController.selectionMode && itemRow.entry.canPlay
                                        iconName: "play"
                                        fillColor: Theme.accent
                                        iconColor: Theme.textOnAccent
                                        tooltipText: qsTr("Play offline")
                                        accessibleName: qsTr("Play %1 offline").arg(itemRow.displayTitle)
                                        onClicked: DownloadsController.play(itemRow.entry.id)
                                    }

                                    AppIconButton {
                                        visible: !DownloadsController.selectionMode && itemRow.entry.status
                                                 === "running"
                                        iconName: "pause"
                                        tooltipText: qsTr("Pause")
                                        accessibleName: qsTr("Pause %1").arg(itemRow.displayTitle)
                                        onClicked: DownloadsController.pause(itemRow.entry.id)
                                    }

                                    AppIconButton {
                                        visible: !DownloadsController.selectionMode && (itemRow.entry.status
                                                                                        === "paused"
                                                                                        || itemRow.entry.status
                                                                                        === "error")
                                        iconName: "play"
                                        tooltipText: itemRow.entry.status === "error" ? qsTr("Retry") : qsTr("Resume")
                                        accessibleName: itemRow.entry.status === "error" ? qsTr("Retry %1").arg(
                                                                                               itemRow.displayTitle) :
                                                                                           qsTr("Resume %1").arg(
                                                                                               itemRow.displayTitle)
                                        onClicked: DownloadsController.resume(itemRow.entry.id)
                                    }

                                    AppIconButton {
                                        visible: !DownloadsController.selectionMode
                                        iconName: "remove-from-library"
                                        hoverColor: Theme.danger
                                        tooltipText: qsTr("Delete download")
                                        accessibleName: qsTr("Delete %1").arg(itemRow.displayTitle)
                                        onClicked: downloadsPageRoot.openSingleRemoveConfirm(itemRow.entry.id,
                                                                                             itemRow.displayTitle)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Confirmed single or bulk deletion dialog
    T.Popup {
        id: confirmRemovePopup

        parent: downloadsPageRoot
        anchors.centerIn: parent
        width: Math.min(downloadsPageRoot.width - Theme.spaceXl * 2, Theme.dialogWidthSm)
        padding: Theme.spaceLg
        modal: true
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: qsTr("Remove download?")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
            }

            Text {
                Layout.fillWidth: true
                text: qsTr("Delete \"%1\" and its saved offline files from this device?").arg(
                          downloadsPageRoot.pendingRemoveTitle)
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                wrapMode: Text.WordWrap
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    variant: "secondary"
                    text: qsTr("Cancel")
                    onClicked: confirmRemovePopup.close()
                }

                AppButton {
                    variant: "danger"
                    text: qsTr("Delete")
                    onClicked: {
                        confirmRemovePopup.close();
                        if (downloadsPageRoot.pendingRemoveBulk) {
                            DownloadsController.removeSelected();
                        } else {
                            DownloadsController.remove(downloadsPageRoot.pendingRemoveId);
                        }
                    }
                }
            }
        }
    }
}
