pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

ColumnLayout {
    id: catalogShelfRoot

    required property string sectionTitle
    required property int catalogIndex
    required property bool loading
    required property string errorMessage
    required property string posterShape
    required property bool isContinueWatching
    required property MediaCardListModel cardsModel
    required property bool hasNextPage
    required property bool loadingNextPage

    property bool showSeeAll: true
    // False where the host page has no reload action to offer (yet);
    // the retry button must never be a dead control.
    property bool showRetry: true
    property int horizontalInset: 0
    property int rightInset: horizontalInset
    property bool shelfCompleted: false
    // Row index injected by an enclosing ListView when this shelf is a
    // delegate; -1 for header/standalone shelves (set explicitly there).
    required property int index

    signal visibleTriggered(int index)
    signal endReached(int catalogIndex)
    signal itemFocused(int index)
    signal seeAllTriggered
    signal retryTriggered(int catalogIndex)
    signal itemSelected(string mediaId, string mediaType, string videoId)
    signal itemPlayed(string mediaId)
    signal itemDismissed(string mediaId)

    readonly property bool isLandscape: posterShape === "landscape"
    readonly property bool isSquare: posterShape === "square"
    readonly property int baseCardW: isLandscape ? Theme.cardLandscapeWidth : Theme.cardWidth
    readonly property int basePosterH: isLandscape ? Theme.cardLandscapeHeight : (isSquare ? Theme.cardSquareHeight :
                                                                                             Theme.cardPosterHeight)
    readonly property int itemCount: cardsModel !== null ? cardsModel.count : 0
    readonly property bool stretchToFill: itemCount >= 6 && shelfList.width > 0 && (itemCount * baseCardW + (itemCount
                                                                                                             - 1) * shelfList.spacing)
                                          < shelfList.width
    readonly property int resolvedCardW: {
        if (!stretchToFill) {
            return baseCardW;
        }
        const fitW = Math.floor((shelfList.width - (itemCount - 1) * shelfList.spacing) / itemCount);
        return Math.min(Math.round(baseCardW * 1.8), Math.max(baseCardW, fitW));
    }
    readonly property int resolvedPosterH: stretchToFill && baseCardW > 0 ? Math.round(basePosterH * (resolvedCardW
                                                                                                      / baseCardW)) :
                                                                            basePosterH
    // Poster + gap + two caption lines (fontCaption token scales with
    // the interface) + slack.
    readonly property int rowHeight: resolvedPosterH + Theme.spaceXs + Math.round(Theme.fontCaption * 2.8)
                                     + Theme.spaceXxs

    Accessible.role: Accessible.Grouping
    Accessible.name: sectionTitle

    function emitVisibleIfNeeded(): void {
        if (catalogShelfRoot.shelfCompleted && catalogShelfRoot.catalogIndex >= 0 && catalogShelfRoot.cardsModel
                !== null && catalogShelfRoot.cardsModel.count === 0) {
            catalogShelfRoot.visibleTriggered(catalogShelfRoot.catalogIndex);
        }
    }

    function checkEndReached(): void {
        if (!catalogShelfRoot.hasNextPage || catalogShelfRoot.loadingNextPage || catalogShelfRoot.loading
                || catalogShelfRoot.catalogIndex < 0 || catalogShelfRoot.cardsModel === null
                || catalogShelfRoot.cardsModel.count === 0) {
            return;
        }
        if (shelfList.contentWidth <= shelfList.width || shelfList.contentX + shelfList.width >= shelfList.contentWidth
                - 400) {
            catalogShelfRoot.endReached(catalogShelfRoot.catalogIndex);
        }
    }

    spacing: Theme.spaceMd
    ListView.onReused: {
        shelfList.contentX = 0;
        shelfList.currentIndex = 0;
    }
    Component.onCompleted: {
        catalogShelfRoot.shelfCompleted = true;
        catalogShelfRoot.emitVisibleIfNeeded();
    }
    onCatalogIndexChanged: catalogShelfRoot.emitVisibleIfNeeded()
    onHasNextPageChanged: {
        if (catalogShelfRoot.hasNextPage) {
            catalogShelfRoot.checkEndReached();
        }
    }
    onLoadingChanged: {
        if (catalogShelfRoot.loading) {
            catalogShelfRoot.emitVisibleIfNeeded();
        }
    }
    onVisibleChanged: {
        if (catalogShelfRoot.visible) {
            catalogShelfRoot.emitVisibleIfNeeded();
        }
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: catalogShelfRoot.horizontalInset
        Layout.rightMargin: catalogShelfRoot.rightInset
        spacing: Theme.spaceMd

        Text {
            Layout.fillWidth: true
            Accessible.role: Accessible.Heading
            text: catalogShelfRoot.sectionTitle
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH2
            font.weight: Font.Medium
            elide: Text.ElideRight
        }

        T.Button {
            id: seeAllButton
            objectName: "catalogSeeAllButton"

            visible: catalogShelfRoot.showSeeAll && catalogShelfRoot.cardsModel !== null
                     && catalogShelfRoot.cardsModel.count > 0
            text: qsTr("See All")
            implicitWidth: implicitContentWidth + leftPadding + rightPadding
            implicitHeight: Math.max(Theme.touchTargetMin, implicitContentHeight + topPadding + bottomPadding)
            Layout.minimumWidth: seeAllButton.implicitWidth
            focusPolicy: Qt.StrongFocus
            padding: Theme.spaceSm
            Accessible.role: Accessible.Button
            Accessible.name: qsTr("See All %1").arg(catalogShelfRoot.sectionTitle)
            onClicked: catalogShelfRoot.seeAllTriggered()

            background: Rectangle {
                radius: Theme.radiusSm
                color: seeAllButton.hovered ? Theme.overlayHover : "transparent"
                border.color: seeAllButton.visualFocus ? Theme.focusRingColor : "transparent"
                border.width: seeAllButton.visualFocus ? Theme.focusRingWidth : 0
            }

            contentItem: RowLayout {
                spacing: Theme.spaceXxs

                Text {
                    text: seeAllButton.text
                    color: seeAllButton.hovered ? Theme.textPrimary : Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    font.weight: Font.Medium
                }

                AppIcon {
                    iconName: "chevron-forward"
                    iconSize: Theme.iconXs
                    tintColor: seeAllButton.hovered ? Theme.textPrimary : Theme.textSecondary
                }
            }
        }
    }

    Text {
        visible: catalogShelfRoot.errorMessage.length > 0 && !catalogShelfRoot.loading
        Layout.fillWidth: true
        Layout.leftMargin: catalogShelfRoot.horizontalInset
        Layout.rightMargin: catalogShelfRoot.rightInset
        Accessible.role: Accessible.AlertMessage
        Accessible.name: qsTr("Error loading %1").arg(catalogShelfRoot.sectionTitle)
        Accessible.description: catalogShelfRoot.errorMessage
        text: catalogShelfRoot.errorMessage
        color: Theme.danger
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        lineHeight: Theme.lineHeightBody
        wrapMode: Text.WordWrap
    }

    AppButton {
        visible: catalogShelfRoot.showRetry && catalogShelfRoot.errorMessage.length > 0 && !catalogShelfRoot.loading
        Layout.alignment: Qt.AlignLeft
        Layout.leftMargin: catalogShelfRoot.horizontalInset
        text: qsTr("Retry")
        accessibleName: qsTr("Retry loading %1").arg(catalogShelfRoot.sectionTitle)
        onClicked: catalogShelfRoot.retryTriggered(catalogShelfRoot.catalogIndex)
    }

    Loader {
        active: catalogShelfRoot.loading && (catalogShelfRoot.cardsModel === null || catalogShelfRoot.cardsModel.count
                                             === 0)
        visible: active
        Layout.leftMargin: catalogShelfRoot.horizontalInset
        Layout.rightMargin: catalogShelfRoot.rightInset

        sourceComponent: Component {
            RowLayout {
                spacing: Theme.spaceMd

                Repeater {
                    model: 6

                    delegate: SkeletonBlock {
                        required property int index

                        implicitWidth: catalogShelfRoot.isLandscape ? Theme.cardLandscapeWidth : Theme.cardWidth
                        implicitHeight: catalogShelfRoot.isLandscape ? Theme.cardLandscapeHeight : (
                                                                           catalogShelfRoot.isSquare
                                                                           ? Theme.cardSquareHeight :
                                                                             Theme.cardPosterHeight)
                        radius: Theme.radiusMd
                    }
                }
            }
        }
    }

    ListView {
        id: shelfList

        visible: catalogShelfRoot.cardsModel !== null && catalogShelfRoot.cardsModel.count > 0
        Layout.fillWidth: true
        Layout.leftMargin: catalogShelfRoot.horizontalInset
        Layout.rightMargin: catalogShelfRoot.rightInset
        Layout.preferredHeight: catalogShelfRoot.rowHeight
        orientation: ListView.Horizontal
        spacing: Theme.spaceLg
        clip: true
        cacheBuffer: 400
        reuseItems: true
        boundsBehavior: Flickable.StopAtBounds
        highlightFollowsCurrentItem: true
        keyNavigationEnabled: true
        onContentXChanged: catalogShelfRoot.checkEndReached()
        onContentWidthChanged: catalogShelfRoot.checkEndReached()
        onCountChanged: catalogShelfRoot.checkEndReached()
        Accessible.role: Accessible.List
        Accessible.name: catalogShelfRoot.sectionTitle
        model: catalogShelfRoot.cardsModel

        delegate: MediaCard {
            landscape: catalogShelfRoot.isLandscape
            square: catalogShelfRoot.isSquare
            dismissible: catalogShelfRoot.isContinueWatching
            cardWidthOverride: catalogShelfRoot.resolvedCardW
            posterHeightOverride: catalogShelfRoot.resolvedPosterH
            focusPolicy: shelfList.currentIndex === index ? Qt.StrongFocus : Qt.NoFocus
            onActiveFocusChanged: {
                if (activeFocus) {
                    shelfList.currentIndex = index;
                    shelfList.positionViewAtIndex(index, ListView.Contain);
                    catalogShelfRoot.itemFocused(index);
                }
            }
            onClicked: catalogShelfRoot.itemSelected(mediaId, mediaType, videoId)
            onActivated: catalogShelfRoot.itemSelected(mediaId, mediaType, videoId)
            onPlayRequested: {
                if (catalogShelfRoot.isContinueWatching) {
                    catalogShelfRoot.itemPlayed(mediaId);
                } else {
                    catalogShelfRoot.itemSelected(mediaId, mediaType, videoId);
                }
            }
            onDismissRequested: catalogShelfRoot.itemDismissed(mediaId)
        }
    }

    RowLayout {
        visible: catalogShelfRoot.loadingNextPage && catalogShelfRoot.cardsModel !== null
                 && catalogShelfRoot.cardsModel.count > 0

        Layout.alignment: Qt.AlignHCenter
        spacing: Theme.spaceSm

        AppBusyIndicator {
            implicitWidth: 16
            implicitHeight: 16
        }

        Text {
            text: qsTr("Loading more results...")
            textFormat: Text.PlainText
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMicro
        }
    }
}
