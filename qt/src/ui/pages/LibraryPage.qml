pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: libraryPageRoot

    readonly property bool showLoadingSkeleton: LibraryController.authenticated && !BoardController.firstSyncComplete
                                                && LibraryController.itemsModel.count === 0
    property string lastSyncedSearch: ""
    readonly property Item pageHeading: libraryGrid

    onVisibleChanged: {
        if (visible) {
            A11y.say(libraryPageRoot, qsTr("%1 page").arg(qsTr("Library")), false);
            libraryGrid.forceActiveFocus();
            libraryGrid.checkPagination();
        }
    }

    Timer {
        id: librarySearchDebounce

        interval: 250
        repeat: false
        onTriggered: {
            libraryPageRoot.lastSyncedSearch = librarySearchField.text;
            LibraryController.setSearch(librarySearchField.text);
        }
    }

    Connections {
        target: LibraryController

        function onSearchQueryChanged(): void {
            if (LibraryController.searchQuery !== libraryPageRoot.lastSyncedSearch) {
                libraryPageRoot.lastSyncedSearch = LibraryController.searchQuery;
                librarySearchField.text = LibraryController.searchQuery;
            }
            libraryGrid.checkPagination();
        }

        function onLibraryChanged(): void {
            libraryGrid.checkPagination();
        }

        function onResetScrollRequested(): void {
            libraryGrid.positionViewAtBeginning();
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceXl
        anchors.rightMargin: Theme.spaceXl
        anchors.topMargin: Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceLg

        // Top filter / sort toolbar
        RowLayout {
            visible: LibraryController.authenticated || LibraryController.continueWatchingMode
                     || LibraryController.itemsModel.count > 0
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            // Continue Watching mode header
            RowLayout {
                visible: LibraryController.continueWatchingMode
                spacing: Theme.spaceMd

                AppButton {
                    variant: "secondary"
                    iconName: "chevron-back"
                    text: qsTr("All Library")
                    onClicked: LibraryController.exitContinueWatchingMode()
                }
            }

            // Type dropdown (All / Movies / Series / Others)
            AppComboBox {
                visible: !LibraryController.continueWatchingMode
                model: LibraryController.types
                currentIndex: Math.max(0, LibraryController.types.indexOf(LibraryController.activeType))
                Accessible.name: qsTr("Library Type")
                onActivated: idx => {
                    if (idx >= 0 && idx < LibraryController.types.length) {
                        LibraryController.setType(LibraryController.types[idx]);
                    }
                }
            }

            // 6 Sort pills (Last Watched, A-Z, Z-A, Most Watched, Watched, Not Watched)
            Flickable {
                visible: !LibraryController.continueWatchingMode
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.controlHeightMin
                contentWidth: sortRow.implicitWidth
                contentHeight: Theme.controlHeightMin
                clip: true

                Row {
                    id: sortRow

                    spacing: Theme.spaceSm

                    Repeater {
                        model: LibraryController.sortOptions

                        delegate: AppChip {
                            required property string modelData

                            text: modelData
                            selected: modelData === LibraryController.activeSort
                            selectionControl: true
                            onClicked: LibraryController.setSort(modelData)
                        }
                    }
                }
            }

            Item {
                visible: LibraryController.continueWatchingMode
                Layout.fillWidth: true
            }

            // In-library search
            AppTextField {
                id: librarySearchField

                Layout.preferredWidth: 260
                Layout.maximumWidth: 320
                leadingIcon: "search"
                clearable: true
                searchEdit: true
                placeholderText: LibraryController.continueWatchingMode ? qsTr("Search continue watching...") : qsTr(
                                                                              "Search library...")
                onTextEditedByUser: val => {
                    if (val.length === 0) {
                        librarySearchDebounce.stop();
                        libraryPageRoot.lastSyncedSearch = "";
                        LibraryController.setSearch("");
                    } else {
                        librarySearchDebounce.restart();
                    }
                }
                onSubmitted: {
                    librarySearchDebounce.stop();
                    libraryPageRoot.lastSyncedSearch = librarySearchField.text;
                    LibraryController.setSearch(librarySearchField.text);
                }
                onCleared: {
                    librarySearchDebounce.stop();
                    libraryPageRoot.lastSyncedSearch = "";
                    LibraryController.setSearch("");
                }
            }
        }

        // Grid + empty states
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            GridView {
                id: libraryGrid

                readonly property int cols: Math.max(1, Math.floor((width + Theme.spaceMd) / (Theme.cardWidth
                                                                                              + Theme.spaceMd)))

                anchors.fill: parent
                clip: true
                cacheBuffer: 600
                reuseItems: true
                boundsBehavior: Flickable.StopAtBounds
                cellWidth: Math.floor(width / cols)
                cellHeight: Theme.cardPosterHeight + 56
                highlightFollowsCurrentItem: true
                model: LibraryController.itemsModel
                visible: !libraryPageRoot.showLoadingSkeleton && LibraryController.itemsModel.count > 0
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Library items")

                T.ScrollBar.vertical: AppScrollBar {
                    id: libraryScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: libraryGrid
                    verticalScrollBar: libraryScrollBar
                }

                function checkPagination(): void {
                    if (!libraryPageRoot.visible || !LibraryController.hasNextPage || contentHeight <= 0) {
                        return;
                    }
                    if (contentHeight <= height || contentY + height >= contentHeight - 360) {
                        LibraryController.loadNextPage();
                    }
                }

                onContentYChanged: checkPagination()
                onContentHeightChanged: checkPagination()
                onCountChanged: checkPagination()

                delegate: MediaCard {
                    width: libraryGrid.cellWidth
                    height: libraryGrid.cellHeight
                    dismissible: LibraryController.continueWatchingMode
                    libraryActionsEnabled: !LibraryController.continueWatchingMode
                    onActiveFocusChanged: {
                        if (activeFocus) {
                            libraryGrid.currentIndex = index;
                            libraryGrid.positionViewAtIndex(index, GridView.Contain);
                        }
                    }
                    onClicked: LibraryController.selectItem(mediaId, mediaType, videoId)
                    onActivated: LibraryController.selectItem(mediaId, mediaType, videoId)
                    onPlayRequested: LibraryController.playItem(mediaId)
                    onDismissRequested: LibraryController.dismissItem(mediaId)
                    onToggleWatchedRequested: LibraryController.setWatched(mediaId, !showCheckmark)
                    onRemoveRequested: LibraryController.removeItem(mediaId)
                }
            }

            // Loading skeleton
            Loader {
                anchors.fill: parent
                active: libraryPageRoot.showLoadingSkeleton
                visible: active

                sourceComponent: Component {
                    DiscoverSkeleton {
                        Accessible.name: qsTr("Loading library")
                    }
                }
            }

            // Empty / signed-out state
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 48, 420)
                visible: !libraryPageRoot.showLoadingSkeleton && LibraryController.itemsModel.count === 0
                spacing: Theme.spaceMd

                PageState {
                    Layout.alignment: Qt.AlignHCenter
                    visible: !libraryPageRoot.showLoadingSkeleton && LibraryController.itemsModel.count === 0
                    iconName: "library-outline"
                    title: {
                        if (!LibraryController.authenticated) {
                            return qsTr("Sign in to sync your library");
                        }
                        if (LibraryController.searchQuery.length > 0) {
                            return qsTr("No matching items for \"%1\" in your library").arg(
                                        LibraryController.searchQuery);
                        }
                        if (LibraryController.continueWatchingMode) {
                            return qsTr("Nothing in Continue Watching");
                        }
                        return qsTr("Your library is empty");
                    }
                    description: {
                        if (!LibraryController.authenticated) {
                            return qsTr("Your movies, series, and watch progress will appear here once you sign in.");
                        }
                        if (LibraryController.searchQuery.length > 0) {
                            return qsTr("Try clearing or adjusting your search query.");
                        }
                        if (LibraryController.continueWatchingMode) {
                            return qsTr("Start watching something from your library or discover catalogs.");
                        }
                        return qsTr("Add movies and series from Discover or Search to build your library.");
                    }
                }

                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: Theme.spaceMd

                    AppButton {
                        visible: !LibraryController.authenticated
                        variant: "primary"
                        text: qsTr("Sign in")
                        onClicked: AuthController.logout()
                    }

                    AppButton {
                        visible: LibraryController.authenticated && LibraryController.searchQuery.length > 0
                        variant: "secondary"
                        text: qsTr("Clear search")
                        onClicked: {
                            librarySearchDebounce.stop();
                            librarySearchField.text = "";
                            libraryPageRoot.lastSyncedSearch = "";
                            LibraryController.setSearch("");
                        }
                    }

                    AppButton {
                        visible: LibraryController.authenticated && LibraryController.continueWatchingMode
                                 && LibraryController.searchQuery.length === 0
                        variant: "secondary"
                        text: qsTr("All Library")
                        onClicked: LibraryController.exitContinueWatchingMode()
                    }

                    AppButton {
                        visible: LibraryController.authenticated && !LibraryController.continueWatchingMode
                                 && LibraryController.searchQuery.length === 0
                        variant: "primary"
                        text: qsTr("Discover")
                        onClicked: NavigationState.selectTab(NavigationState.DiscoverTab)
                    }
                }
            }
        }
    }
}
