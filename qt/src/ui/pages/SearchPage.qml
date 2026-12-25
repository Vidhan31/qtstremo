pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: searchPageRoot

    readonly property Item pageHeading: searchResultsList

    onVisibleChanged: {
        if (visible) {
            A11y.say(searchPageRoot, qsTr("%1 page").arg(qsTr("Search")), false);
            searchResultsList.forceActiveFocus();
        }
    }

    Connections {
        target: SearchController

        function onResultsChanged(): void {
            if (!SearchController.loading && SearchController.submittedQuery.length > 0) {
                const query = SearchController.submittedQuery;
                const catalogsWithResults = SearchController.catalogsWithResults;
                const failedCatalogs = SearchController.failedCatalogCount;
                let message = catalogsWithResults === 0 ? qsTr("No results for \"%1\"").arg(query) : qsTr(
                                                              "%1 %2 with results for \"%3\"").arg(
                                                              catalogsWithResults).arg(catalogsWithResults === 1 ? qsTr(
                                                                                                                       "catalog") :
                                                                                                                   qsTr("catalogs")).arg(
                                                              query);
                if (failedCatalogs > 0) {
                    const failedText = failedCatalogs === 1 ? qsTr("%1 catalog failed to load").arg(failedCatalogs) : qsTr(
                                                                  "%1 catalogs failed to load").arg(failedCatalogs);
                    message = qsTr("%1. %2").arg(message).arg(failedText);
                }
                A11y.say(searchPageRoot, message, false);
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

        RowLayout {
            visible: SearchController.submittedQuery.length > 0 || SearchController.loading
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                id: searchHeading

                visible: SearchController.submittedQuery.length > 0
                Layout.fillWidth: true
                elide: Text.ElideRight
                text: qsTr("Search results for \"%1\"").arg(SearchController.submittedQuery)
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH1
                font.weight: Font.DemiBold
                Accessible.role: Accessible.Heading
            }

            AppBusyIndicator {
                visible: SearchController.loading
                implicitWidth: 20
                implicitHeight: 20
                accessibleLabel: qsTr("Searching")
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            ListView {
                id: searchResultsList

                anchors.fill: parent
                spacing: Theme.space2xl
                clip: true
                reuseItems: true
                boundsBehavior: Flickable.StopAtBounds
                model: SearchController.resultsModel
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Search results")

                T.ScrollBar.vertical: AppScrollBar {
                    id: searchScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: searchResultsList
                    verticalScrollBar: searchScrollBar
                }

                delegate: CatalogShelf {
                    id: searchShelf

                    width: searchResultsList.width
                    showSeeAll: false
                    onItemFocused: searchResultsList.positionViewAtIndex(searchShelf.index, ListView.Contain)
                    onRetryTriggered: idx => SearchController.catalogRetry(idx)
                    onVisibleTriggered: idx => SearchController.catalogVisible(idx)
                    onEndReached: idx => SearchController.loadNextPage(idx)
                    onItemSelected: (mediaId, mediaType, videoId) => SearchController.openItem(mediaId, mediaType,
                                                                                               videoId)
                }
            }

            Loader {
                anchors.fill: parent
                active: SearchController.loading && SearchController.resultsModel.count === 0
                visible: active

                sourceComponent: Component {
                    BoardSkeleton {
                        showHero: false
                        horizontalInset: 0
                        rightInset: 0
                        shelfCount: 2
                        Accessible.name: qsTr("Searching")
                    }
                }
            }

            PageState {
                anchors.centerIn: parent
                width: Math.min(parent.width - Theme.spaceXl * 2, Math.round(560 * Theme.uiScale))
                visible: SearchController.resultsModel.count === 0 && !SearchController.loading
                iconName: "search"
                title: SearchController.submittedQuery.length > 0 ? qsTr("No matching titles for \"%1\"").arg(
                                                                        SearchController.submittedQuery) : qsTr(
                                                                        "Type a movie, show, or magnet link above")
                announceOnShow: false
            }
        }
    }
}
