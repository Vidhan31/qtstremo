pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: discoverPageRoot

    readonly property bool showLoadingSkeleton: DiscoverController.loading && DiscoverController.itemsModel.count === 0
    readonly property bool showPreviewPane: !discoverPageRoot.showLoadingSkeleton
                                            && DiscoverController.itemsModel.count > 0
                                            && NavigationState.discoverPreviewId.length > 0 && (
                                                DetailsController.hasContent || DetailsController.loading)
    property string lastSyncedSearch: ""
    readonly property Item pageHeading: discoverGrid

    onVisibleChanged: {
        if (visible) {
            A11y.say(discoverPageRoot, qsTr("%1 page").arg(qsTr("Discover")), false);
            discoverGrid.forceActiveFocus();
            discoverGrid.checkPagination();
        }
    }

    Timer {
        id: discoverSearchDebounce

        interval: 350
        repeat: false
        onTriggered: {
            discoverPageRoot.lastSyncedSearch = discoverSearchField.text;
            DiscoverController.setSearch(discoverSearchField.text);
        }
    }

    Connections {
        target: DiscoverController

        function onDiscoverChanged(): void {
            if (DiscoverController.activeSearch !== discoverPageRoot.lastSyncedSearch) {
                discoverPageRoot.lastSyncedSearch = DiscoverController.activeSearch;
                discoverSearchField.text = DiscoverController.activeSearch;
            }
        }

        function onResetScrollRequested(): void {
            discoverGrid.positionViewAtBeginning();
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceXl
        anchors.rightMargin: Theme.spaceXl
        anchors.topMargin: Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceXl

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.spaceLg

            // Filter controls row matching Movie / Popular / Genre pill selectors
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceMd

                AppComboBox {
                    visible: DiscoverController.types.length > 0
                    model: DiscoverController.types
                    currentIndex: Math.max(0, DiscoverController.types.indexOf(DiscoverController.activeType))
                    Accessible.name: qsTr("Type")
                    onActivated: idx => {
                        if (idx >= 0 && idx < DiscoverController.types.length) {
                            DiscoverController.setType(DiscoverController.types[idx]);
                        }
                    }
                }

                AppComboBox {
                    visible: DiscoverController.catalogs.length > 0
                    model: DiscoverController.catalogs
                    currentIndex: DiscoverController.activeCatalogIndex >= 0 ? DiscoverController.activeCatalogIndex :
                                                                               Math.max(0,
                                                                                        DiscoverController.catalogs.indexOf(
                                                                                            DiscoverController.activeCatalog))
                    Accessible.name: qsTr("Catalog")
                    onActivated: idx => {
                        if (idx >= 0 && idx < DiscoverController.catalogs.length) {
                            DiscoverController.setCatalogAt(idx);
                        }
                    }
                }

                AppComboBox {
                    visible: DiscoverController.genres.length > 0
                    model: DiscoverController.genres
                    currentIndex: Math.max(0, DiscoverController.genres.indexOf(DiscoverController.activeGenre))
                    Accessible.name: qsTr("Genre")
                    onActivated: idx => {
                        if (idx >= 0 && idx < DiscoverController.genres.length) {
                            DiscoverController.setGenre(DiscoverController.genres[idx]);
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    visible: !DiscoverController.selectedAddonInstalled && DiscoverController.selectedAddonName.length
                             > 0
                    variant: "primary"
                    iconName: "addons"
                    text: qsTr("Install %1").arg(DiscoverController.selectedAddonName)
                    onClicked: DiscoverController.installSelectedAddon()
                }
            }

            // In-catalog search for searchable discover catalogs
            RowLayout {
                visible: DiscoverController.supportsSearch
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                AppTextField {
                    id: discoverSearchField

                    Layout.fillWidth: true
                    Layout.maximumWidth: 380
                    leadingIcon: "search"
                    clearable: true
                    searchEdit: true
                    placeholderText: DiscoverController.activeCatalog.length > 0 ? qsTr("Search in %1...").arg(
                                                                                       DiscoverController.activeCatalog) :
                                                                                   qsTr("Search catalog...")
                    onTextEditedByUser: val => {
                        if (val.length === 0) {
                            discoverSearchDebounce.stop();
                            discoverPageRoot.lastSyncedSearch = "";
                            DiscoverController.setSearch("");
                        } else {
                            discoverSearchDebounce.restart();
                        }
                    }
                    onSubmitted: {
                        discoverSearchDebounce.stop();
                        discoverPageRoot.lastSyncedSearch = discoverSearchField.text;
                        DiscoverController.setSearch(discoverSearchField.text);
                    }
                    onCleared: {
                        discoverSearchDebounce.stop();
                        discoverPageRoot.lastSyncedSearch = "";
                        DiscoverController.setSearch("");
                    }
                }
            }

            // Optional dynamic catalog extra filters
            Flickable {
                visible: DiscoverController.extraOptionsModel.count > 0
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.controlHeightMin
                contentWidth: extraRow.implicitWidth
                contentHeight: Theme.controlHeightMin
                clip: true

                Row {
                    id: extraRow

                    spacing: Theme.spaceSm

                    Repeater {
                        model: DiscoverController.extraOptionsModel

                        delegate: AppChip {
                            required property string extraName
                            required property string extraLabel
                            required property string optionValue
                            required property string label
                            required property bool optionSelected

                            text: label === "All" && extraLabel.length > 0 ? (extraLabel + ": " + label) : label
                            selected: optionSelected
                            selectionControl: true
                            onClicked: DiscoverController.setExtra(extraName, optionValue)
                        }
                    }
                }
            }

            Item {
                id: gridHost

                Layout.fillWidth: true
                Layout.fillHeight: true

                GridView {
                    id: discoverGrid

                    readonly property bool isLandscape: DiscoverController.posterShape === "landscape"
                    readonly property bool isSquare: DiscoverController.posterShape === "square"
                    readonly property int cardTargetWidth: isLandscape ? Theme.cardLandscapeWidth : Theme.cardWidth
                    readonly property int cardTargetHeight: isLandscape ? Theme.cardLandscapeHeight : (isSquare ? Theme.cardSquareHeight :
                                                                                                                  Theme.cardPosterHeight)
                    readonly property int cols: Math.max(1, Math.floor((width + Theme.spaceMd) / (cardTargetWidth
                                                                                                  + Theme.spaceMd)))

                    function checkPagination(): void {
                        if (!discoverPageRoot.visible) {
                            return;
                        }
                        if (DiscoverController.hasNextPage && !DiscoverController.loadingNextPage && contentHeight > 0
                                && (contentHeight <= height || contentY + height >= contentHeight - 360)) {
                            DiscoverController.loadNextPage();
                        }
                    }

                    anchors.fill: parent
                    visible: !discoverPageRoot.showLoadingSkeleton && !DiscoverController.loading
                             && DiscoverController.errorMessage.length === 0 && DiscoverController.itemsModel.count > 0
                    clip: true
                    cacheBuffer: 600
                    reuseItems: true
                    boundsBehavior: Flickable.StopAtBounds
                    cellWidth: Math.floor(width / cols)
                    cellHeight: cardTargetHeight + 56
                    highlightFollowsCurrentItem: true
                    model: DiscoverController.itemsModel
                    Accessible.role: Accessible.List
                    Accessible.name: qsTr("Discover catalogs")

                    T.ScrollBar.vertical: AppScrollBar {
                        id: discoverScrollBar
                    }

                    SmoothWheelHandler {
                        targetFlickable: discoverGrid
                        verticalScrollBar: discoverScrollBar
                    }

                    onContentYChanged: checkPagination()
                    onContentHeightChanged: checkPagination()

                    footer: Item {
                        id: loadingMoreFooter

                        width: discoverGrid.width
                        height: DiscoverController.loadingNextPage ? 56 : 0
                        visible: DiscoverController.loadingNextPage
                        Accessible.role: Accessible.StaticText
                        Accessible.name: qsTr("Loading more")

                        RowLayout {
                            anchors.centerIn: parent
                            spacing: Theme.spaceSm

                            AppBusyIndicator {
                                implicitWidth: 20
                                implicitHeight: 20
                                accessibleLabel: ""
                                Accessible.ignored: true
                            }

                            Text {
                                text: qsTr("Loading more...")
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                Accessible.ignored: true
                            }
                        }
                    }

                    delegate: MediaCard {
                        id: discoverCard

                        width: discoverGrid.cellWidth
                        height: discoverGrid.cellHeight
                        landscape: discoverGrid.isLandscape
                        square: discoverGrid.isSquare
                        selected: NavigationState.discoverPreviewId === mediaId
                        Accessible.selectable: true
                        Accessible.selected: NavigationState.discoverPreviewId === mediaId
                        onActiveFocusChanged: {
                            if (activeFocus) {
                                discoverGrid.currentIndex = index;
                                discoverGrid.positionViewAtIndex(index, GridView.Contain);
                            }
                        }
                        onClicked: {
                            DiscoverController.selectItem(mediaId, mediaType, videoId);
                            A11y.say(discoverPageRoot, qsTr("Preview: %1").arg(discoverCard.title), false);
                        }
                        onActivated: DiscoverController.activateItem(mediaId, mediaType, videoId)
                        onPlayRequested: DiscoverController.activateItem(mediaId, mediaType, videoId)
                    }
                }

                // Loading state
                Loader {
                    anchors.fill: parent
                    active: discoverPageRoot.showLoadingSkeleton
                    visible: active

                    sourceComponent: Component {
                        DiscoverSkeleton {
                            id: catalogLoadingState

                            landscape: discoverGrid.isLandscape
                            square: discoverGrid.isSquare
                            Component.onCompleted: {
                                if (discoverPageRoot.visible) {
                                    A11y.say(catalogLoadingState, qsTr("Loading catalog"), false);
                                }
                            }
                        }
                    }
                }

                // Error state
                ColumnLayout {
                    anchors.centerIn: parent
                    width: Math.min(parent.width - Theme.space2xl * 2, 420)
                    visible: !discoverPageRoot.showLoadingSkeleton && !DiscoverController.loading
                             && DiscoverController.errorMessage.length > 0
                    spacing: Theme.spaceMd

                    PageState {
                        Layout.fillWidth: true
                        severity: "error"
                        iconName: "discover-outline"
                        title: DiscoverController.errorMessage
                    }

                    AppButton {
                        Layout.alignment: Qt.AlignHCenter
                        visible: !DiscoverController.selectedAddonInstalled
                                 && DiscoverController.selectedAddonName.length > 0
                        variant: "primary"
                        iconName: "addons"
                        text: qsTr("Install %1").arg(DiscoverController.selectedAddonName)
                        onClicked: DiscoverController.installSelectedAddon()
                    }
                }

                // Empty state
                PageState {
                    anchors.centerIn: parent
                    visible: !discoverPageRoot.showLoadingSkeleton && !DiscoverController.loading
                             && DiscoverController.errorMessage.length === 0 && DiscoverController.itemsModel.count
                             === 0
                    iconName: "discover-outline"
                    title: DiscoverController.activeSearch.length > 0 ? qsTr("No results for \"%1\"").arg(
                                                                            DiscoverController.activeSearch) : qsTr(
                                                                            "No catalog items available")
                }
            }
        }

        MetaPreviewPane {
            id: previewPane

            readonly property real targetWidth: Math.min(Theme.previewDrawerWidth, Math.round(discoverPageRoot.width
                                                                                              * 0.42))

            visible: discoverPageRoot.showPreviewPane
            Layout.fillHeight: true
            Layout.preferredWidth: previewPane.targetWidth
            Layout.minimumWidth: previewPane.targetWidth
            Layout.maximumWidth: previewPane.targetWidth
        }
    }
}
