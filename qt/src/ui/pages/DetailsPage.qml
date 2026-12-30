pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Effects
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: detailsPageRoot

    readonly property bool showLoadingSkeleton: DetailsController.loading && !DetailsController.hasContent
    property bool showingStreams: !DetailsController.isSeries
    readonly property bool showEpisodesView: DetailsController.isSeries && !detailsPageRoot.showingStreams
                                             && DetailsController.seasons.length > 0
    property int manualSeason: 1
    property int manualEpisode: 1
    readonly property list<string> rankingModes: ["Smart", "Quality", "Smallest", "Seeders", "Original"]
    property string trackedUserRatingMediaId: ""
    property string announcedUserRating: ""
    property string announcedUserRatingError: ""
    property bool userRatingInitialized: false
    readonly property Item pageHeading: heroTitle

    // Pill-shaped toggle group for the Library/Watched and Like/Love
    // action clusters: one fill/border/radius recipe, slotted buttons.
    component PillGroup: Rectangle {
        default property alias content: groupRow.data

        Accessible.role: Accessible.Grouping
        implicitHeight: Theme.heroButtonHeight
        implicitWidth: groupRow.implicitWidth + Theme.spaceLg
        radius: Theme.radiusPill
        color: Theme.overlay
        border.color: Theme.highContrast ? Theme.border : "transparent"
        border.width: Theme.borderWidth

        RowLayout {
            id: groupRow

            anchors.centerIn: parent
            spacing: Theme.spaceXxs
        }
    }

    function stepManualSeason(delta: int): void {
        detailsPageRoot.manualSeason = Math.max(0, detailsPageRoot.manualSeason + delta);
        A11y.say(detailsPageRoot, qsTr("Season %1").arg(detailsPageRoot.manualSeason), false);
    }

    function stepManualEpisode(delta: int): void {
        detailsPageRoot.manualEpisode = Math.max(1, detailsPageRoot.manualEpisode + delta);
        A11y.say(detailsPageRoot, qsTr("Episode %1").arg(detailsPageRoot.manualEpisode), false);
    }

    Keys.onEscapePressed: {
        if (detailsPageRoot.visible) {
            NavigationState.back();
        }
    }

    onVisibleChanged: {
        if (visible) {
            A11y.say(detailsPageRoot, qsTr("%1").arg(DetailsController.title), false);
            if (heroLogo.visible) {
                heroLogo.forceActiveFocus();
            } else if (heroTitle.visible) {
                heroTitle.forceActiveFocus();
            }
        }
    }

    Connections {
        target: DetailsController

        function onDetailsChanged(): void {
            if (DetailsController.routeReset && DetailsController.mediaId.length > 0) {
                detailsPageRoot.showingStreams = !DetailsController.isSeries;
                episodeSearchField.clearInput();
            }
            if (DetailsController.activeSeason >= 0) {
                detailsPageRoot.manualSeason = DetailsController.activeSeason;
            }
        }

        function onSeasonChanged(): void {
            if (DetailsController.activeSeason >= 0) {
                detailsPageRoot.manualSeason = DetailsController.activeSeason;
            }
        }

        function onUserRatingChanged(): void {
            if (DetailsController.mediaId !== detailsPageRoot.trackedUserRatingMediaId) {
                detailsPageRoot.trackedUserRatingMediaId = DetailsController.mediaId;
                detailsPageRoot.userRatingInitialized = false;
                detailsPageRoot.announcedUserRating = "";
                detailsPageRoot.announcedUserRatingError = "";
            }
            if (DetailsController.userRatingLoading) {
                // A request is in flight: its projected status is blank,
                // so announcing here would claim the old rating was
                // removed before the outcome is known. The loading edge
                // also re-arms error announcement for this request, so a
                // retry failing with the same text announces again.
                detailsPageRoot.announcedUserRatingError = "";
                return;
            }
            if (!DetailsController.userRatingSupported) {
                // Support loss (sign-out, profile switch, closed rating
                // gate) blanks the projected status; that is not a user
                // clear, so reset announcement state (re-seeded on the
                // next supported load) and return without announcing
                // "Rating removed".
                detailsPageRoot.userRatingInitialized = false;
                detailsPageRoot.announcedUserRating = "";
                detailsPageRoot.announcedUserRatingError = "";
                return;
            }
            if (!detailsPageRoot.userRatingInitialized) {
                detailsPageRoot.userRatingInitialized = DetailsController.userRatingSupported;
                if (detailsPageRoot.userRatingInitialized) {
                    detailsPageRoot.announcedUserRating = DetailsController.userRating;
                }
                return;
            }
            if (DetailsController.userRatingError.length > 0) {
                // Full details syncs re-emit this signal while the error
                // persists; announce a given failure only once. The
                // announced rating stays untouched on failure.
                if (DetailsController.userRatingError !== detailsPageRoot.announcedUserRatingError) {
                    detailsPageRoot.announcedUserRatingError = DetailsController.userRatingError;
                    ThemeHelper.announce(detailsPageRoot, DetailsController.userRatingError);
                }
                return;
            }
            detailsPageRoot.announcedUserRatingError = "";
            if (DetailsController.userRating !== detailsPageRoot.announcedUserRating) {
                const previousRating = detailsPageRoot.announcedUserRating;
                detailsPageRoot.announcedUserRating = DetailsController.userRating;
                if (DetailsController.userRating === "liked") {
                    ThemeHelper.announce(detailsPageRoot, qsTr("Marked as Liked"));
                } else if (DetailsController.userRating === "loved") {
                    ThemeHelper.announce(detailsPageRoot, qsTr("Marked as Loved"));
                } else if (previousRating === "liked" || previousRating === "loved" || previousRating === "watched") {
                    ThemeHelper.announce(detailsPageRoot, qsTr("Rating removed"));
                }
            }
        }
    }

    // Full-bleed atmospheric backdrop matching screenshot 3
    Item {
        id: detailsBackdrop

        anchors.fill: parent
        Accessible.ignored: true

        SkeletonBlock {
            anchors.fill: parent
            radius: 0
            visible: detailsBackdropImage.status !== Image.Ready
            shimmerEnabled: detailsBackdropImage.status === Image.Loading
        }

        Image {
            id: detailsBackdropImage

            anchors.fill: parent
            source: DetailsController.backgroundSource.length > 0 ? DetailsController.backgroundSource :
                                                                    DetailsController.posterSource
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            cache: false
            retainWhileLoading: true
            sourceSize.width: ThemeHelper.cappedLogicalSize(1920, Screen.devicePixelRatio, 1920)
            sourceSize.height: ThemeHelper.cappedLogicalSize(1080, Screen.devicePixelRatio, 1080)
            opacity: (status === Image.Ready || (status === Image.Loading && paintedWidth > 0)) ? 0.62 : 0.0

            Behavior on opacity {
                enabled: !Theme.reducedMotion
                NumberAnimation {
                    duration: Theme.animNormal
                }
            }
        }

        // Left-to-right & bottom scrim guaranteeing readable text contrast >= 4.5:1
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                orientation: Gradient.Horizontal
                GradientStop {
                    position: ThemeHelper.systemRightToLeft ? 1.0 : 0.0
                    color: Theme.imageScrimVeryStrong
                }
                GradientStop {
                    position: ThemeHelper.systemRightToLeft ? 0.55 : 0.45
                    color: Theme.imageScrimStrong
                }
                GradientStop {
                    position: ThemeHelper.systemRightToLeft ? 0.0 : 1.0
                    color: Theme.imageScrimSoft
                }
            }
        }

        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: Theme.imageScrimMedium
                }
                GradientStop {
                    position: 0.4
                    color: "transparent"
                }
                GradientStop {
                    position: 1.0
                    color: Theme.imageScrimVeryStrong
                }
            }
        }
    }

    DetailsSkeleton {
        anchors.fill: parent
        anchors.leftMargin: Theme.space2xl
        anchors.rightMargin: Theme.space2xl
        anchors.topMargin: Theme.topBarHeight + Theme.spaceMd
        anchors.bottomMargin: Theme.space2xl
        visible: detailsPageRoot.showLoadingSkeleton
    }

    RowLayout {
        id: mainRow

        anchors.fill: parent
        anchors.leftMargin: Theme.space2xl
        anchors.rightMargin: Theme.space2xl
        anchors.topMargin: Theme.topBarHeight + Theme.spaceMd
        anchors.bottomMargin: Theme.space2xl
        visible: !detailsPageRoot.showLoadingSkeleton
        spacing: Theme.space2xl

        // Left metadata & actions column
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            Flickable {
                id: leftFlickable

                anchors.fill: parent
                visible: DetailsController.hasContent
                contentWidth: width
                contentHeight: Math.max(height, leftMetaCol.implicitHeight)
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                activeFocusOnTab: true
                Accessible.role: Accessible.Grouping
                Accessible.name: DetailsController.title

                T.ScrollBar.vertical: AppScrollBar {
                    id: leftDetailsScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: leftFlickable
                    verticalScrollBar: leftDetailsScrollBar
                }

                // Tabbing to a control below the fold must scroll it into
                // view (mirrors the Settings flickable pattern).
                function ensureVisible(item: Item): void {
                    if (item === null) {
                        return;
                    }
                    var offsetY = 0;
                    var current = item;
                    while (current !== null && current !== contentItem) {
                        offsetY += current.y;
                        current = current.parent;
                    }
                    if (current !== contentItem) {
                        return;
                    }
                    if (offsetY < contentY) {
                        contentY = offsetY;
                    } else if (offsetY + item.height > contentY + height) {
                        contentY = offsetY + item.height - height;
                    }
                    const maxY = Math.max(0, contentHeight - height);
                    contentY = Math.max(0, Math.min(contentY, maxY));
                }

                Connections {
                    target: leftFlickable.Window.window
                    function onActiveFocusItemChanged(): void {
                        var current = leftFlickable.Window.window.activeFocusItem;
                        while (current !== null) {
                            if (current === leftFlickable.contentItem) {
                                leftFlickable.ensureVisible(leftFlickable.Window.window.activeFocusItem);
                                break;
                            }
                            current = current.parent;
                        }
                    }
                }

                ColumnLayout {
                    id: leftMetaCol

                    width: Math.min(parent.width, 540)
                    height: Math.max(leftFlickable.height, implicitHeight)
                    spacing: Theme.spaceXl

                    Item {
                        Layout.fillWidth: true
                        Layout.preferredHeight: heroLogo.visible ? 120 : heroTitle.implicitHeight

                        Image {
                            id: heroLogo

                            anchors.left: parent.left
                            width: Math.min(parent.width, 400)
                            height: 120
                            source: DetailsController.logoSource
                            fillMode: Image.PreserveAspectFit
                            horizontalAlignment: Image.AlignLeft
                            asynchronous: true
                            cache: true
                            retainWhileLoading: false
                            sourceSize.width: ThemeHelper.cappedLogicalSize(400, Screen.devicePixelRatio, 800)
                            sourceSize.height: ThemeHelper.cappedLogicalSize(120, Screen.devicePixelRatio, 240)
                            visible: DetailsController.logoSource.length > 0 && status === Image.Ready
                            focus: true
                            Accessible.role: Accessible.Heading
                            Accessible.name: DetailsController.title
                            Accessible.ignored: !visible
                            onStatusChanged: {
                                if (status === Image.Ready && heroTitle.activeFocus) {
                                    heroLogo.forceActiveFocus();
                                }
                            }
                        }

                        // Visible focus ring for the title/logo heading.
                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusSm
                            color: "transparent"
                            border.color: (heroLogo.activeFocus || heroTitle.activeFocus) ? Theme.focusRingColor :
                                                                                            "transparent"
                            border.width: (heroLogo.activeFocus || heroTitle.activeFocus) ? Theme.focusRingWidth :
                                                                                            Theme.borderWidth
                            Accessible.ignored: true
                        }

                        Text {
                            id: heroTitle

                            anchors.left: parent.left
                            anchors.right: parent.right
                            visible: !heroLogo.visible
                            text: DetailsController.title
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontDisplay
                            font.weight: Font.DemiBold
                            font.capitalization: Font.AllUppercase
                            font.letterSpacing: Theme.trackingDisplay
                            wrapMode: Text.WordWrap
                            focus: true
                            Accessible.role: Accessible.Heading
                            Accessible.ignored: !visible
                        }
                    }

                    // Meta info line: year, runtime, IMDb
                    Item {
                        Layout.fillHeight: true
                        Accessible.ignored: true
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: Theme.spaceLg

                        Text {
                            visible: DetailsController.year.length > 0
                            text: DetailsController.year
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.Medium
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("Released %1").arg(DetailsController.year)
                        }

                        Text {
                            visible: DetailsController.runtime.length > 0
                            text: DetailsController.runtime
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.Medium
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("Runtime %1").arg(DetailsController.runtime)
                        }

                        RowLayout {
                            visible: DetailsController.rating.length > 0
                            spacing: Theme.spaceXs
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("IMDb rating %1").arg(DetailsController.rating)

                            Text {
                                text: DetailsController.rating
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                font.weight: Font.DemiBold
                                Accessible.ignored: true
                            }

                            AppBadge {
                                text: "IMDb"
                                fillColor: Theme.imdbYellow
                                labelColor: Theme.textOnLight
                                badgeRadius: Theme.radiusXs
                                horizontalPadding: Theme.spaceXxs
                                verticalPadding: Theme.spaceXxs
                                labelWeight: Font.Black
                                Accessible.ignored: true
                            }
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: DetailsController.description.length > 0
                        text: DetailsController.description
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                        lineHeight: Theme.lineHeightBody
                        wrapMode: Text.WordWrap
                    }

                    TaxonomySection {
                        Layout.fillWidth: true
                        visible: DetailsController.genres.length > 0
                        heading: qsTr("GENRES")
                        labels: DetailsController.genres
                        linkKind: "genre"
                        kindName: qsTr("Genre")
                    }

                    TaxonomySection {
                        Layout.fillWidth: true
                        visible: DetailsController.cast.length > 0
                        heading: qsTr("CAST")
                        labels: DetailsController.cast
                        linkKind: "cast"
                        kindName: qsTr("Cast")
                    }

                    TaxonomySection {
                        Layout.fillWidth: true
                        visible: DetailsController.directors.length > 0
                        heading: qsTr("DIRECTORS")
                        labels: DetailsController.directors
                        linkKind: "director"
                        kindName: qsTr("Director")
                    }

                    // Bottom action row: Trailer, Library, Watched, Notifications, Share
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            visible: DetailsController.hasTrailer
                            enabled: DetailsController.trailerSelectionId.length > 0
                            variant: "overlay"
                            theatre: true
                            iconName: "trailer"
                            text: qsTr("Trailer")
                            buttonRadius: Theme.radiusPill
                            onClicked: DetailsController.playTrailer()
                        }

                        PillGroup {

                            AppIconButton {
                                iconName: DetailsController.isInLibrary ? "remove-from-library" : "add-to-library"
                                iconSize: Theme.iconXl
                                buttonSize: Theme.controlHeightLg
                                iconColor: DetailsController.isInLibrary ? Theme.accentBright : Theme.textPrimary
                                tooltipText: DetailsController.isInLibrary ? qsTr("Remove from Library") : qsTr(
                                                                                 "Add to Library")
                                toggleControl: true
                                checked: DetailsController.isInLibrary
                                accessibleName: qsTr("Library")
                                onClicked: DetailsController.toggleLibrary()
                            }

                            AppIconButton {
                                iconName: DetailsController.isWatched ? "eye-off" : "eye"
                                iconSize: Theme.iconXl
                                buttonSize: Theme.controlHeightLg
                                iconColor: DetailsController.isWatched ? Theme.accentBright : Theme.textPrimary
                                tooltipText: DetailsController.isWatched ? qsTr("Mark Unwatched") : qsTr("Mark Watched")
                                toggleControl: true
                                checked: DetailsController.isWatched
                                accessibleName: qsTr("Watched")
                                onClicked: DetailsController.toggleWatched()
                            }

                            AppIconButton {
                                visible: DetailsController.isSeries && DetailsController.isInLibrary
                                iconName: DetailsController.notificationsEnabled ? "notifications" :
                                                                                   "notifications-outline"
                                iconSize: Theme.iconXl
                                buttonSize: Theme.controlHeightLg
                                iconColor: DetailsController.notificationsEnabled ? Theme.accentBright :
                                                                                    Theme.textPrimary
                                tooltipText: DetailsController.notificationsEnabled ? qsTr("Disable notifications") :
                                                                                      qsTr("Enable notifications")
                                toggleControl: true
                                checked: DetailsController.notificationsEnabled
                                accessibleName: qsTr("Notifications")
                                onClicked: DetailsController.setNotificationsEnabled(
                                               !DetailsController.notificationsEnabled)
                            }
                        }

                        PillGroup {
                            visible: DetailsController.userRatingSupported

                            AppIconButton {
                                iconName: DetailsController.userRating === "liked" ? "thumbs-up" : "thumbs-up-outline"
                                iconSize: Theme.iconXl
                                buttonSize: Theme.controlHeightLg
                                enabled: !DetailsController.userRatingLoading
                                iconColor: DetailsController.userRating === "liked" ? Theme.accentBright :
                                                                                      Theme.textPrimary
                                tooltipText: DetailsController.userRating === "liked" ? qsTr("Remove like") : qsTr(
                                                                                            "Like")
                                toggleControl: true
                                checked: DetailsController.userRating === "liked"
                                accessibleName: qsTr("Like")
                                onClicked: DetailsController.toggleUserRating("liked")
                            }

                            AppIconButton {
                                iconName: DetailsController.userRating === "loved" ? "heart" : "heart-outline"
                                iconSize: Theme.iconXl
                                buttonSize: Theme.controlHeightLg
                                enabled: !DetailsController.userRatingLoading
                                iconColor: DetailsController.userRating === "loved" ? Theme.accentBright :
                                                                                      Theme.textPrimary
                                tooltipText: DetailsController.userRating === "loved" ? qsTr("Remove love") : qsTr(
                                                                                            "Love")
                                toggleControl: true
                                checked: DetailsController.userRating === "loved"
                                accessibleName: qsTr("Love")
                                onClicked: DetailsController.toggleUserRating("loved")
                            }
                        }

                        AppIconButton {
                            visible: DetailsController.shareUrl.length > 0
                            iconName: "share"
                            iconSize: Theme.iconXl
                            buttonSize: Theme.heroIconButtonSize
                            fillColor: Theme.overlay
                            tooltipText: qsTr("Share")
                            onClicked: shareDialog.open()
                        }
                    }

                    Text {
                        visible: DetailsController.userRatingError.length > 0
                        Layout.fillWidth: true
                        text: DetailsController.userRatingError
                        color: Theme.danger
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        wrapMode: Text.Wrap
                    }
                }
            }

            PageState {
                anchors.centerIn: parent
                width: Math.min(parent.width - Theme.space2xl, Math.round(420 * Theme.uiScale))
                visible: !detailsPageRoot.showLoadingSkeleton && !DetailsController.hasContent
                iconName: "library-outline"
                title: qsTr("Details unavailable")
                description: qsTr(
                                 "Metadata could not be loaded for this title. Any available addon streams still appear on the right.")
                announceOnShow: false
            }
        }

        // Right-side streams / episodes drawer with blurred details backdrop
        Rectangle {
            id: shelfContainer

            Layout.fillHeight: true
            Layout.preferredWidth: Theme.previewDrawerWidth
            radius: Theme.radiusLg
            color: Theme.highContrast ? Theme.surface : "transparent"
            border.color: Theme.highContrast ? Theme.border : "transparent"
            border.width: Theme.borderWidth
            clip: true

            ShaderEffectSource {
                id: shelfBackdropSource

                anchors.fill: parent
                sourceItem: detailsBackdrop
                sourceRect: Qt.rect(mainRow.x + shelfContainer.x, mainRow.y + shelfContainer.y, shelfContainer.width,
                                    shelfContainer.height)
                live: detailsPageRoot.visible && !Theme.highContrast
                visible: false
            }

            Rectangle {
                id: shelfMask

                anchors.fill: parent
                radius: Theme.radiusLg
                visible: false
                layer.enabled: detailsPageRoot.visible && !Theme.highContrast
                Accessible.ignored: true
            }

            MultiEffect {
                anchors.fill: parent
                visible: detailsPageRoot.visible && !Theme.highContrast
                source: shelfBackdropSource
                blurEnabled: true
                blur: 1.0
                blurMax: 32
                autoPaddingEnabled: false
                maskEnabled: true
                maskSource: shelfMask
                Accessible.ignored: true
            }

            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusLg
                Accessible.ignored: true
                gradient: Gradient {
                    GradientStop {
                        position: 0.0
                        color: Theme.previewScrimTop
                    }
                    GradientStop {
                        position: 0.45
                        color: Theme.previewScrimMiddle
                    }
                    GradientStop {
                        position: 1.0
                        color: Theme.previewScrimBottom
                    }
                }
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                // Series episodes view
                ColumnLayout {
                    visible: detailsPageRoot.showEpisodesView
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: Theme.spaceMd

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        AppComboBox {
                            id: seasonComboBox

                            visible: DetailsController.seasons.length > 0
                            Layout.fillWidth: true
                            model: DetailsController.seasonLabels
                            currentIndex: Math.max(0, DetailsController.seasons.indexOf(DetailsController.activeSeason))
                            Accessible.name: qsTr("Select season")
                            onActivated: idx => {
                                if (idx >= 0 && idx < DetailsController.seasons.length) {
                                    DetailsController.selectSeason(DetailsController.seasons[idx]);
                                }
                            }
                        }

                        AppIconButton {
                            visible: DetailsController.seasons.length > 1
                            iconName: "chevron-back"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: Theme.textSecondary
                            tooltipText: qsTr("Previous season")
                            onClicked: DetailsController.stepSeason(-1)
                        }

                        AppIconButton {
                            visible: DetailsController.seasons.length > 1
                            iconName: "chevron-forward"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: Theme.textSecondary
                            tooltipText: qsTr("Next season")
                            onClicked: DetailsController.stepSeason(1)
                        }

                        AppIconButton {
                            iconName: "checkmark"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: Theme.textSecondary
                            tooltipText: qsTr("Toggle season watched")
                            onClicked: DetailsController.toggleSeasonWatched(DetailsController.activeSeason)
                        }
                    }

                    AppTextField {
                        id: episodeSearchField

                        Layout.fillWidth: true
                        pill: true
                        placeholderText: qsTr("Filter episodes...")
                        leadingIcon: "search"
                        searchEdit: true
                        onTextEditedByUser: val => DetailsController.setEpisodeSearch(val)
                    }

                    ListView {
                        id: episodesList

                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        spacing: Theme.spaceSm
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds
                        keyNavigationEnabled: true
                        model: DetailsController.episodesModel
                        Accessible.role: Accessible.List
                        Accessible.name: qsTr("Episodes")

                        T.ScrollBar.vertical: AppScrollBar {
                            id: episodesScrollBar
                        }

                        SmoothWheelHandler {
                            targetFlickable: episodesList
                            verticalScrollBar: episodesScrollBar
                        }

                        delegate: T.Button {
                            id: epItem

                            required property int index
                            required property string episodeId
                            required property string title
                            required property string released
                            required property string thumbnailSource
                            required property int episodeNum
                            required property int season
                            required property bool isUpcoming
                            required property bool isWatched
                            required property real progress

                            width: episodesList.width
                            implicitHeight: Math.max(70, epRow.implicitHeight + topPadding + bottomPadding)
                            padding: Theme.spaceSm
                            focusPolicy: Qt.StrongFocus

                            readonly property bool crossSeason: epItem.season !== DetailsController.activeSeason

                            readonly property string accessibleDescription: {
                                var text = epItem.released;
                                if (epItem.isWatched) {
                                    text = text.length > 0 ? text + ", " + qsTr("Watched") : qsTr("Watched");
                                }
                                if (epItem.isUpcoming) {
                                    text = text.length > 0 ? text + ", " + qsTr("Upcoming") : qsTr("Upcoming");
                                }
                                if (epItem.progress > 0.0) {
                                    const progressText = qsTr("Progress %1%").arg(Math.round(epItem.progress * 100));
                                    text = text.length > 0 ? text + ", " + progressText : progressText;
                                }
                                return text;
                            }

                            Accessible.role: Accessible.Button
                            Accessible.name: epItem.crossSeason ? qsTr("Season %1 episode %2: %3").arg(
                                                                      epItem.season).arg(epItem.episodeNum).arg(
                                                                      epItem.title) : qsTr("Episode %1: %2").arg(
                                                                      epItem.episodeNum).arg(epItem.title)
                            Accessible.description: epItem.accessibleDescription
                            Accessible.selectable: true
                            Accessible.selected: DetailsController.activeEpisodeId === epItem.episodeId
                            onClicked: {
                                DetailsController.selectEpisode(epItem.episodeId);
                                detailsPageRoot.showingStreams = true;
                                streamsHeading.forceActiveFocus();
                            }

                            background: RowButtonBackground {
                                selected: Theme.highContrast && DetailsController.activeEpisodeId === epItem.episodeId
                                hovered: epItem.hovered
                                focused: epItem.visualFocus
                                restFill: DetailsController.activeEpisodeId === epItem.episodeId ? Theme.accentSoft : (
                                                                                                       Theme.highContrast
                                                                                                       ? Theme.surface :
                                                                                                         Theme.overlay)
                                restBorder: Theme.highContrast ? Theme.borderSubtle : "transparent"
                            }

                            contentItem: RowLayout {
                                id: epRow

                                spacing: Theme.spaceMd

                                Rectangle {
                                    Layout.preferredWidth: 96
                                    Layout.preferredHeight: 54
                                    radius: Theme.radiusSm
                                    color: Theme.controlBackground
                                    clip: true

                                    RoundedImage {
                                        anchors.fill: parent
                                        sourceUrl: epItem.thumbnailSource
                                        radius: Theme.radiusSm
                                        sourceMaxWidth: ThemeHelper.cappedLogicalSize(96, Screen.devicePixelRatio, 512)
                                        sourceMaxHeight: ThemeHelper.cappedLogicalSize(54, Screen.devicePixelRatio, 512)
                                    }

                                    Rectangle {
                                        visible: epItem.progress > 0.0
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.bottom: parent.bottom
                                        height: 3
                                        color: Theme.scrim

                                        Rectangle {
                                            width: parent.width * Math.min(1.0, Math.max(0.0, epItem.progress))
                                            height: parent.height
                                            color: Theme.accent
                                        }
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: Theme.spaceXxs

                                    Text {
                                        Layout.fillWidth: true
                                        text: epItem.crossSeason ? qsTr("S%1 · %2. %3").arg(epItem.season).arg(
                                                                       epItem.episodeNum).arg(epItem.title) : qsTr(
                                                                       "%1. %2").arg(epItem.episodeNum).arg(
                                                                       epItem.title)
                                        textFormat: Text.PlainText
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        font.weight: Font.Medium
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        visible: epItem.released.length > 0 || epItem.isUpcoming
                                        text: epItem.isUpcoming ? qsTr("Upcoming • %1").arg(epItem.released) :
                                                                  epItem.released

                                        textFormat: Text.PlainText
                                        color: Theme.textMuted
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                    }
                                }

                                AppIconButton {
                                    iconName: epItem.isWatched ? "checkmark" : "eye"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: epItem.isWatched ? Theme.success : Theme.textMuted
                                    tooltipText: qsTr("Toggle episode watched")
                                    toggleControl: true
                                    checked: epItem.isWatched
                                    accessibleName: qsTr("Episode %1 watched").arg(epItem.episodeNum)
                                    onClicked: DetailsController.toggleEpisodeWatched(epItem.episodeId)
                                }
                            }
                        }
                    }
                }

                // Streams view
                ColumnLayout {
                    visible: !detailsPageRoot.showEpisodesView
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: Theme.spaceMd

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceSm

                        AppIconButton {
                            id: backToEpisodesButton

                            visible: DetailsController.isSeries && DetailsController.seasons.length > 0
                            iconName: "chevron-back"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: Theme.textSecondary
                            tooltipText: qsTr("Back to episodes")
                            accessibleName: qsTr("Back to episodes")
                            onClicked: {
                                detailsPageRoot.showingStreams = false;
                                episodeSearchField.forceActiveFocus();
                            }
                        }

                        AppEyebrow {
                            id: streamsHeading

                            Layout.fillWidth: true
                            text: DetailsController.streamLoadingCount > 0 ? qsTr("Loading %1 addons...").arg(
                                                                                 DetailsController.streamLoadingCount) :
                                                                             qsTr("STREAMS")
                            focus: true
                        }

                        AppIconButton {
                            iconName: "filters"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: DetailsController.showFilteredStreams ? Theme.accentBright : Theme.textSecondary
                            tooltipText: qsTr("Show filtered streams")
                            toggleControl: true
                            checked: DetailsController.showFilteredStreams
                            accessibleName: qsTr("Show filtered streams")
                            onClicked: DetailsController.setShowFilteredStreams(!DetailsController.showFilteredStreams)
                        }

                        AppIconButton {
                            visible: ContentSettingsController.canCustomize
                            iconName: "settings-outline"
                            iconSize: Theme.iconSm
                            buttonSize: Theme.touchTargetMin
                            iconColor: Theme.textSecondary
                            tooltipText: qsTr("Manage Stream Addons")
                            accessibleName: qsTr("Manage Stream Addons")
                            onClicked: ContentSettingsController.openForGroup("Streams")
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceSm

                        AppComboBox {
                            visible: DetailsController.providers.length > 0
                            Layout.fillWidth: true
                            Layout.minimumWidth: 110
                            prefixText: qsTr("Addon")
                            model: DetailsController.providers
                            currentIndex: Math.max(0, DetailsController.providers.indexOf(
                                                       DetailsController.activeProvider))
                            Accessible.name: qsTr("Filter streams by addon")
                            onActivated: idx => {
                                if (idx >= 0 && idx < DetailsController.providers.length) {
                                    DetailsController.setActiveProvider(DetailsController.providers[idx]);
                                }
                            }
                        }

                        AppComboBox {
                            Layout.fillWidth: true
                            Layout.minimumWidth: 110
                            prefixText: qsTr("Sort")
                            model: detailsPageRoot.rankingModes
                            currentIndex: Math.max(0, detailsPageRoot.rankingModes.indexOf(
                                                       DetailsController.rankingMode))
                            Accessible.name: qsTr("Stream ranking mode")
                            onActivated: idx => {
                                if (idx >= 0 && idx < detailsPageRoot.rankingModes.length) {
                                    DetailsController.setRankingMode(detailsPageRoot.rankingModes[idx]);
                                }
                            }
                        }
                    }

                    // Pre-download cache reuse and disk space estimate banner
                    Rectangle {
                        visible: DetailsController.estimateError.length > 0
                                 || (DetailsController.estimateSelectionId.length > 0
                                     && (DetailsController.estimateRequiredBytes > 0
                                         || DetailsController.estimateCachedBytes > 0
                                         || !DetailsController.estimateHasEnoughSpace))
                        Layout.fillWidth: true
                        implicitHeight: estimateRow.implicitHeight + Theme.spaceSm * 2
                        radius: Theme.radiusMd
                        color: DetailsController.estimateHasEnoughSpace && DetailsController.estimateError.length === 0
                               ? Theme.overlay : Theme.warningBorder
                        border.color: DetailsController.estimateHasEnoughSpace
                                      && DetailsController.estimateError.length === 0 ? Theme.borderSubtle :
                                                                                        Theme.warning
                        border.width: Theme.borderWidth

                        RowLayout {
                            id: estimateRow

                            anchors.fill: parent
                            anchors.margins: Theme.spaceSm
                            spacing: Theme.spaceSm

                            Text {
                                Layout.fillWidth: true
                                text: {
                                    if (DetailsController.estimateError.length > 0) {
                                        return DetailsController.estimateError;
                                    }
                                    let msg = qsTr("Save needs %1 on disk").arg(DownloadsController.formatBytes(
                                                                                    DetailsController.estimateRequiredBytes));
                                    if (DetailsController.estimateCachedBytes > 0) {
                                        msg = qsTr("%1 (%2 cached, %3 to download)").arg(msg).arg(
                                                    DownloadsController.formatBytes(
                                                        DetailsController.estimateCachedBytes)).arg(
                                                    DownloadsController.formatBytes(
                                                        DetailsController.estimateRemainingBytes));
                                    }
                                    if (!DetailsController.estimateHasEnoughSpace) {
                                        msg = qsTr("%1 — not enough free space").arg(msg);
                                    }
                                    return msg;
                                }
                                textFormat: Text.PlainText
                                color: DetailsController.estimateHasEnoughSpace
                                       && DetailsController.estimateError.length === 0 ? Theme.textSecondary :
                                                                                         Theme.warning
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontMicro
                                wrapMode: Text.WordWrap
                            }

                            AppIconButton {
                                iconName: "close"
                                iconSize: Theme.iconXs
                                buttonSize: Theme.touchTargetMin
                                tooltipText: qsTr("Dismiss estimate")
                                accessibleName: qsTr("Dismiss download estimate")
                                onClicked: DetailsController.clearDownloadEstimate()
                            }
                        }
                    }

                    ListView {
                        id: streamsList

                        visible: DetailsController.streamsModel.count > 0
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        spacing: Theme.spaceSm
                        clip: true
                        boundsBehavior: Flickable.StopAtBounds
                        keyNavigationEnabled: true
                        model: DetailsController.streamsModel
                        Accessible.role: Accessible.List
                        Accessible.name: qsTr("Streams")

                        T.ScrollBar.vertical: AppScrollBar {
                            id: streamsScrollBar
                        }

                        SmoothWheelHandler {
                            targetFlickable: streamsList
                            verticalScrollBar: streamsScrollBar
                        }

                        delegate: FocusScope {
                            id: streamDelegate

                            required property int index
                            required property string streamId
                            required property string name
                            required property string description
                            required property string provider
                            required property int score
                            required property string scoreSummary
                            required property bool filtered
                            required property streamBadgeList badges
                            required property bool canDownload
                            required property bool canDownloadSeason
                            required property string downloadId
                            required property string downloadStatus
                            required property real downloadProgress

                            width: streamsList.width
                            implicitHeight: Math.max(88, streamContent.implicitHeight + Theme.spaceMd * 2)

                            RowButtonBackground {
                                anchors.fill: parent
                                hovered: playStreamButton.hovered
                                down: playStreamButton.down
                                focused: playStreamButton.visualFocus
                                restFill: Theme.highContrast ? Theme.surface : Theme.overlay
                                restBorder: Theme.highContrast ? Theme.borderSubtle : "transparent"
                            }

                            T.Button {
                                id: playStreamButton

                                anchors.fill: parent
                                focus: true
                                focusPolicy: Qt.StrongFocus
                                Accessible.role: Accessible.Button
                                Accessible.name: qsTr("%1 stream: %2").arg(streamDelegate.provider).arg(
                                                     streamDelegate.name)
                                Accessible.description: {
                                    var text = streamDelegate.description;
                                    if (streamDelegate.scoreSummary.length > 0) {
                                        text = text.length > 0 ? text + ", " + streamDelegate.scoreSummary :
                                                                 streamDelegate.scoreSummary;
                                    }
                                    if (streamDelegate.filtered) {
                                        text = text.length > 0 ? text + ", " + qsTr("Filtered") : qsTr("Filtered");
                                    }
                                    for (let i = 0; i < streamDelegate.badges.count; ++i) {
                                        const label = streamDelegate.badges.badgeAt(i).label;
                                        if (label.length > 0) {
                                            text = text.length > 0 ? qsTr("%1, %2").arg(text).arg(label) : label;
                                        }
                                    }
                                    return text;
                                }
                                onClicked: DetailsController.playStream(streamDelegate.streamId)

                                background: Item {}

                                contentItem: Item {}
                            }

                            ColumnLayout {
                                id: streamContent

                                anchors.left: parent.left
                                anchors.right: streamPlayIcon.left
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.leftMargin: Theme.spaceMd
                                anchors.rightMargin: Theme.spaceMd
                                spacing: Theme.spaceXs

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: Theme.spaceSm

                                    Text {
                                        text: streamDelegate.provider
                                        textFormat: Text.PlainText
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                        font.weight: Font.Bold
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        visible: streamDelegate.name.length > 0 && streamDelegate.name
                                                 !== streamDelegate.provider
                                        text: streamDelegate.name
                                        textFormat: Text.PlainText
                                        color: Theme.accentBright
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                        font.weight: Font.DemiBold
                                        maximumLineCount: 1
                                        elide: Text.ElideRight
                                    }

                                    AppBadge {
                                        visible: streamDelegate.filtered
                                        text: qsTr("Filtered")
                                        fillColor: Theme.warningBorder
                                        labelColor: Theme.warning
                                        badgeRadius: Theme.radiusPill
                                        horizontalPadding: Theme.spaceXs
                                        verticalPadding: 2
                                    }

                                    Text {
                                        visible: DetailsController.rankingMode !== "Original"
                                        text: (streamDelegate.score >= 0 ? "+" : "") + streamDelegate.score
                                        color: streamDelegate.score >= 0 ? Theme.success : Theme.textMuted
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                        font.weight: Font.Bold
                                    }
                                }

                                Flow {
                                    Layout.fillWidth: true
                                    visible: streamDelegate.badges.count > 0
                                    spacing: Theme.spaceXs
                                    Accessible.ignored: true

                                    Repeater {
                                        model: streamDelegate.badges.count

                                        delegate: RowLayout {
                                            id: streamBadge

                                            required property int index

                                            readonly property streamBadgeEntry badge: streamDelegate.badges.badgeAt(
                                                                                          index)
                                            spacing: Theme.spaceXxs
                                            visible: badgeImage.status !== Image.Error
                                                     || streamBadge.badge.label.length > 0
                                            Accessible.ignored: true

                                            Image {
                                                id: badgeImage

                                                Layout.preferredHeight: Theme.badgeHeight
                                                Layout.preferredWidth: streamBadge.badge.isIcon ? Theme.badgeHeight :
                                                                                                  Theme.badgeHeight * 4
                                                visible: streamBadge.badge.imageSource.length > 0 && status
                                                         !== Image.Error
                                                source: streamBadge.badge.imageSource
                                                sourceSize: Qt.size(Layout.preferredWidth, Layout.preferredHeight)
                                                fillMode: Image.PreserveAspectFit
                                                asynchronous: true
                                                Accessible.ignored: true
                                            }

                                            AppBadge {
                                                id: badgeLabel

                                                visible: text.length > 0 && (streamBadge.badge.isIcon ||
                                                                             !badgeImage.visible)

                                                text: streamBadge.badge.label
                                                horizontalPadding: Theme.spaceXs
                                                Accessible.ignored: true
                                            }
                                        }
                                    }
                                }

                                Text {
                                    Layout.fillWidth: true
                                    visible: streamDelegate.description.length > 0
                                    text: streamDelegate.description
                                    textFormat: Text.PlainText
                                    color: Theme.textPrimary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontCaption
                                    lineHeight: 1.35
                                    wrapMode: Text.Wrap
                                    maximumLineCount: 3
                                    elide: Text.ElideRight
                                }

                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: Theme.spaceXxs

                                    Text {
                                        Layout.fillWidth: true
                                        text: streamDelegate.scoreSummary
                                        textFormat: Text.PlainText
                                        color: Theme.textSecondary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontMicro
                                        maximumLineCount: 1
                                        elide: Text.ElideRight
                                    }

                                    // Reserve the exact exclusion zone occupied by the sibling
                                    // streamActions row so controls never nest inside playStreamButton.
                                    Item {
                                        Layout.preferredWidth: streamActions.implicitWidth
                                        Layout.preferredHeight: streamActions.implicitHeight
                                        Accessible.ignored: true
                                    }
                                }
                            }

                            RowLayout {
                                id: streamActions

                                anchors.right: streamPlayIcon.left
                                anchors.rightMargin: Theme.spaceMd
                                anchors.bottom: streamContent.bottom
                                spacing: Theme.spaceXxs

                                AppIconButton {
                                    visible: streamDelegate.canDownload && streamDelegate.downloadStatus.length === 0
                                    iconName: "download"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: Theme.textMuted
                                    tooltipText: qsTr("Download for offline viewing")
                                    accessibleName: qsTr("Download %1").arg(streamDelegate.name)
                                    onClicked: {
                                        DetailsController.estimateStreamDownload(streamDelegate.streamId);
                                        DetailsController.downloadStream(streamDelegate.streamId);
                                    }
                                }

                                AppIconButton {
                                    visible: streamDelegate.canDownload && streamDelegate.canDownloadSeason
                                    iconName: "episodes"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: Theme.textMuted
                                    tooltipText: qsTr("Download unwatched episodes")
                                    accessibleName: qsTr("Download season for %1").arg(streamDelegate.name)
                                    onClicked: DetailsController.downloadSeasonForStream(streamDelegate.streamId)
                                }

                                AppBadge {
                                    visible: streamDelegate.downloadStatus.length > 0
                                    text: streamDelegate.downloadStatus === "finished" ? qsTr("Offline") : (
                                                                                             streamDelegate.downloadStatus
                                                                                             === "running" ? qsTr(
                                                                                                                 "%1%").arg(
                                                                                                                 Math.round(
                                                                                                                     streamDelegate.downloadProgress
                                                                                                                     * 100)) : streamDelegate.downloadStatus)
                                    fillColor: streamDelegate.downloadStatus === "finished" ? Theme.successFill :
                                                                                              Theme.accentSoft
                                    labelColor: streamDelegate.downloadStatus === "finished" ? Theme.textOnAccent :
                                                                                               Theme.accentBright
                                    badgeRadius: Theme.radiusPill
                                }

                                AppIconButton {
                                    iconName: "link"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: Theme.textMuted
                                    tooltipText: qsTr("Copy stream link")
                                    accessibleName: qsTr("Copy stream link for %1").arg(streamDelegate.name)
                                    onClicked: {
                                        if (DetailsController.copyStreamLink(streamDelegate.streamId)) {
                                            ThemeHelper.announce(detailsPageRoot, qsTr("Stream link copied"), false);
                                        }
                                    }
                                }

                                AppIconButton {
                                    iconName: "magnet-link"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    iconColor: Theme.textMuted
                                    tooltipText: qsTr("Copy magnet link")
                                    accessibleName: qsTr("Copy magnet link for %1").arg(streamDelegate.name)
                                    onClicked: {
                                        if (DetailsController.copyMagnetLink(streamDelegate.streamId)) {
                                            ThemeHelper.announce(detailsPageRoot, qsTr("Magnet link copied"), false);
                                        }
                                    }
                                }
                            }

                            Rectangle {
                                id: streamPlayIcon

                                anchors.right: parent.right
                                anchors.rightMargin: Theme.spaceMd
                                anchors.verticalCenter: parent.verticalCenter
                                width: Theme.controlHeight
                                height: Theme.controlHeight
                                radius: Theme.controlHeight / 2
                                color: (streamDelegate.index === 0 || playStreamButton.hovered
                                        || playStreamButton.down) ? Theme.accent : Theme.overlay
                                Accessible.ignored: true

                                AppIcon {
                                    anchors.centerIn: parent
                                    iconName: "play"
                                    iconSize: Theme.iconMd
                                    tintColor: Theme.textPrimary
                                }
                            }
                        }
                    }

                    // Empty stream state matching WatchHub + manual episode lookup + "Install addons"
                    Item {
                        visible: DetailsController.streamsModel.count === 0
                        Layout.fillWidth: true
                        Layout.fillHeight: true

                        ColumnLayout {
                            anchors.top: parent.top
                            anchors.left: parent.left
                            anchors.right: parent.right
                            visible: DetailsController.activeProvider === "All" && DetailsController.streamLoadingCount
                                     > 0
                            spacing: Theme.spaceMd
                            Accessible.role: Accessible.ProgressBar
                            Accessible.name: qsTr("Searching addons for streams...")

                            Repeater {
                                model: 3

                                delegate: SkeletonBlock {
                                    required property int index

                                    glassy: true
                                    Layout.fillWidth: true
                                    Layout.preferredHeight: 92
                                    radius: Theme.radiusMd
                                }
                            }
                        }

                        ColumnLayout {
                            anchors.centerIn: parent
                            width: parent.width - Theme.spaceXl
                            visible: !(DetailsController.activeProvider === "All"
                                       && DetailsController.streamLoadingCount > 0)
                            spacing: Theme.spaceMd

                            Text {
                                Layout.fillWidth: true
                                text: DetailsController.activeProvider !== "All" ? qsTr("No streams from %1").arg(
                                                                                       DetailsController.activeProvider) :
                                                                                   qsTr("No streams found for this item")
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                horizontalAlignment: Text.AlignHCenter
                                wrapMode: Text.WordWrap
                            }

                            AppButton {
                                Layout.alignment: Qt.AlignHCenter
                                visible: DetailsController.activeProvider !== "All"
                                variant: "secondary"
                                text: qsTr("Show all addons")
                                buttonRadius: Theme.radiusPill
                                onClicked: DetailsController.setActiveProvider("All")
                            }

                            ColumnLayout {
                                visible: DetailsController.isSeries && DetailsController.activeProvider === "All"
                                Layout.fillWidth: true
                                spacing: Theme.spaceSm

                                RowLayout {
                                    Layout.alignment: Qt.AlignHCenter
                                    spacing: Theme.spaceMd

                                    AppStepper {
                                        labelText: qsTr("S")
                                        value: detailsPageRoot.manualSeason
                                        minimumValue: 0
                                        accessibleName: qsTr("Season")
                                        decreaseTooltip: qsTr("Decrease season")
                                        increaseTooltip: qsTr("Increase season")
                                        onValueStepped: step => detailsPageRoot.stepManualSeason(step)
                                    }

                                    AppStepper {
                                        labelText: qsTr("E")
                                        value: detailsPageRoot.manualEpisode
                                        minimumValue: 1
                                        accessibleName: qsTr("Episode")
                                        decreaseTooltip: qsTr("Decrease episode")
                                        increaseTooltip: qsTr("Increase episode")
                                        onValueStepped: step => detailsPageRoot.stepManualEpisode(step)
                                    }
                                }

                                AppButton {
                                    Layout.alignment: Qt.AlignHCenter
                                    variant: "primary"
                                    theatre: true
                                    iconName: "play"
                                    text: qsTr("Show streams")
                                    buttonRadius: Theme.radiusPill
                                    onClicked: DetailsController.selectManualEpisode(detailsPageRoot.manualSeason,
                                                                                     detailsPageRoot.manualEpisode)
                                }
                            }

                            AppButton {
                                Layout.alignment: Qt.AlignHCenter
                                visible: DetailsController.streamLoadingCount === 0 && DetailsController.activeProvider
                                         === "All"
                                variant: "secondary"
                                iconName: "addons"
                                text: qsTr("Install addons")
                                buttonRadius: Theme.radiusPill
                                onClicked: NavigationState.selectTab(NavigationState.AddonsTab)
                            }
                        }
                    }
                }
            }
        }
    }

    ShareDialog {
        id: shareDialog
    }
}
