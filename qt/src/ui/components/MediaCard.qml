pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Shapes
import QtQuick.Layouts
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

    readonly property bool focusWithin: activeFocus || dismissButton.activeFocus || markWatchedButton.activeFocus
                                        || removeFromLibraryButton.activeFocus || quickPlayButton.activeFocus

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

    background: Item {}

    contentItem: ColumnLayout {
        spacing: Theme.spaceXs

        Rectangle {
            id: posterFrame

            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: mediaCardRoot.cardW
            Layout.preferredHeight: mediaCardRoot.posterH
            radius: Theme.radiusMd
            color: posterImage.status === Image.Ready ? "transparent" : Theme.surface

            AppIcon {
                anchors.centerIn: parent
                visible: posterImage.status !== Image.Ready
                iconName: mediaCardRoot.mediaType === "series" ? "episodes" : "play"
                iconSize: Theme.icon3xl
                tintColor: Theme.textMuted
            }

            Item {
                id: posterTextureContainer

                anchors.fill: parent
                visible: false
                layer.enabled: posterShape.visible
                layer.smooth: true
                Accessible.ignored: true

                Image {
                    id: posterImage

                    anchors.fill: parent
                    source: mediaCardRoot.posterSource
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: true
                    retainWhileLoading: false
                    mipmap: false
                    sourceSize.width: ThemeHelper.cappedLogicalSize(mediaCardRoot.cardW, Screen.devicePixelRatio, 512)
                    sourceSize.height: ThemeHelper.cappedLogicalSize(mediaCardRoot.posterH, Screen.devicePixelRatio,
                                                                     512)
                    scale: ((mediaCardRoot.hovered || mediaCardRoot.visualFocus) && !Theme.reducedMotion) ? 1.06 : 1.0
                    Accessible.ignored: true

                    Behavior on scale {
                        enabled: !Theme.reducedMotion
                        ScaleAnimator {
                            duration: Theme.animNormal
                            easing.type: Easing.OutCubic
                        }
                    }
                }
            }

            Shape {
                id: posterShape

                anchors.fill: posterTextureContainer
                preferredRendererType: Shape.CurveRenderer
                opacity: posterImage.status === Image.Ready ? 1.0 : 0.0
                visible: opacity > 0.0
                Accessible.ignored: true

                Behavior on opacity {
                    enabled: !Theme.reducedMotion
                    NumberAnimation {
                        duration: Theme.animFast
                    }
                }

                ShapePath {
                    strokeWidth: -1
                    strokeColor: "transparent"
                    fillItem: posterTextureContainer

                    PathRectangle {
                        x: 0
                        y: 0
                        width: posterShape.width
                        height: posterShape.height
                        radius: Theme.radiusMd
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
                width: 24
                height: 24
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

            // Continue Watching remove button
            AppIconButton {
                id: dismissButton

                visible: mediaCardRoot.dismissible && (mediaCardRoot.hovered || mediaCardRoot.focusWithin)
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
                visible: mediaCardRoot.libraryActionsEnabled && !mediaCardRoot.dismissible && (mediaCardRoot.hovered
                                                                                               || mediaCardRoot.focusWithin)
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
                    tooltipText: mediaCardRoot.showCheckmark ? qsTr("Mark as Unwatched") : qsTr("Mark as Watched")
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

                visible: mediaCardRoot.canPlay && (mediaCardRoot.hovered || mediaCardRoot.focusWithin)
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

            Layout.fillWidth: true
            Layout.preferredHeight: titleText.implicitHeight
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
