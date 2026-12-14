pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: boardPageRoot

    property real hostHeight: 0
    property bool hostExpanded: false

    readonly property bool spotlightActive: BoardController.hasSpotlight || (BoardController.spotlightEnabled
                                                                             && BoardController.spotlightLoading)
    readonly property real effectiveViewportHeight: boardPageRoot.hostHeight > 0 ? boardPageRoot.hostHeight :
                                                                                   boardPageRoot.height
    readonly property bool expandedHeroLayout: (boardPageRoot.hostExpanded || boardPageRoot.Window.visibility
                                                === Window.FullScreen || boardPageRoot.Window.visibility
                                                === Window.Maximized || boardPageRoot.effectiveViewportHeight >= 860)
    readonly property int spotlightHeroHeight: boardPageRoot.spotlightActive ? Math.max(400, Math.min(Math.round(
                                                                                                          boardList.width
                                                                                                          * 0.58), Math.round(
                                                                                                          boardPageRoot.effectiveViewportHeight
                                                                                                          * (boardPageRoot.expandedHeroLayout
                                                                                                             ? 0.72 : 0.60)))) :
                                                                               0
    readonly property bool scrolledPastHero: boardList.contentY > 24
    readonly property bool allBoardHidden: !BoardController.hasContinueWatching && !BoardController.hasSections
                                           && ContentSettingsController.boardCount > 0
                                           && ContentSettingsController.boardVisibleCount === 0

    // Re-request pages for shelves currently in the viewport whose cards
    // have not loaded yet (e.g. after unhiding or reordering catalogs in
    // the customization dialog), instead of waiting for scroll movement.
    function requestVisibleCatalogs(): void {
        if (!BoardController.hasSections || boardList.height <= 0) {
            return;
        }
        let firstRow = boardList.indexAt(10, boardList.contentY + 10);
        const lastHit = boardList.indexAt(10, boardList.contentY + boardList.height - 10);
        if (firstRow < 0) {
            if (lastHit < 0) {
                if (boardList.contentY <= 0 && BoardController.sectionsModel.count > 0) {
                    const idx0 = BoardController.sectionsModel.data(BoardController.sectionsModel.index(0, 0),
                                                                    BoardSectionModel.CatalogIndexRole);
                    if (idx0 >= 0) {
                        BoardController.catalogVisible(idx0);
                    }
                }
                return;
            }
            firstRow = 0;
        }
        let lastRow = lastHit >= 0 ? Math.min(lastHit, BoardController.sectionsModel.count - 1) : firstRow;
        if (lastHit < 0) {
            // The bottom sample missed every delegate (e.g. it landed
            // below the content). Scan upward from the viewport bottom
            // for the lowest delegate actually intersecting it instead
            // of falling back to the final model row.
            for (let y = boardList.contentY + boardList.height - 10; y >= boardList.contentY; y -= 50) {
                const hit = boardList.indexAt(10, y);
                if (hit >= 0) {
                    lastRow = Math.min(hit, BoardController.sectionsModel.count - 1);
                    break;
                }
            }
        }
        for (let row = firstRow; row <= lastRow; ++row) {
            const catalogIndex = BoardController.sectionsModel.data(BoardController.sectionsModel.index(row, 0),
                                                                    BoardSectionModel.CatalogIndexRole);
            if (catalogIndex >= 0) {
                BoardController.catalogVisible(catalogIndex);
            }
        }
    }

    Connections {
        target: BoardController.sectionsModel

        function onCountChanged(): void {
            boardPageRoot.requestVisibleCatalogs();
        }

        function onDataChanged(): void {
            boardPageRoot.requestVisibleCatalogs();
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: boardPageRoot.spotlightActive ? 0 : Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceLg

        AppBanner {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceXl
            Layout.rightMargin: Theme.spaceXl
            Layout.topMargin: boardPageRoot.spotlightActive ? Theme.topBarHeight + Theme.spaceSm : 0
            visible: BoardController.showServerWarning
            severity: "warning"
            message: qsTr("Streaming Server is not running. Install or start Stremio Service to play torrents.")
            primaryActionLabel: qsTr("Download")
            secondaryActionLabel: qsTr("Settings")
            onPrimaryActionTriggered: BoardController.dismissServerWarning()
            onSecondaryActionTriggered: {
                NavigationState.selectTab(NavigationState.SettingsTab);
                BoardController.dismissServerWarningOnOpenSettings();
            }
            onDismissed: BoardController.dismissServerWarningOnReload()
        }

        RowLayout {
            visible: !boardPageRoot.spotlightActive && ContentSettingsController.canCustomize
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceXl
            Layout.rightMargin: Theme.spaceXl

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                variant: "ghost"
                iconName: "sort-up-down"
                text: qsTr("Customize")
                implicitHeight: 36
                onClicked: ContentSettingsController.openForGroup("Board")
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ListView {
                id: boardList

                anchors.fill: parent
                spacing: Theme.space2xl
                clip: true
                cacheBuffer: 600
                boundsBehavior: Flickable.StopAtBounds
                model: BoardController.sectionsModel

                T.ScrollBar.vertical: AppScrollBar {}

                header: Column {
                    width: boardList.width

                    SpotlightHero {
                        id: spotlightHero

                        width: parent.width
                        height: boardPageRoot.spotlightHeroHeight
                        visible: boardPageRoot.spotlightActive
                        // Intersect the hero's actual bounds, mapped
                        // into the list's content coordinates, with
                        // the list viewport rect. Reading contentX/Y
                        // and the hero size also re-runs this binding
                        // on scroll/resize (mapToItem reads transforms
                        // the binding engine cannot track by itself).
                        inViewport: {
                            const heroTopLeft = spotlightHero.mapToItem(boardList.contentItem, Qt.point(0, 0));
                            const heroRight = heroTopLeft.x + spotlightHero.width;
                            const heroBottom = heroTopLeft.y + spotlightHero.height;
                            const viewportRight = boardList.contentX + boardList.width;
                            const viewportBottom = boardList.contentY + boardList.height;
                            return boardPageRoot.visible && boardPageRoot.spotlightActive && heroTopLeft.x
                                    < viewportRight && heroRight > boardList.contentX && heroTopLeft.y < viewportBottom
                                    && heroBottom > boardList.contentY;
                        }
                    }

                    Item {
                        width: parent.width
                        height: (boardPageRoot.spotlightActive && ContentSettingsController.canCustomize) ? (
                                                                                                                customizeRowInHero.implicitHeight
                                                                                                                + Theme.spaceMd) :
                                                                                                            0
                        visible: boardPageRoot.spotlightActive && ContentSettingsController.canCustomize

                        RowLayout {
                            id: customizeRowInHero

                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.leftMargin: Theme.spaceXl
                            anchors.rightMargin: Theme.spaceXl
                            anchors.top: parent.top

                            Item {
                                Layout.fillWidth: true
                            }

                            AppButton {
                                variant: "ghost"
                                iconName: "sort-up-down"
                                text: qsTr("Customize")
                                implicitHeight: 36
                                onClicked: ContentSettingsController.openForGroup("Board")
                            }
                        }
                    }

                    Item {
                        width: parent.width
                        height: BoardController.hasContinueWatching ? cwShelf.implicitHeight + Theme.space2xl : 0
                        visible: BoardController.hasContinueWatching

                        CatalogShelf {
                            id: cwShelf

                            index: -1
                            anchors.left: parent.left
                            anchors.right: parent.right
                            horizontalInset: Theme.spaceXl
                            sectionTitle: qsTr("Continue Watching")
                            catalogIndex: -1
                            loading: false
                            errorMessage: ""
                            posterShape: "poster"
                            isContinueWatching: true
                            cardsModel: BoardController.continueWatchingModel
                            showSeeAll: true
                            onSeeAllTriggered: BoardController.seeAllContinueWatching()
                            onItemFocused: {
                                // Scroll only far enough to expose the
                                // focused shelf; leave the list put when
                                // it is already visible.
                                const shelfTop = cwShelf.mapToItem(boardList.contentItem, Qt.point(0, 0)).y;
                                const shelfBottom = shelfTop + cwShelf.height;
                                if (shelfTop < boardList.contentY) {
                                    boardList.contentY = shelfTop;
                                } else if (shelfBottom > boardList.contentY + boardList.height) {
                                    boardList.contentY = shelfBottom - boardList.height;
                                }
                            }
                            onItemSelected: (mediaId, mediaType, videoId) => BoardController.selectItem(mediaId,
                                                                                                        mediaType,
                                                                                                        videoId)
                            onItemPlayed: mediaId => BoardController.playItem(mediaId)
                            onItemDismissed: mediaId => BoardController.removeContinueWatching(mediaId)
                        }
                    }
                }

                delegate: CatalogShelf {
                    id: boardShelf

                    width: boardList.width
                    horizontalInset: Theme.spaceXl
                    showSeeAll: true
                    onItemFocused: boardList.positionViewAtIndex(boardShelf.index, ListView.Contain)
                    onVisibleTriggered: idx => BoardController.catalogVisible(idx)
                    onSeeAllTriggered: BoardController.seeAllCatalog(boardShelf.catalogIndex)
                    onItemSelected: (mediaId, mediaType, videoId) => BoardController.selectItem(mediaId, mediaType,
                                                                                                videoId)
                    onItemPlayed: mediaId => BoardController.playItem(mediaId)
                }
            }

            ColumnLayout {
                anchors.centerIn: parent
                visible: !boardPageRoot.spotlightActive && !BoardController.hasContinueWatching &&
                         !BoardController.hasSections
                spacing: Theme.spaceMd

                AppIcon {
                    Layout.alignment: Qt.AlignHCenter
                    iconName: "home-outline"
                    iconSize: 40
                    tintColor: Theme.textMuted
                }

                Text {
                    Layout.alignment: Qt.AlignHCenter
                    text: boardPageRoot.allBoardHidden ? qsTr("All Board catalogs are hidden") : (
                                                             BoardController.firstSyncComplete ? qsTr(
                                                                                                     "No catalogs found") :
                                                                                                 qsTr("Loading your catalogs..."))
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                }

                Text {
                    visible: boardPageRoot.allBoardHidden
                    Layout.alignment: Qt.AlignHCenter
                    text: qsTr("Show or reorder catalogs to bring them back to your home screen.")
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                }

                AppButton {
                    visible: boardPageRoot.allBoardHidden
                    Layout.alignment: Qt.AlignHCenter
                    variant: "primary"
                    iconName: "sort-up-down"
                    text: qsTr("Customize Catalogs")
                    onClicked: ContentSettingsController.openForGroup("Board")
                }
            }
        }
    }
}
