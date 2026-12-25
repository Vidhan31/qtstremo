pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: spotlightHeroRoot

    // True only while the hero actually intersects the viewport (the
    // parent supplies this from its scroll position). Page visibility
    // alone is not enough: a hero scrolled away must not keep
    // auto-advancing slides nobody can see.
    property bool inViewport: true
    property int currentIndex: 0
    property bool paused: false
    property int contentLeftInset: Theme.spaceXl
    property Item activeSlideActionItem: null
    // True while keyboard focus is on any slide or carousel control.
    // Kept in sync by each control's onActiveFocusChanged handler
    // because slide buttons live inside the Repeater delegate, so a
    // single binding at this level cannot reference them (unlike
    // MediaCard, whose buttons are direct children).
    property bool focusWithin: false

    readonly property bool controlsHovered: carouselHoverHandler.hovered
    readonly property bool heroHovered: heroHoverHandler.hovered
    readonly property bool autoAdvanceAllowed: spotlightHeroRoot.inViewport && !spotlightHeroRoot.paused &&
                                               !spotlightHeroRoot.focusWithin && !spotlightHeroRoot.controlsHovered &&
                                               !Theme.reducedMotion && spotlightHeroRoot.slideCount > 1
    readonly property int slideCount: BoardController.spotlightModel.count

    function restartAutoAdvanceIfAllowed(): void {
        if (spotlightHeroRoot.autoAdvanceAllowed) {
            rotateTimer.restart();
        }
    }
    readonly property bool isLoading: BoardController.spotlightEnabled && BoardController.spotlightLoading
                                      && slideCount === 0

    function clampIndex(): void {
        if (slideCount <= 0) {
            currentIndex = 0;
        } else if (currentIndex >= slideCount) {
            currentIndex = 0;
        } else if (currentIndex < 0) {
            currentIndex = slideCount - 1;
        }
    }

    function nextSlide(): void {
        if (slideCount <= 1) {
            return;
        }
        currentIndex = (currentIndex + 1) % slideCount;
        spotlightHeroRoot.restartAutoAdvanceIfAllowed();
    }

    function previousSlide(): void {
        if (slideCount <= 1) {
            return;
        }
        currentIndex = (currentIndex - 1 + slideCount) % slideCount;
        spotlightHeroRoot.restartAutoAdvanceIfAllowed();
    }

    function goToSlide(idx: int): void {
        if (idx < 0 || idx >= slideCount) {
            return;
        }
        currentIndex = idx;
        spotlightHeroRoot.restartAutoAdvanceIfAllowed();
    }

    clip: true

    onSlideCountChanged: clampIndex()

    HoverHandler {
        id: heroHoverHandler
    }

    Timer {
        id: rotateTimer

        interval: 8000
        repeat: true
        running: spotlightHeroRoot.autoAdvanceAllowed
        onTriggered: {
            if (spotlightHeroRoot.slideCount > 1) {
                spotlightHeroRoot.currentIndex = (spotlightHeroRoot.currentIndex + 1) % spotlightHeroRoot.slideCount;
            }
        }
    }

    // Loading state while spotlight pages are first fetching
    Item {
        anchors.fill: parent
        visible: spotlightHeroRoot.isLoading
        Accessible.role: Accessible.ProgressBar
        Accessible.name: qsTr("Loading spotlight")

        SkeletonBlock {
            anchors.fill: parent
            radius: 0
        }

        Rectangle {
            anchors.fill: parent
            Accessible.ignored: true
            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: "transparent"
                }
                GradientStop {
                    position: 0.55
                    color: Theme.imageScrimWeak
                }
                GradientStop {
                    position: 1.0
                    color: Theme.background
                }
            }
        }

        Column {
            anchors.left: parent.left
            anchors.leftMargin: spotlightHeroRoot.contentLeftInset
            anchors.bottom: parent.bottom
            anchors.bottomMargin: Theme.space2xl
            width: Math.min(parent.width - spotlightHeroRoot.contentLeftInset - Theme.spaceXl, 520)
            spacing: Theme.spaceMd

            SkeletonBlock {
                width: Math.round(parent.width * 0.62)
                height: 36
                radius: Theme.radiusSm
            }

            Row {
                spacing: Theme.spaceSm

                SkeletonBlock {
                    width: 64
                    height: 22
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    width: 82
                    height: 22
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    width: 54
                    height: 22
                    radius: Theme.radiusPill
                }
            }

            Column {
                width: parent.width
                spacing: Theme.spaceXs

                SkeletonBlock {
                    width: parent.width
                    height: 14
                    radius: Theme.radiusXs
                }

                SkeletonBlock {
                    width: Math.round(parent.width * 0.78)
                    height: 14
                    radius: Theme.radiusXs
                }
            }

            Row {
                spacing: Theme.spaceMd

                SkeletonBlock {
                    width: 132
                    height: Theme.heroButtonHeight
                    radius: Theme.radiusMd
                }

                SkeletonBlock {
                    width: 112
                    height: Theme.heroButtonHeight
                    radius: Theme.radiusMd
                }
            }
        }
    }

    // Active spotlight slides (up to 6 items from stremio-core)
    Repeater {
        model: BoardController.spotlightModel

        delegate: Item {
            id: slideItem

            required property int index
            required property string mediaId
            required property string mediaType
            required property string videoId
            required property string title
            required property string logoSource
            required property string backgroundSource
            required property string posterSource
            required property string description
            required property string releaseInfo
            required property string runtime
            required property string imdbRating
            required property string genresText
            required property bool inLibrary
            required property bool hasTrailer

            readonly property bool isActive: slideItem.index === spotlightHeroRoot.currentIndex
            property real contentOffsetX: isActive ? 0 : (ThemeHelper.systemRightToLeft ? -16 : 16)
            readonly property bool isAdjacent: spotlightHeroRoot.slideCount > 1 && (slideItem.index === (
                                                                                        spotlightHeroRoot.currentIndex
                                                                                        + 1) % spotlightHeroRoot.slideCount
                                                                                    || slideItem.index === (
                                                                                        spotlightHeroRoot.currentIndex
                                                                                        - 1 + spotlightHeroRoot.slideCount)
                                                                                    % spotlightHeroRoot.slideCount)

            Behavior on contentOffsetX {
                enabled: !Theme.reducedMotion
                NumberAnimation {
                    duration: Theme.animSlow
                    easing.type: Easing.OutCubic
                }
            }
            onIsActiveChanged: {
                if (isActive) {
                    spotlightHeroRoot.activeSlideActionItem = watchButton;
                }
            }
            Component.onCompleted: {
                if (isActive) {
                    spotlightHeroRoot.activeSlideActionItem = watchButton;
                }
            }
            readonly property string resolvedBackdrop: slideItem.backgroundSource.length > 0
                                                       ? slideItem.backgroundSource : slideItem.posterSource

            anchors.fill: parent
            opacity: isActive ? 1.0 : 0.0
            visible: opacity > 0.0
            enabled: isActive
            z: isActive ? 1 : 0
            Accessible.role: Accessible.Grouping
            Accessible.name: slideItem.title
            Accessible.ignored: !slideItem.isActive

            Behavior on opacity {
                enabled: !Theme.reducedMotion
                NumberAnimation {
                    duration: Theme.animSlow
                    easing.type: Easing.InOutCubic
                }
            }

            SkeletonBlock {
                anchors.fill: parent
                radius: 0
                visible: spotlightBackdropImage.status !== Image.Ready
                shimmerEnabled: spotlightBackdropImage.status === Image.Loading
            }

            Image {
                id: spotlightBackdropImage

                objectName: "spotlightBackdropImage"
                anchors.fill: parent
                source: (slideItem.isActive || slideItem.visible || slideItem.isAdjacent) ? slideItem.resolvedBackdrop :
                                                                                            ""
                fillMode: Image.PreserveAspectCrop
                verticalAlignment: Image.AlignTop
                asynchronous: true
                cache: true
                retainWhileLoading: true
                sourceSize.width: ThemeHelper.cappedLogicalSize(1920, Screen.devicePixelRatio, 1920)
                sourceSize.height: ThemeHelper.cappedLogicalSize(1080, Screen.devicePixelRatio, 1080)
                scale: (spotlightHeroRoot.heroHovered && !Theme.reducedMotion) ? 1.04 : 1.0
                Accessible.ignored: true

                Behavior on scale {
                    enabled: !Theme.reducedMotion
                    ScaleAnimator {
                        duration: Theme.animSlow
                        easing.type: Easing.OutCubic
                    }
                }
            }

            // Left-to-right readability scrim (mirrored under RTL so it
            // stays under the text column)
            Rectangle {
                anchors.fill: parent
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop {
                        position: ThemeHelper.systemRightToLeft ? 1.0 : 0.0
                        color: Theme.imageScrimVeryStrong
                    }
                    GradientStop {
                        position: ThemeHelper.systemRightToLeft ? 0.64 : 0.36
                        color: Theme.imageScrimStrong
                    }
                    GradientStop {
                        position: ThemeHelper.systemRightToLeft ? 0.32 : 0.68
                        color: Theme.imageScrimWeak
                    }
                    GradientStop {
                        position: ThemeHelper.systemRightToLeft ? 0.0 : 1.0
                        color: "transparent"
                    }
                }
            }

            // Bottom blend scrim into Theme.background
            Rectangle {
                anchors.fill: parent
                gradient: Gradient {
                    GradientStop {
                        position: 0.0
                        color: Theme.imageScrimLow
                    }
                    GradientStop {
                        position: 0.3
                        color: "transparent"
                    }
                    GradientStop {
                        position: 0.72
                        color: Theme.imageScrimMedium
                    }
                    GradientStop {
                        position: 1.0
                        color: Theme.background
                    }
                }
            }

            Item {
                anchors.left: parent.left
                anchors.leftMargin: spotlightHeroRoot.contentLeftInset
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.space2xl
                anchors.topMargin: Theme.topBarHeight + Theme.spaceMd
                width: Math.min(540, Math.max(280, parent.width - spotlightHeroRoot.contentLeftInset - Theme.spaceXl
                                              - 220))
                height: slideContentColumn.implicitHeight

                transform: Translate {
                    x: slideItem.contentOffsetX
                }

                ColumnLayout {
                    id: slideContentColumn

                    anchors.fill: parent
                    spacing: Theme.spaceMd

                    // Logo or title fallback
                    Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: slideLogo.visible ? Math.min(96, slideLogo.implicitHeight > 0
                                                                             ? slideLogo.implicitHeight : 96) :
                                                                    slideTitle.implicitHeight

                        Image {
                            id: slideLogo

                            anchors.left: parent.left
                            anchors.bottom: parent.bottom
                            width: Math.min(parent.width, 360)
                            height: 96
                            source: (slideItem.isActive || slideItem.visible || slideItem.isAdjacent)
                                    ? slideItem.logoSource : ""
                            fillMode: Image.PreserveAspectFit
                            horizontalAlignment: Image.AlignLeft
                            verticalAlignment: Image.AlignBottom
                            asynchronous: true
                            cache: true
                            retainWhileLoading: false
                            sourceSize.width: ThemeHelper.cappedLogicalSize(360, Screen.devicePixelRatio, 720)
                            sourceSize.height: ThemeHelper.cappedLogicalSize(96, Screen.devicePixelRatio, 192)
                            visible: slideItem.logoSource.length > 0 && status === Image.Ready
                            Accessible.ignored: true
                        }

                        Text {
                            id: slideTitle

                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            visible: !slideLogo.visible
                            text: slideItem.title
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontDisplay
                            font.weight: Font.DemiBold
                            maximumLineCount: 2
                            elide: Text.ElideRight
                            wrapMode: Text.WordWrap
                        }
                    }

                    // Metadata line: releaseInfo, runtime, IMDb rating, genres
                    Flow {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd
                        visible: slideItem.releaseInfo.length > 0 || slideItem.runtime.length > 0
                                 || slideItem.imdbRating.length > 0 || slideItem.genresText.length > 0

                        Text {
                            visible: slideItem.releaseInfo.length > 0
                            text: slideItem.releaseInfo
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.Medium
                        }

                        Text {
                            visible: slideItem.runtime.length > 0
                            text: slideItem.runtime
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.Medium
                        }

                        RowLayout {
                            visible: slideItem.imdbRating.length > 0
                            spacing: Theme.spaceXs

                            Text {
                                text: slideItem.imdbRating
                                textFormat: Text.PlainText
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                font.weight: Font.DemiBold
                            }

                            AppBadge {
                                text: "IMDb"
                                fillColor: Theme.imdbYellow
                                labelColor: Theme.textOnLight
                                badgeRadius: Theme.radiusXs
                                horizontalPadding: Theme.spaceXxs
                                verticalPadding: Theme.spaceXxs
                                labelWeight: Font.Black
                            }
                        }

                        Text {
                            visible: slideItem.genresText.length > 0
                            width: Math.min(implicitWidth, Math.round(220 * Theme.uiScale))
                            text: slideItem.genresText
                            textFormat: Text.PlainText
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            elide: Text.ElideRight
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: slideItem.description.length > 0
                        text: slideItem.description
                        textFormat: Text.PlainText
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                        lineHeight: 1.4
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        wrapMode: Text.WordWrap
                    }

                    RowLayout {
                        spacing: Theme.spaceMd
                        Layout.topMargin: Theme.spaceXs

                        AppButton {
                            id: watchButton

                            objectName: slideItem.isActive ? "spotlightWatchButton" : ""
                            variant: "primary"
                            theatre: true
                            iconName: "play"
                            text: qsTr("Watch")
                            buttonRadius: Theme.radiusPill
                            onActiveFocusChanged: spotlightHeroRoot.focusWithin = watchButton.activeFocus
                                                  || libraryButton.activeFocus
                            onClicked: BoardController.selectItem(slideItem.mediaId, slideItem.mediaType,
                                                                  slideItem.videoId)
                        }

                        AppIconButton {
                            id: libraryButton

                            objectName: slideItem.isActive ? "spotlightLibraryButton" : ""
                            iconName: slideItem.inLibrary ? "remove-from-library" : "add-to-library"
                            iconSize: Theme.iconXl
                            buttonSize: Theme.heroIconButtonSize
                            fillColor: Theme.overlay
                            hoverColor: Theme.overlayHover
                            pressedColor: Theme.overlayPressed
                            iconColor: slideItem.inLibrary ? Theme.accent : Theme.textPrimary
                            tooltipText: slideItem.inLibrary ? qsTr("Remove from Library") : qsTr("Add to Library")
                            accessibleName: slideItem.inLibrary ? qsTr("Remove from Library") : qsTr("Add to Library")
                            onActiveFocusChanged: spotlightHeroRoot.focusWithin = watchButton.activeFocus
                                                  || libraryButton.activeFocus
                            onClicked: BoardController.toggleSpotlightLibrary(slideItem.mediaId)
                        }

                        AppIconButton {
                            objectName: slideItem.isActive ? "spotlightTrailerButton" : ""
                            // Hidden until a route can actually play
                            // trailers: the player route is still the
                            // non-playing placeholder, and there is no
                            // trailer-preview surface to send this to yet.
                            visible: false
                            iconName: "trailer"
                            iconSize: Theme.iconXl
                            buttonSize: Theme.heroIconButtonSize
                            fillColor: Theme.overlay
                            hoverColor: Theme.overlayHover
                            pressedColor: Theme.overlayPressed
                            tooltipText: qsTr("Watch Trailer")
                            accessibleName: qsTr("Watch Trailer")
                            onClicked: BoardController.playSpotlightTrailer(slideItem.mediaId)
                        }
                    }
                }
            }
        }
    }

    // Bottom-right carousel controls (<, dots, >, pause/play)
    RowLayout {
        id: carouselControls

        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceXl
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.space2xl
        visible: spotlightHeroRoot.slideCount > 1
        spacing: Theme.spaceSm
        z: 2

        HoverHandler {
            id: carouselHoverHandler
        }

        AppIconButton {
            id: prevSlideButton

            objectName: "spotlightPrevButton"
            iconName: "chevron-back"
            iconSize: Theme.iconLg
            buttonSize: Theme.controlHeight
            fillColor: Theme.overlay
            hoverColor: Theme.overlayHover
            pressedColor: Theme.overlayPressed
            tooltipText: qsTr("Previous spotlight item")
            accessibleName: qsTr("Previous spotlight item")
            onActiveFocusChanged: spotlightHeroRoot.focusWithin = prevSlideButton.activeFocus
                                  || nextSlideButton.activeFocus || pauseSlideButton.activeFocus
            onClicked: spotlightHeroRoot.previousSlide()
        }

        Row {
            spacing: 6
            Layout.alignment: Qt.AlignVCenter

            Repeater {
                model: spotlightHeroRoot.slideCount

                delegate: T.AbstractButton {
                    id: dotButton

                    required property int index
                    readonly property bool active: dotButton.index === spotlightHeroRoot.currentIndex

                    implicitWidth: 36
                    implicitHeight: Theme.touchTargetMin
                    focusPolicy: Qt.StrongFocus
                    Accessible.role: Accessible.Button
                    Accessible.name: qsTr("Spotlight item %1 of %2").arg(dotButton.index + 1).arg(
                                         spotlightHeroRoot.slideCount)
                    Accessible.selectable: true
                    Accessible.selected: dotButton.active
                    onActiveFocusChanged: spotlightHeroRoot.focusWithin = dotButton.activeFocus
                    onClicked: spotlightHeroRoot.goToSlide(dotButton.index)

                    contentItem: Item {
                        Rectangle {
                            anchors.centerIn: parent
                            width: dotButton.active ? 24 : 8
                            height: 4
                            radius: Theme.radiusPill
                            color: dotButton.active ? Theme.textPrimary : (dotButton.hovered ? Theme.textSecondary :
                                                                                               Theme.borderStrong)

                            Behavior on width {
                                enabled: !Theme.reducedMotion
                                NumberAnimation {
                                    duration: Theme.animNormal
                                    easing.type: Easing.OutCubic
                                }
                            }

                            Behavior on color {
                                enabled: !Theme.reducedMotion
                                ColorAnimation {
                                    duration: Theme.animNormal
                                }
                            }
                        }
                    }

                    background: Rectangle {
                        radius: Theme.radiusSm
                        color: "transparent"
                        border.color: dotButton.visualFocus ? Theme.focusRingColor : "transparent"
                        border.width: dotButton.visualFocus ? Theme.focusRingWidth : 0
                    }
                }
            }
        }

        AppIconButton {
            id: nextSlideButton

            objectName: "spotlightNextButton"
            iconName: "chevron-forward"
            iconSize: Theme.iconLg
            buttonSize: Theme.controlHeight
            fillColor: Theme.overlay
            hoverColor: Theme.overlayHover
            pressedColor: Theme.overlayPressed
            tooltipText: qsTr("Next spotlight item")
            accessibleName: qsTr("Next spotlight item")
            onActiveFocusChanged: spotlightHeroRoot.focusWithin = prevSlideButton.activeFocus
                                  || nextSlideButton.activeFocus || pauseSlideButton.activeFocus
            onClicked: spotlightHeroRoot.nextSlide()
        }

        AppIconButton {
            id: pauseSlideButton

            objectName: "spotlightPauseButton"
            iconName: spotlightHeroRoot.paused ? "play" : "pause"
            iconSize: Theme.iconLg
            buttonSize: Theme.controlHeight
            fillColor: Theme.overlay
            hoverColor: Theme.overlayHover
            pressedColor: Theme.overlayPressed
            tooltipText: spotlightHeroRoot.paused ? qsTr("Resume auto-advance") : qsTr("Pause auto-advance")
            accessibleName: spotlightHeroRoot.paused ? qsTr("Resume auto-advance") : qsTr("Pause auto-advance")
            onActiveFocusChanged: spotlightHeroRoot.focusWithin = prevSlideButton.activeFocus
                                  || nextSlideButton.activeFocus || pauseSlideButton.activeFocus
            onClicked: spotlightHeroRoot.paused = !spotlightHeroRoot.paused
        }
    }
}
