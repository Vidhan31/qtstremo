pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: spotlightDialogRoot

    property bool pendingSelectionAnnouncement: false
    property int selectedCountBeforeToggle: -1
    property string searchQuery: ""
    property int modelVersion: 0

    readonly property BoardCatalogListModel catalogsModel: SettingsController.boardCatalogsModel
    readonly property list<int> selectedRowIndices: {
        void (spotlightDialogRoot.modelVersion);
        return spotlightDialogRoot.catalogsModel ? spotlightDialogRoot.catalogsModel.selectedRows() : [];
    }
    readonly property list<string> addonGroupKeys: {
        void (spotlightDialogRoot.modelVersion);
        return spotlightDialogRoot.catalogsModel ? spotlightDialogRoot.catalogsModel.groupKeys(
                                                       spotlightDialogRoot.searchQuery) : [];
    }
    readonly property int visibleCatalogCount: {
        void (spotlightDialogRoot.modelVersion);
        return spotlightDialogRoot.catalogsModel ? spotlightDialogRoot.catalogsModel.countMatching(
                                                       spotlightDialogRoot.searchQuery) : 0;
    }

    readonly property int gridColumns: catalogsFlickable.width >= Math.round(620 * Theme.uiScale) ? 3 : (
                                                                                                        catalogsFlickable.width
                                                                                                        >= Math.round(
                                                                                                            400 * Theme.uiScale)
                                                                                                        ? 2 : 1)
    readonly property int cardSpacing: Theme.spaceMd
    readonly property int cardRowSpacing: Theme.spaceLg
    readonly property int catalogsScrollBarReserve: catalogsScrollBar.visible ? Math.round(14 * Theme.uiScale) : 0
    readonly property int availableGridWidth: Math.max(0, catalogsFlickable.width - catalogsScrollBarReserve)
    readonly property int cardWidth: Math.max(120, Math.floor((availableGridWidth - cardSpacing * (gridColumns - 1))
                                                              / gridColumns))
    readonly property int cardImageHeight: Math.round(cardWidth * 9 / 16)
    readonly property int cardMetaHeight: Math.round(22 * Theme.uiScale)
    readonly property int cardHeight: cardImageHeight + Theme.spaceXs + cardMetaHeight
    readonly property int badgeSize: Math.round(24 * Theme.uiScale)
    readonly property int chipBadgeSize: Math.round(20 * Theme.uiScale)
    readonly property int chipHeight: Math.round(32 * Theme.uiScale)

    titleText: qsTr("Spotlight catalogs")
    firstFocusItem: searchField.textInputItem
    firstTrapItem: closeSpotlightButton
    lastTrapItem: searchField.textInputItem
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(Math.round(920 * Theme.uiScale), parent ? parent.width - Theme.spaceXl * 2 : Math.round(920
                                                                                                            * Theme.uiScale))
    height: Math.min(Theme.dialogHeightXl, parent ? parent.height - Theme.spaceXl * 2 : Theme.dialogHeightXl)
    padding: Theme.spaceXl

    function toggleCatalog(addonBase: string, catalogType: string, catalogId: string): void {
        spotlightDialogRoot.selectedCountBeforeToggle = SettingsController.boardSpotlightSelectedCount;
        spotlightDialogRoot.pendingSelectionAnnouncement = true;
        SettingsController.toggleBoardSpotlightCatalog(addonBase, catalogType, catalogId);
    }

    Component.onCompleted: {
        searchField.setInputKeyNavigationTab(closeSpotlightButton);
        searchField.setInputKeyNavigationBacktab(resetCatalogsButton);
    }

    Timer {
        id: refreshTimer

        interval: 0
        repeat: false
        onTriggered: spotlightDialogRoot.modelVersion += 1
    }

    Connections {
        target: spotlightDialogRoot

        function onOpened(): void {
            spotlightDialogRoot.searchQuery = "";
            searchField.text = "";
            SettingsController.loadBoardCatalogs(true);
            spotlightDialogRoot.modelVersion += 1;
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
            refreshTimer.restart();
        }
    }

    Connections {
        target: spotlightDialogRoot.catalogsModel

        function onRowsInserted(): void {
            refreshTimer.restart();
        }

        function onRowsRemoved(): void {
            refreshTimer.restart();
        }

        function onRowsMoved(): void {
            refreshTimer.restart();
        }

        function onModelReset(): void {
            refreshTimer.restart();
        }

        function onDataChanged(): void {
            refreshTimer.restart();
        }
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: spotlightDialogRoot.titleText
        spacing: Theme.spaceMd

        // Header: title on left, "Use default" + close button on right
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: qsTr("Spotlight catalogs")
                textFormat: Text.PlainText
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                elide: Text.ElideRight
                Accessible.ignored: true
            }

            AppButton {
                id: resetCatalogsButton

                objectName: "spotlightResetCatalogsButton"
                variant: "secondary"
                buttonRadius: Theme.radiusPill
                implicitHeight: Math.max(Theme.touchTargetMin - 4, Math.round(34 * Theme.uiScale))
                leftPadding: Theme.spaceMd
                rightPadding: Theme.spaceMd
                fontPixelSize: Theme.fontCaption
                enabled: SettingsController.boardSpotlightHasCustomCatalogs
                text: qsTr("Use default")
                onClicked: SettingsController.resetBoardSpotlightCatalogs()
            }

            AppIconButton {
                id: closeSpotlightButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close")
                onClicked: spotlightDialogRoot.close()
            }
        }

        // Subtitle + search pill
        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceLg

            Text {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: qsTr(
                          "Pick up to %1 catalogs for the top of your Board. They take turns, up to 6 titles with artwork.").arg(
                          SettingsController.boardSpotlightMaxCatalogs)
                textFormat: Text.PlainText
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.WordWrap
            }

            AppTextField {
                id: searchField

                Layout.preferredWidth: Math.min(Math.round(250 * Theme.uiScale), Math.round(spotlightDialogRoot.width
                                                                                            * 0.36))
                Layout.alignment: Qt.AlignVCenter
                pill: true
                searchEdit: true
                clearable: true
                leadingIcon: "search"
                placeholderText: qsTr("Search catalogs")
                accessibleName: qsTr("Search catalogs")
                onTextEditedByUser: function (value: string): void {
                    spotlightDialogRoot.searchQuery = value;
                }
                onCleared: {
                    spotlightDialogRoot.searchQuery = "";
                }
            }
        }

        // Selected catalogs chips + count
        RowLayout {
            Layout.fillWidth: true
            Layout.minimumHeight: spotlightDialogRoot.chipHeight
            spacing: Theme.spaceMd

            Flow {
                id: chipsFlow

                Layout.fillWidth: true
                Layout.preferredHeight: chipsFlow.implicitHeight
                spacing: Theme.spaceSm

                Repeater {
                    model: spotlightDialogRoot.selectedRowIndices

                    delegate: T.AbstractButton {
                        id: selectedChip

                        required property int modelData

                        readonly property int catalogRow: selectedChip.modelData
                        readonly property string catalogId: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.catalogIdAt(selectedChip.catalogRow);
                        }
                        readonly property string catalogType: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.catalogTypeAt(selectedChip.catalogRow);
                        }
                        readonly property string addonBase: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.addonBaseAt(selectedChip.catalogRow);
                        }
                        readonly property string displayTitle: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.displayTitleAt(selectedChip.catalogRow);
                        }
                        readonly property int selectedIndex: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.selectedIndexAt(selectedChip.catalogRow);
                        }
                        readonly property bool lastSelected: SettingsController.boardSpotlightSelectedCount <= 1

                        width: chipRow.implicitWidth + selectedChip.leftPadding + selectedChip.rightPadding
                        height: spotlightDialogRoot.chipHeight
                        enabled: !selectedChip.lastSelected
                        leftPadding: Theme.spaceXs
                        rightPadding: Theme.spaceSm
                        topPadding: 0
                        bottomPadding: 0
                        focusPolicy: Qt.StrongFocus
                        Accessible.role: Accessible.Button
                        Accessible.name: selectedChip.lastSelected ? qsTr(
                                                                         "%1 (at least one catalog must stay selected)").arg(
                                                                         selectedChip.displayTitle) : qsTr(
                                                                         "Remove %1").arg(selectedChip.displayTitle)
                        onClicked: {
                            spotlightDialogRoot.toggleCatalog(selectedChip.addonBase, selectedChip.catalogType,
                                                              selectedChip.catalogId);
                        }

                        background: Rectangle {
                            radius: Theme.radiusPill
                            color: selectedChip.hovered && selectedChip.enabled ? Theme.settingsControlHover :
                                                                                  Theme.settingsControlBackground
                            border.color: selectedChip.visualFocus ? Theme.focusRingColor : (Theme.highContrast
                                                                                             ? Theme.borderSubtle :
                                                                                               Theme.settingsCardBorder)
                            border.width: selectedChip.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                        }

                        contentItem: Item {
                            Row {
                                id: chipRow

                                anchors.centerIn: parent
                                spacing: Theme.spaceXs

                                Rectangle {
                                    width: spotlightDialogRoot.chipBadgeSize
                                    height: spotlightDialogRoot.chipBadgeSize
                                    anchors.verticalCenter: parent.verticalCenter
                                    radius: Theme.radiusPill
                                    color: Theme.accent

                                    Text {
                                        anchors.centerIn: parent
                                        text: qsTr("%1").arg(selectedChip.selectedIndex + 1)
                                        textFormat: Text.PlainText
                                        color: Theme.textOnAccent
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                        font.weight: Font.Bold
                                    }
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.min(implicitWidth, Math.round(220 * Theme.uiScale))
                                    text: selectedChip.displayTitle
                                    textFormat: Text.PlainText
                                    color: selectedChip.lastSelected ? Theme.textSecondary : Theme.textPrimary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontCaption
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }

                                AppIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    visible: !selectedChip.lastSelected
                                    iconName: "close"
                                    iconSize: Theme.iconXs
                                    tintColor: selectedChip.hovered ? Theme.textPrimary : Theme.textMuted
                                }
                            }
                        }
                    }
                }
            }

            Text {
                Layout.alignment: Qt.AlignVCenter | Qt.AlignRight
                text: qsTr("%1 of %2").arg(SettingsController.boardSpotlightSelectedCount).arg(
                          SettingsController.boardSpotlightMaxCatalogs)
                textFormat: Text.PlainText
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                font.weight: Font.Medium
            }
        }

        PageState {
            visible: spotlightDialogRoot.catalogsModel.count === 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            iconName: "addons-outline"
            title: qsTr("No Board catalogs available")
        }

        PageState {
            visible: spotlightDialogRoot.catalogsModel.count > 0 && spotlightDialogRoot.visibleCatalogCount === 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            iconName: "search"
            title: qsTr("No matching catalogs")
        }

        Flickable {
            id: catalogsFlickable

            visible: spotlightDialogRoot.catalogsModel.count > 0 && spotlightDialogRoot.visibleCatalogCount > 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentWidth: width
            contentHeight: groupsColumn.height + Theme.spaceMd
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            Accessible.name: qsTr("Spotlight catalogs")

            T.ScrollBar.vertical: AppScrollBar {
                id: catalogsScrollBar
            }

            SmoothWheelHandler {
                targetFlickable: catalogsFlickable
                verticalScrollBar: catalogsScrollBar
            }

            Column {
                id: groupsColumn

                width: spotlightDialogRoot.availableGridWidth
                spacing: Theme.spaceLg

                Repeater {
                    model: spotlightDialogRoot.addonGroupKeys

                    delegate: Column {
                        id: groupSection

                        required property string modelData

                        readonly property string groupKey: groupSection.modelData
                        readonly property list<int> cardRowIndices: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.rowsForGroup(groupSection.groupKey,
                                                                                  spotlightDialogRoot.searchQuery);
                        }
                        readonly property string addonName: {
                            void (spotlightDialogRoot.modelVersion);
                            return spotlightDialogRoot.catalogsModel.addonNameForGroup(groupSection.groupKey);
                        }
                        readonly property int catalogCount: groupSection.cardRowIndices.length
                        readonly property int gridRows: Math.max(1, Math.ceil(groupSection.catalogCount
                                                                              / spotlightDialogRoot.gridColumns))

                        width: spotlightDialogRoot.availableGridWidth
                        spacing: Theme.spaceSm

                        // Addon section header
                        Row {
                            id: groupHeaderRow

                            width: parent.width
                            height: Math.round(24 * Theme.uiScale)
                            spacing: Theme.spaceXs

                            AppIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                iconName: "addons-outline"
                                iconSize: Theme.iconMd
                                tintColor: Theme.textSecondary
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: groupSection.addonName
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                leftPadding: Theme.spaceXxs
                                text: groupSection.catalogCount === 1 ? qsTr("1 catalog") : qsTr("%1 catalogs").arg(
                                                                            groupSection.catalogCount)
                                textFormat: Text.PlainText
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMicro
                            }
                        }

                        // Responsive card grid with explicit dimensions
                        Grid {
                            width: spotlightDialogRoot.availableGridWidth
                            height: groupSection.gridRows * spotlightDialogRoot.cardHeight + (groupSection.gridRows
                                                                                              - 1) * spotlightDialogRoot.cardRowSpacing
                            columns: spotlightDialogRoot.gridColumns
                            columnSpacing: spotlightDialogRoot.cardSpacing
                            rowSpacing: spotlightDialogRoot.cardRowSpacing

                            Repeater {
                                model: groupSection.cardRowIndices

                                delegate: T.AbstractButton {
                                    id: catalogCard

                                    required property int modelData

                                    readonly property int catalogRow: catalogCard.modelData
                                    readonly property string catalogId: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.catalogIdAt(catalogCard.catalogRow);
                                    }
                                    readonly property string catalogType: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.catalogTypeAt(catalogCard.catalogRow);
                                    }
                                    readonly property string addonName: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.addonNameAt(catalogCard.catalogRow);
                                    }
                                    readonly property string addonBase: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.addonBaseAt(catalogCard.catalogRow);
                                    }
                                    readonly property string displayTitle: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.displayTitleAt(catalogCard.catalogRow);
                                    }
                                    readonly property bool selected: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.selectedAt(catalogCard.catalogRow);
                                    }
                                    readonly property int selectedIndex: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.selectedIndexAt(
                                                    catalogCard.catalogRow);
                                    }
                                    readonly property bool isDefault: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.isDefaultAt(catalogCard.catalogRow);
                                    }
                                    readonly property bool loading: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.loadingAt(catalogCard.catalogRow);
                                    }
                                    readonly property string errorMessage: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.errorMessageAt(catalogCard.catalogRow);
                                    }
                                    readonly property string previewBackgroundSource: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.previewBackgroundSourceAt(
                                                    catalogCard.catalogRow);
                                    }
                                    readonly property string previewLogoSource: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.previewLogoSourceAt(
                                                    catalogCard.catalogRow);
                                    }
                                    readonly property int previewCount: {
                                        void (spotlightDialogRoot.modelVersion);
                                        return spotlightDialogRoot.catalogsModel.previewCountAt(catalogCard.catalogRow);
                                    }

                                    readonly property bool atLimit: !catalogCard.selected
                                                                    && SettingsController.boardSpotlightSelectedCount
                                                                    >= SettingsController.boardSpotlightMaxCatalogs
                                    readonly property bool lastSelected: catalogCard.selected
                                                                         && SettingsController.boardSpotlightSelectedCount
                                                                         <= 1
                                    readonly property string cardAccessibleDescription: {
                                        var text = catalogCard.addonName;
                                        if (catalogCard.catalogType.length > 0) {
                                            text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(
                                                                         catalogCard.catalogType) :
                                                                     catalogCard.catalogType;
                                        }
                                        if (catalogCard.isDefault) {
                                            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(qsTr("Default")) :
                                                                     qsTr("Default");
                                        }
                                        if (catalogCard.errorMessage.length > 0) {
                                            const failedText = qsTr("Failed to load");
                                            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(failedText) :
                                                                     failedText;
                                        } else if (catalogCard.previewCount > 0) {
                                            const itemsText = qsTr("%1 titles").arg(catalogCard.previewCount);
                                            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(itemsText) :
                                                                     itemsText;
                                        }
                                        if (catalogCard.atLimit) {
                                            const limitText = qsTr("Maximum catalogs selected");
                                            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(limitText) :
                                                                     limitText;
                                        }
                                        if (catalogCard.lastSelected) {
                                            const lastText = qsTr("At least one catalog must stay selected");
                                            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(lastText) : lastText;
                                        }
                                        return text;
                                    }

                                    width: spotlightDialogRoot.cardWidth
                                    height: spotlightDialogRoot.cardHeight
                                    padding: 0
                                    enabled: !catalogCard.atLimit && !catalogCard.lastSelected
                                    focusPolicy: Qt.StrongFocus
                                    Accessible.role: Accessible.CheckBox
                                    Accessible.checkable: true
                                    Accessible.name: catalogCard.displayTitle
                                    Accessible.description: catalogCard.cardAccessibleDescription
                                    Accessible.checked: catalogCard.selected
                                    onClicked: {
                                        spotlightDialogRoot.toggleCatalog(catalogCard.addonBase, catalogCard.catalogType,
                                                                          catalogCard.catalogId);
                                    }

                                    background: Item {}

                                    contentItem: Item {
                                        width: catalogCard.width
                                        height: catalogCard.height

                                        // Landscape artwork thumbnail
                                        Rectangle {
                                            id: cardArtwork

                                            x: 0
                                            y: 0
                                            width: parent.width
                                            height: spotlightDialogRoot.cardImageHeight
                                            radius: Theme.radiusMd
                                            color: Theme.settingsCardBackground

                                            RoundedImage {
                                                id: cardImage

                                                anchors.fill: parent
                                                sourceUrl: catalogCard.previewBackgroundSource
                                                radius: Theme.radiusMd
                                                sourceMaxWidth: ThemeHelper.cappedLogicalSize(400,
                                                                                              Screen.devicePixelRatio,
                                                                                              800)
                                                sourceMaxHeight: ThemeHelper.cappedLogicalSize(225,
                                                                                               Screen.devicePixelRatio,
                                                                                               450)
                                                zoom: catalogCard.hovered && catalogCard.enabled ? 1.03 : 1.0
                                                visible: catalogCard.previewBackgroundSource.length > 0

                                                Behavior on zoom {
                                                    enabled: !Theme.reducedMotion
                                                    NumberAnimation {
                                                        duration: Theme.animFast
                                                        easing.type: Easing.OutCubic
                                                    }
                                                }
                                            }

                                            // Bottom-left title logo
                                            Image {
                                                id: logoImage

                                                anchors.left: parent.left
                                                anchors.bottom: parent.bottom
                                                anchors.margins: Theme.spaceSm
                                                visible: catalogCard.previewLogoSource.length > 0 && status
                                                         === Image.Ready
                                                width: Math.min(Math.round(parent.width * 0.55), 140)
                                                height: Math.round(parent.height * 0.32)
                                                source: catalogCard.previewLogoSource
                                                fillMode: Image.PreserveAspectFit
                                                horizontalAlignment: Image.AlignLeft
                                                verticalAlignment: Image.AlignBottom
                                                asynchronous: true
                                                cache: true
                                                sourceSize.width: ThemeHelper.cappedLogicalSize(140,
                                                                                                Screen.devicePixelRatio,
                                                                                                280)
                                                sourceSize.height: ThemeHelper.cappedLogicalSize(60,
                                                                                                 Screen.devicePixelRatio,
                                                                                                 120)
                                                Accessible.ignored: true
                                            }

                                            AppBusyIndicator {
                                                anchors.centerIn: parent
                                                visible: catalogCard.loading
                                                         && catalogCard.previewBackgroundSource.length === 0
                                                implicitWidth: 20
                                                implicitHeight: 20
                                            }

                                            // Disabled dimming overlay
                                            Rectangle {
                                                anchors.fill: parent
                                                radius: Theme.radiusMd
                                                visible: catalogCard.atLimit
                                                color: Theme.imageScrimLow
                                            }

                                            // Top-left DEFAULT badge
                                            Rectangle {
                                                anchors.top: parent.top
                                                anchors.left: parent.left
                                                anchors.margins: Theme.spaceXs
                                                visible: catalogCard.isDefault
                                                radius: Theme.radiusSm
                                                color: Theme.imageScrimStrong
                                                width: defaultBadgeText.implicitWidth + Theme.spaceSm * 2
                                                height: defaultBadgeText.implicitHeight + Theme.spaceXxs * 2

                                                Text {
                                                    id: defaultBadgeText

                                                    anchors.centerIn: parent
                                                    text: qsTr("DEFAULT")
                                                    textFormat: Text.PlainText
                                                    color: Theme.textPrimary
                                                    font.family: Theme.fontFamily
                                                    font.pixelSize: Theme.fontMicro
                                                    font.weight: Font.DemiBold
                                                }
                                            }

                                            // Top-right selection order circle
                                            Rectangle {
                                                anchors.top: parent.top
                                                anchors.right: parent.right
                                                anchors.margins: Theme.spaceXs
                                                visible: catalogCard.selected
                                                width: spotlightDialogRoot.badgeSize
                                                height: spotlightDialogRoot.badgeSize
                                                radius: Theme.radiusPill
                                                color: Theme.accent

                                                Text {
                                                    anchors.centerIn: parent
                                                    text: qsTr("%1").arg(catalogCard.selectedIndex + 1)
                                                    textFormat: Text.PlainText
                                                    color: Theme.textOnAccent
                                                    font.family: Theme.fontFamily
                                                    font.pixelSize: Theme.fontMicro
                                                    font.weight: Font.Bold
                                                }
                                            }

                                            // Border highlight overlay
                                            Rectangle {
                                                anchors.fill: parent
                                                radius: Theme.radiusMd
                                                color: "transparent"
                                                border.color: {
                                                    if (catalogCard.visualFocus) {
                                                        return Theme.focusRingColor;
                                                    }
                                                    if (catalogCard.selected) {
                                                        return Theme.accent;
                                                    }
                                                    if (catalogCard.hovered && catalogCard.enabled) {
                                                        return Theme.borderStrong;
                                                    }
                                                    return Theme.highContrast ? Theme.borderSubtle :
                                                                                Theme.settingsCardBorder;
                                                }
                                                border.width: catalogCard.visualFocus ? Theme.focusRingWidth : (
                                                                                            catalogCard.selected ? 2 :
                                                                                                                   Theme.borderWidth)
                                            }
                                        }

                                        // Title + count row below artwork
                                        Item {
                                            x: 0
                                            y: spotlightDialogRoot.cardImageHeight + Theme.spaceXs
                                            width: parent.width
                                            height: spotlightDialogRoot.cardMetaHeight

                                            Text {
                                                id: cardTitleText

                                                anchors.left: parent.left
                                                anchors.right: cardCountText.visible ? cardCountText.left : parent.right
                                                anchors.rightMargin: cardCountText.visible ? Theme.spaceSm : 0
                                                anchors.verticalCenter: parent.verticalCenter
                                                text: catalogCard.displayTitle
                                                textFormat: Text.PlainText
                                                color: catalogCard.atLimit || catalogCard.lastSelected
                                                       ? Theme.textMuted : Theme.textPrimary
                                                font.family: Theme.fontFamily
                                                font.pixelSize: Theme.fontCaption
                                                font.weight: Font.DemiBold
                                                elide: Text.ElideRight
                                            }

                                            Text {
                                                id: cardCountText

                                                anchors.right: parent.right
                                                anchors.verticalCenter: parent.verticalCenter
                                                visible: catalogCard.errorMessage.length > 0
                                                         || catalogCard.previewCount > 0
                                                text: catalogCard.errorMessage.length > 0 ? qsTr("Failed") : qsTr(
                                                                                                "%1 titles").arg(
                                                                                                catalogCard.previewCount)
                                                textFormat: Text.PlainText
                                                color: catalogCard.errorMessage.length > 0 ? Theme.danger :
                                                                                             Theme.textMuted
                                                font.family: Theme.fontFamily
                                                font.pixelSize: Theme.fontMicro
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
