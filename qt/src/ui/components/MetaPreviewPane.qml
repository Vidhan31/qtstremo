pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: metaPreviewPaneRoot

    property string shownMediaId: ""
    readonly property bool showLoadingSkeleton: DetailsController.loading
    readonly property int actionControlSize: Math.max(Theme.heroButtonHeight, Math.round(58 * Theme.uiScale))
    readonly property int innerActionSize: Math.max(Theme.controlHeightLg, Math.round(50 * Theme.uiScale))
    readonly property int watchedBadgeSize: Math.max(16, Math.round(18 * Theme.uiScale))
    readonly property int metadataFontSize: Math.round(22 * Theme.uiScale)

    implicitWidth: Theme.previewDrawerWidth
    radius: Theme.radiusLg
    color: Theme.surface
    border.color: previewFlickable.activeFocus ? Theme.focusRing : (Theme.highContrast ? Theme.border : "transparent")
    border.width: Theme.borderWidth
    clip: true
    Accessible.role: Accessible.Grouping
    Accessible.name: !metaPreviewPaneRoot.showLoadingSkeleton && DetailsController.hasContent ? DetailsController.title :
                                                                                                ""

    onVisibleChanged: {
        if (visible) {
            previewFlickable.contentY = 0;
        }
    }

    Connections {
        target: DetailsController

        function onDetailsChanged(): void {
            if (DetailsController.mediaId !== metaPreviewPaneRoot.shownMediaId) {
                metaPreviewPaneRoot.shownMediaId = DetailsController.mediaId;
                previewFlickable.contentY = 0;
            }
        }
    }

    Image {
        id: backdropImage

        anchors.fill: parent
        source: DetailsController.posterSource.length > 0 ? DetailsController.posterSource :
                                                            DetailsController.backgroundSource
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: false
        retainWhileLoading: false
        // Low-resolution decode keeps the backdrop soft behind the card
        // content without a runtime blur effect.
        sourceSize.width: 48
        sourceSize.height: 48
        smooth: true
        visible: false
        layer.enabled: backdropShape.visible
        layer.smooth: true
        Accessible.ignored: true
    }

    Shape {
        id: backdropShape

        anchors.fill: backdropImage
        preferredRendererType: Shape.CurveRenderer
        opacity: (!metaPreviewPaneRoot.showLoadingSkeleton && DetailsController.hasContent && backdropImage.status
                  === Image.Ready) ? 0.5 : 0.0
        visible: opacity > 0.0
        Accessible.ignored: true

        ShapePath {
            strokeWidth: -1
            strokeColor: "transparent"
            fillItem: backdropImage

            PathRectangle {
                x: 0
                y: 0
                width: backdropShape.width
                height: backdropShape.height
                radius: Theme.radiusLg
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusLg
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
        id: previewLoadingState

        anchors.fill: parent
        anchors.margins: Theme.space2xl
        visible: metaPreviewPaneRoot.showLoadingSkeleton
        spacing: Theme.spaceXl
        Accessible.role: Accessible.ProgressBar
        Accessible.name: qsTr("Loading preview...")

        SkeletonBlock {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: Math.round(parent.width * 0.72)
            Layout.preferredHeight: 68
            radius: Theme.radiusSm
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            SkeletonBlock {
                Layout.preferredWidth: 64
                Layout.preferredHeight: 24
                radius: Theme.radiusXs
            }

            Item {
                Layout.fillWidth: true
            }

            SkeletonBlock {
                Layout.preferredWidth: 84
                Layout.preferredHeight: 24
                radius: Theme.radiusXs
            }

            Item {
                Layout.fillWidth: true
            }

            SkeletonBlock {
                Layout.preferredWidth: 88
                Layout.preferredHeight: 24
                radius: Theme.radiusXs
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            SkeletonBlock {
                Layout.fillWidth: true
                Layout.preferredHeight: 16
                radius: Theme.radiusXs
            }

            SkeletonBlock {
                Layout.fillWidth: true
                Layout.preferredHeight: 16
                radius: Theme.radiusXs
            }

            SkeletonBlock {
                Layout.fillWidth: true
                Layout.preferredHeight: 16
                radius: Theme.radiusXs
            }

            SkeletonBlock {
                Layout.preferredWidth: Math.round(parent.width * 0.64)
                Layout.preferredHeight: 16
                radius: Theme.radiusXs
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            SkeletonBlock {
                Layout.preferredWidth: 80
                Layout.preferredHeight: 14
                radius: Theme.radiusXs
            }

            Row {
                spacing: Theme.spaceSm

                SkeletonBlock {
                    width: 76
                    height: 30
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    width: 92
                    height: 30
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    width: 68
                    height: 30
                    radius: Theme.radiusPill
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            SkeletonBlock {
                Layout.preferredWidth: 64
                Layout.preferredHeight: 14
                radius: Theme.radiusXs
            }

            Row {
                spacing: Theme.spaceSm

                SkeletonBlock {
                    width: 112
                    height: 30
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    width: 96
                    height: 30
                    radius: Theme.radiusPill
                }
            }
        }

        Item {
            Layout.fillHeight: true
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceLg

            SkeletonBlock {
                Layout.preferredWidth: 120
                Layout.preferredHeight: metaPreviewPaneRoot.actionControlSize
                radius: Theme.radiusPill
            }

            Item {
                Layout.fillWidth: true
            }

            SkeletonBlock {
                Layout.preferredWidth: 140
                Layout.preferredHeight: metaPreviewPaneRoot.actionControlSize
                radius: Theme.radiusPill
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: Theme.spaceSm
        visible: !metaPreviewPaneRoot.showLoadingSkeleton && DetailsController.hasContent

        Flickable {
            id: previewFlickable

            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.rightMargin: Theme.spaceXs
            contentWidth: width
            contentHeight: contentColumn.implicitHeight + Theme.space2xl * 2
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            flickableDirection: Flickable.VerticalFlick
            activeFocusOnTab: true
            Accessible.role: Accessible.Grouping
            Accessible.name: DetailsController.title

            // The overlay bar lives at the pane's outer edge, inside the
            // content's right margin, so it never covers text or chips.
            T.ScrollBar.vertical: AppScrollBar {}

            // Tabbing to a chip below the fold must scroll it into view
            // (mirrors the DetailsPage/Settings flickable pattern).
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
                target: previewFlickable.Window.window

                function onActiveFocusItemChanged(): void {
                    var current = previewFlickable.Window.window.activeFocusItem;
                    while (current !== null) {
                        if (current === previewFlickable.contentItem) {
                            previewFlickable.ensureVisible(previewFlickable.Window.window.activeFocusItem);
                            break;
                        }
                        current = current.parent;
                    }
                }
            }

            ColumnLayout {
                id: contentColumn

                anchors.top: parent.top
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.topMargin: Theme.space2xl
                anchors.leftMargin: Theme.space2xl
                anchors.rightMargin: Theme.space2xl
                spacing: Theme.spaceXl

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: logoImg.visible ? 104 : titleLabel.implicitHeight

                    Image {
                        id: logoImg

                        anchors.horizontalCenter: parent.horizontalCenter
                        width: parent.width
                        height: 80
                        source: DetailsController.logoSource
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        cache: true
                        retainWhileLoading: false
                        sourceSize.width: ThemeHelper.cappedLogicalSize(360, Screen.devicePixelRatio, 720)
                        sourceSize.height: ThemeHelper.cappedLogicalSize(80, Screen.devicePixelRatio, 160)
                        visible: DetailsController.logoSource.length > 0 && status === Image.Ready
                        Accessible.ignored: true
                    }

                    Text {
                        id: titleLabel

                        anchors.left: parent.left
                        anchors.right: parent.right
                        visible: !logoImg.visible
                        Accessible.role: Accessible.Heading
                        text: DetailsController.title
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH1
                        font.weight: Font.DemiBold
                        font.capitalization: Font.AllUppercase
                        font.letterSpacing: 1.8
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceMd

                    Text {
                        visible: DetailsController.year.length > 0
                        text: DetailsController.year
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: metaPreviewPaneRoot.metadataFontSize
                        font.weight: Font.Medium
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    Text {
                        visible: DetailsController.runtime.length > 0
                        text: DetailsController.runtime
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: metaPreviewPaneRoot.metadataFontSize
                        font.weight: Font.Medium
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    RowLayout {
                        visible: DetailsController.rating.length > 0
                        spacing: Theme.spaceLg

                        Text {
                            text: DetailsController.rating
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.Medium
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
                }

                Text {
                    Layout.fillWidth: true
                    visible: DetailsController.description.length > 0
                    text: DetailsController.description
                    textFormat: Text.PlainText
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBodyLg
                    lineHeight: 1.55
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
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.space2xl
            Layout.rightMargin: Theme.space2xl
            Layout.bottomMargin: Theme.space2xl
            spacing: 0

            AppIconButton {
                visible: DetailsController.hasTrailer
                enabled: DetailsController.trailerSelectionId.length > 0
                iconName: "trailer"
                iconSize: Theme.iconXl
                buttonSize: metaPreviewPaneRoot.actionControlSize
                fillColor: Theme.overlay
                tooltipText: qsTr("Watch Trailer")
                onClicked: DetailsController.playTrailer()
            }

            Item {
                visible: DetailsController.hasTrailer
                Layout.preferredWidth: Theme.space2xl
                Layout.preferredHeight: 1
            }

            Rectangle {
                implicitHeight: metaPreviewPaneRoot.actionControlSize
                implicitWidth: previewActionRow.implicitWidth + Theme.spaceLg
                radius: Theme.radiusPill
                color: Theme.overlay
                border.color: Theme.highContrast ? Theme.border : "transparent"
                border.width: Theme.borderWidth

                RowLayout {
                    id: previewActionRow

                    anchors.centerIn: parent
                    spacing: Theme.spaceXxs

                    AppIconButton {
                        iconName: DetailsController.isInLibrary ? "remove-from-library" : "add-to-library"
                        iconSize: Theme.iconXl
                        buttonSize: metaPreviewPaneRoot.innerActionSize
                        iconColor: DetailsController.isInLibrary ? Theme.accentBright : Theme.textPrimary
                        tooltipText: DetailsController.isInLibrary ? qsTr("Remove from Library") : qsTr(
                                                                         "Add to Library")
                        accessibleName: qsTr("Library")
                        toggleControl: true
                        checkable: true
                        checked: DetailsController.isInLibrary
                        onClicked: DiscoverController.toggleLibraryPreview(DetailsController.mediaId)
                    }

                    Item {
                        implicitWidth: metaPreviewPaneRoot.innerActionSize
                        implicitHeight: metaPreviewPaneRoot.innerActionSize

                        AppIconButton {
                            id: watchedButton

                            anchors.fill: parent
                            iconName: "eye"
                            iconSize: Theme.iconXl
                            buttonSize: metaPreviewPaneRoot.innerActionSize
                            iconColor: Theme.textPrimary
                            tooltipText: DetailsController.isWatched ? qsTr("Mark Unwatched") : qsTr("Mark Watched")
                            accessibleName: qsTr("Watched")
                            toggleControl: true
                            // Not checkable: the button must not toggle itself
                            // away from the controller (a title with no saved
                            // library record cannot become watched), so checked
                            // stays bound to isWatched.
                            checked: DetailsController.isWatched
                            onClicked: DetailsController.toggleWatched()
                        }

                        Rectangle {
                            visible: DetailsController.isWatched
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            anchors.rightMargin: Theme.spaceXxs
                            anchors.bottomMargin: Theme.spaceXxs
                            width: metaPreviewPaneRoot.watchedBadgeSize
                            height: width
                            radius: width / 2
                            color: Theme.warning
                            Accessible.ignored: true

                            AppIcon {
                                anchors.centerIn: parent
                                iconName: "checkmark"
                                iconSize: Math.round(parent.width * 0.62)
                                tintColor: Theme.textOnLight
                            }
                        }
                    }
                }
            }

            Item {
                Layout.fillWidth: true
                Layout.minimumWidth: Theme.spaceSm
                Layout.preferredHeight: 1
            }

            AppButton {
                Layout.preferredHeight: metaPreviewPaneRoot.actionControlSize
                variant: "overlay"
                theatre: true
                iconName: "play"
                horizontalAlignment: Qt.AlignLeft
                text: qsTr("Show")
                buttonRadius: Theme.radiusPill
                leftPadding: Theme.spaceXl
                rightPadding: Theme.spaceXl
                onClicked: DiscoverController.playPreview()
            }
        }
    }
}
