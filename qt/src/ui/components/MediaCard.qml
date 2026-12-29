pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Button {
    id: mediaCardRoot

    required property int index
    required property string mediaId
    required property string mediaType
    required property string videoId
    required property string title
    required property string posterSource
    required property string description
    required property bool showCheckmark
    required property bool showProgress
    required property real progressValue
    required property int newVideos
    required property bool canPlay

    property bool landscape: false
    property bool square: false
    property bool selected: false
    property bool dismissible: false
    property bool libraryActionsEnabled: false
    required property bool isOfflineAvailable
    property int cardWidthOverride: 0
    property int posterHeightOverride: 0

    signal activated
    signal playRequested
    signal dismissRequested
    signal toggleWatchedRequested
    signal removeRequested

    readonly property int cardW: cardWidthOverride > 0 ? cardWidthOverride : (landscape ? Theme.cardLandscapeWidth :
                                                                                          Theme.cardWidth)

    readonly property int posterH: posterHeightOverride > 0 ? posterHeightOverride : (landscape
                                                                                      ? Theme.cardLandscapeHeight : (
                                                                                            square ? Theme.cardSquareHeight :
                                                                                                     Theme.cardPosterHeight))

    property bool hoverControlsFocused: false
    property bool hoverActionsActive: false

    readonly property bool hasHoverActions: mediaCardRoot.dismissible || mediaCardRoot.libraryActionsEnabled
                                            || mediaCardRoot.canPlay
    readonly property bool wantHoverActions: mediaCardRoot.hasHoverActions && (mediaCardRoot.hovered
                                                                               || mediaCardRoot.focusWithin)
    readonly property bool focusWithin: activeFocus || hoverControlsFocused

    function syncHoverActions(): void {
        if (!mediaCardRoot.wantHoverActions) {
            mediaCardRoot.hoverActionsActive = false;
        }
    }

    onWantHoverActionsChanged: {
        if (mediaCardRoot.wantHoverActions) {
            hoverUnloadTimer.stop();
            mediaCardRoot.hoverActionsActive = true;
        } else {
            // Defer unloading by one event-loop turn so Tab moving between
            // the card and one of its child action buttons never tears down
            // the Loader between activeFocusChanged(false) and (true).
            hoverUnloadTimer.start();
        }
    }

    Timer {
        id: hoverUnloadTimer

        interval: 0
        repeat: false
        onTriggered: mediaCardRoot.syncHoverActions()
    }

    readonly property string accessibleDescription: {
        var text = mediaCardRoot.description;
        if (mediaCardRoot.showCheckmark) {
            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(qsTr("Watched")) : qsTr("Watched");
        }
        if (mediaCardRoot.showProgress && mediaCardRoot.progressValue > 0.0) {
            const progressText = qsTr("Progress %1%").arg(Math.round(mediaCardRoot.progressValue * 100));
            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(progressText) : progressText;
        }
        if (mediaCardRoot.newVideos > 0) {
            const newEpisodesText = qsTr("%1 new episodes").arg(mediaCardRoot.newVideos);
            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(newEpisodesText) : newEpisodesText;
        }
        if (mediaCardRoot.isOfflineAvailable) {
            text = text.length > 0 ? qsTr("%1. %2").arg(text).arg(qsTr("Available offline")) : qsTr(
                                         "Available offline");
        }
        return text;
    }

    implicitWidth: cardW
    implicitHeight: posterH + Theme.spaceXs + titleText.implicitHeight
    width: cardW
    height: implicitHeight
    padding: 0
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: title
    Accessible.description: mediaCardRoot.accessibleDescription
    Accessible.selectable: true
    Accessible.selected: mediaCardRoot.selected

    HoverHandler {
        cursorShape: Qt.PointingHandCursor
    }

    onDoubleClicked: mediaCardRoot.activated()
    Keys.onReturnPressed: event => {
        mediaCardRoot.activated();
        event.accepted = true;
    }
    Keys.onEnterPressed: event => {
        mediaCardRoot.activated();
        event.accepted = true;
    }
    Keys.onSpacePressed: event => {
        mediaCardRoot.activated();
        event.accepted = true;
    }

    background: Item {}

    contentItem: Item {
        Rectangle {
            id: posterFrame

            anchors.top: parent.top
            anchors.horizontalCenter: parent.horizontalCenter
            width: mediaCardRoot.cardW
            height: mediaCardRoot.posterH
            radius: Theme.radiusMd
            color: posterImage.ready ? "transparent" : Theme.surface

            AppIcon {
                anchors.centerIn: parent
                visible: !posterImage.ready
                iconName: mediaCardRoot.mediaType === "series" ? "episodes" : "play"
                iconSize: Theme.icon3xl
                tintColor: Theme.textMuted
            }

            RoundedImage {
                id: posterImage

                anchors.fill: parent
                sourceUrl: mediaCardRoot.posterSource
                radius: Theme.radiusMd
                asynchronous: true
                cache: true
                retainWhileLoading: false
                mipmap: false
                sourceMaxWidth: ThemeHelper.cappedLogicalSize(mediaCardRoot.cardW, Screen.devicePixelRatio, 512)
                sourceMaxHeight: ThemeHelper.cappedLogicalSize(mediaCardRoot.posterH, Screen.devicePixelRatio, 512)
                zoom: ((mediaCardRoot.hovered || mediaCardRoot.visualFocus) && !Theme.reducedMotion) ? 1.06 : 1.0

                Behavior on zoom {
                    enabled: !Theme.reducedMotion
                    NumberAnimation {
                        duration: Theme.animNormal
                        easing.type: Easing.OutCubic
                    }
                }
            }

            // Selection / focus / high-contrast border frame
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusMd
                color: "transparent"
                border.color: (mediaCardRoot.selected || mediaCardRoot.visualFocus) ? Theme.focusRingColor : (
                                                                                          Theme.highContrast
                                                                                          ? Theme.borderSubtle :
                                                                                            "transparent")
                border.width: (mediaCardRoot.selected || mediaCardRoot.visualFocus) ? Theme.focusRingWidth : (
                                                                                          Theme.highContrast
                                                                                          ? Theme.borderWidth : 0)

                Accessible.ignored: true
            }

            // Watched badge (state is exposed via the card description)
            Rectangle {
                visible: mediaCardRoot.showCheckmark
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: Theme.spaceSm
                width: Theme.badgeHeight
                height: Theme.badgeHeight
                radius: width / 2
                color: Theme.accent
                Accessible.ignored: true

                AppIcon {
                    anchors.centerIn: parent
                    iconName: "checkmark"
                    iconSize: Theme.iconSm
                    tintColor: Theme.textOnAccent
                }
            }

            // New episodes badge (count is exposed via the card description)
            Rectangle {
                visible: mediaCardRoot.newVideos > 0 && !mediaCardRoot.showCheckmark
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: Theme.spaceSm
                height: 22
                width: Math.max(24, newLabel.implicitWidth + 12)
                radius: height / 2
                color: Theme.accent
                Accessible.ignored: true

                Text {
                    id: newLabel

                    anchors.centerIn: parent
                    text: "+" + mediaCardRoot.newVideos
                    Accessible.ignored: true
                    color: Theme.textOnAccent
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMicro
                    font.weight: Font.Bold
                }
            }

            // Offline availability badge
            Rectangle {
                visible: mediaCardRoot.isOfflineAvailable
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.margins: Theme.spaceSm
                width: Theme.badgeHeight
                height: Theme.badgeHeight
                radius: width / 2
                color: Theme.successFill
                Accessible.ignored: true

                AppIcon {
                    anchors.centerIn: parent
                    iconName: "download"
                    iconSize: Theme.iconXs
                    tintColor: Theme.textOnAccent
                }
            }

            // Hover/focus action buttons are instantiated lazily so idle
            // cards in scrolling lists/grids carry zero ToolTip/TextMetrics
            // or icon-button overhead.
            Loader {
                id: hoverActionsLoader

                anchors.fill: parent
                active: mediaCardRoot.hoverActionsActive

                onActiveChanged: {
                    if (!active) {
                        mediaCardRoot.hoverControlsFocused = false;
                    }
                }

                sourceComponent: Component {
                    Item {
                        id: hoverActionsRoot

                        readonly property bool anyFocused: dismissButton.activeFocus || markWatchedButton.activeFocus
                                                           || removeFromLibraryButton.activeFocus
                                                           || quickPlayButton.activeFocus

                        onAnyFocusedChanged: mediaCardRoot.hoverControlsFocused = anyFocused
                        Component.onDestruction: mediaCardRoot.hoverControlsFocused = false

                        AppIconButton {
                            id: dismissButton

                            visible: mediaCardRoot.dismissible
                            anchors.top: parent.top
                            anchors.left: parent.left
                            anchors.margins: Theme.spaceSm
                            iconName: "close"
                            iconSize: Theme.iconXs
                            buttonSize: Theme.touchTargetMin
                            fillColor: Theme.scrim
                            tooltipText: qsTr("Remove from Continue Watching")
                            onClicked: mediaCardRoot.dismissRequested()
                        }

                        // Library card hover actions (mark watched/unwatched, remove from library)
                        Row {
                            visible: mediaCardRoot.libraryActionsEnabled && !mediaCardRoot.dismissible
                            anchors.top: parent.top
                            anchors.left: parent.left
                            anchors.margins: Theme.spaceSm
                            spacing: Theme.spaceXs

                            AppIconButton {
                                id: markWatchedButton

                                iconName: mediaCardRoot.showCheckmark ? "eye-off" : "eye"
                                iconSize: Theme.iconSm
                                buttonSize: Theme.touchTargetMin
                                fillColor: Theme.scrim
                                tooltipText: mediaCardRoot.showCheckmark ? qsTr("Mark as Unwatched") : qsTr(
                                                                               "Mark as Watched")
                                onClicked: mediaCardRoot.toggleWatchedRequested()
                            }

                            AppIconButton {
                                id: removeFromLibraryButton

                                iconName: "remove-from-library"
                                iconSize: Theme.iconSm
                                buttonSize: Theme.touchTargetMin
                                fillColor: Theme.scrim
                                hoverColor: Theme.danger
                                tooltipText: qsTr("Remove from Library")
                                onClicked: mediaCardRoot.removeRequested()
                            }
                        }

                        // Quick play button on hover
                        AppIconButton {
                            id: quickPlayButton

                            visible: mediaCardRoot.canPlay
                            anchors.centerIn: parent
                            iconName: "play"
                            iconSize: Theme.icon2xl
                            buttonSize: Math.round(58 * Theme.uiScale)
                            fillColor: Theme.scrim
                            hoverColor: Theme.accent
                            pressedColor: Theme.accentPressed
                            iconColor: Theme.textOnAccent
                            tooltipText: qsTr("Play %1").arg(mediaCardRoot.title)
                            onClicked: mediaCardRoot.playRequested()
                        }
                    }
                }
            }

            // Progress bar (progress is exposed via the card description)
            Rectangle {
                visible: mediaCardRoot.showProgress && mediaCardRoot.progressValue > 0.0
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: Theme.spaceSm
                height: 4
                radius: height / 2
                color: Theme.scrim
                Accessible.ignored: true

                Rectangle {
                    anchors.left: parent.left
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    radius: 2
                    width: Math.max(4, parent.width * Math.min(1.0, Math.max(0.0, mediaCardRoot.progressValue)))
                    color: Theme.textPrimary
                }
            }
        }

        Text {
            id: titleText

            anchors.top: posterFrame.bottom
            anchors.topMargin: Theme.spaceXs
            anchors.left: parent.left
            anchors.right: parent.right
            height: titleText.implicitHeight
            text: mediaCardRoot.title
            textFormat: Text.PlainText
            Accessible.ignored: true
            color: (mediaCardRoot.selected || mediaCardRoot.hovered || mediaCardRoot.visualFocus) ? Theme.textPrimary :
                                                                                                    Theme.textCardTitle
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            font.weight: mediaCardRoot.selected ? Font.DemiBold : Font.Normal
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignTop
            maximumLineCount: 2
            wrapMode: Text.Wrap
            elide: Text.ElideRight
        }
    }
}
