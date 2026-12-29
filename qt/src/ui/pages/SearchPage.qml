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
                const offlineCount = SearchController.onDeviceDownloadsModel.count;
                const failedCatalogs = SearchController.failedCatalogCount;
                let message = "";
                if (catalogsWithResults > 0) {
                    message = qsTr("%1 %2 with results for \"%3\"").arg(catalogsWithResults).arg(catalogsWithResults
                                                                                                 === 1 ? qsTr(
                                                                                                             "catalog") :
                                                                                                         qsTr("catalogs")).arg(
                                query);
                } else if (offlineCount > 0) {
                    message = qsTr("%1 offline %2 for \"%3\"").arg(offlineCount).arg(offlineCount === 1 ? qsTr("match") :
                                                                                                          qsTr("matches")).arg(
                                query);
                } else {
                    message = qsTr("No results for \"%1\"").arg(query);
                }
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

        // Offline on-device matches (available even with no network)
        ColumnLayout {
            visible: SearchController.onDeviceDownloadsModel.count > 0
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            Text {
                text: qsTr("On this device")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }

            ListView {
                id: offlineSearchList

                Layout.fillWidth: true
                Layout.preferredHeight: Math.round(88 * Theme.uiScale)
                orientation: ListView.Horizontal
                spacing: Theme.spaceMd
                clip: true
                model: SearchController.onDeviceDownloadsModel
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Downloads matching search")

                delegate: T.Button {
                    id: offlineHit

                    required property string downloadId
                    required property string title
                    required property string subtitle
                    required property string posterSource

                    width: Math.round(280 * Theme.uiScale)
                    height: offlineSearchList.height
                    padding: Theme.spaceSm
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("Play %1 offline").arg(offlineHit.title)
                    onClicked: SearchController.playDownload(offlineHit.downloadId)

                    background: RowButtonBackground {
                        hovered: offlineHit.hovered
                        down: offlineHit.down
                        focused: offlineHit.visualFocus
                        restFill: Theme.surface
                        restBorder: Theme.borderSubtle
                    }

                    contentItem: RowLayout {
                        spacing: Theme.spaceSm

                        Rectangle {
                            Layout.preferredWidth: Math.round(44 * Theme.uiScale)
                            Layout.preferredHeight: Math.round(64 * Theme.uiScale)
                            radius: Theme.radiusXs
                            color: Theme.controlBackground
                            clip: true
                            Accessible.ignored: true

                            Image {
                                anchors.fill: parent
                                visible: offlineHit.posterSource.length > 0 && status === Image.Ready
                                source: offlineHit.posterSource
                                fillMode: Image.PreserveAspectCrop
                                asynchronous: true
                                Accessible.ignored: true
                            }

                            AppIcon {
                                anchors.centerIn: parent
                                visible: offlineHit.posterSource.length === 0
                                iconName: "download"
                                iconSize: Theme.iconMd
                                tintColor: Theme.success
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2

                            Text {
                                Layout.fillWidth: true
                                text: offlineHit.title
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                            }

                            Text {
                                visible: offlineHit.subtitle.length > 0
                                Layout.fillWidth: true
                                text: offlineHit.subtitle
                                textFormat: Text.PlainText
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMicro
                                elide: Text.ElideRight
                            }

                            Text {
                                text: qsTr("Offline")
                                color: Theme.success
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMicro
                                font.weight: Font.DemiBold
                            }
                        }
                    }
                }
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
                visible: SearchController.resultsModel.count === 0 && SearchController.onDeviceDownloadsModel.count
                         === 0 && !SearchController.loading
                iconName: "search"
                title: SearchController.submittedQuery.length > 0 ? qsTr("No matching titles for \"%1\"").arg(
                                                                        SearchController.submittedQuery) : qsTr(
                                                                        "Type a movie, show, or magnet link above")
                announceOnShow: false
            }
        }
    }
}
