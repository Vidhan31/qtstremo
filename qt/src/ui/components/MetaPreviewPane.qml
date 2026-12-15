pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: metaPreviewPaneRoot

    implicitWidth: Theme.previewDrawerWidth
    radius: Theme.radiusLg
    color: Theme.surface
    border.color: Theme.border
    border.width: Theme.borderWidth
    clip: true
    Accessible.role: Accessible.Grouping
    Accessible.name: !DetailsController.loading && DetailsController.hasContent ? DetailsController.title : ""

    Image {
        anchors.fill: parent
        source: DetailsController.backgroundSource.length > 0 ? DetailsController.backgroundSource :
                                                                DetailsController.posterSource
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: false
        retainWhileLoading: true
        sourceSize.width: ThemeHelper.cappedLogicalSize(360, Screen.devicePixelRatio, 720)
        sourceSize.height: ThemeHelper.cappedLogicalSize(540, Screen.devicePixelRatio, 1080)
        opacity: (status === Image.Ready || (status === Image.Loading && paintedWidth > 0)) ? 0.24 : 0.0
        Accessible.ignored: true
    }

    Rectangle {
        anchors.fill: parent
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

        anchors.centerIn: parent
        visible: DetailsController.loading
        spacing: Theme.spaceMd

        AppBusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 32
            implicitHeight: 32
            accessibleLabel: ""
        }

        Text {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Loading preview...")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spaceXl
        spacing: Theme.spaceLg
        visible: !DetailsController.loading && DetailsController.hasContent

        Flickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentWidth: width
            contentHeight: contentColumn.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            T.ScrollBar.vertical: AppScrollBar {}

            ColumnLayout {
                id: contentColumn

                width: parent.width
                spacing: Theme.spaceLg

                Item {
                    Layout.fillWidth: true
                    Layout.preferredHeight: logoImg.visible ? 76 : titleLabel.implicitHeight

                    Image {
                        id: logoImg

                        anchors.horizontalCenter: parent.horizontalCenter
                        width: parent.width
                        height: 76
                        source: DetailsController.logoSource
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        cache: true
                        retainWhileLoading: false
                        sourceSize.width: ThemeHelper.cappedLogicalSize(260, Screen.devicePixelRatio, 520)
                        sourceSize.height: ThemeHelper.cappedLogicalSize(76, Screen.devicePixelRatio, 152)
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
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                        font.weight: Font.Medium
                    }

                    Text {
                        visible: DetailsController.runtime.length > 0
                        text: DetailsController.runtime
                        textFormat: Text.PlainText
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                        font.weight: Font.Medium
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    RowLayout {
                        visible: DetailsController.rating.length > 0
                        spacing: Theme.spaceXs

                        Text {
                            text: DetailsController.rating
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
                    font.pixelSize: Theme.fontCaption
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
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            AppIconButton {
                visible: DetailsController.hasTrailer
                enabled: DetailsController.trailerSelectionId.length > 0
                iconName: "trailer"
                iconSize: Theme.iconLg
                buttonSize: Theme.controlHeight
                fillColor: Theme.controlBackground
                tooltipText: qsTr("Watch Trailer")
                onClicked: DetailsController.playTrailer()
            }

            Rectangle {
                implicitHeight: Theme.controlHeight
                implicitWidth: previewActionRow.implicitWidth + 8
                radius: Theme.radiusPill
                color: Theme.controlBackground
                border.color: Theme.border
                border.width: Theme.borderWidth

                RowLayout {
                    id: previewActionRow

                    anchors.centerIn: parent
                    spacing: Theme.spaceXxs

                    AppIconButton {
                        iconName: DetailsController.isInLibrary ? "remove-from-library" : "add-to-library"
                        iconSize: Theme.iconMd
                        buttonSize: Theme.touchTargetMin
                        iconColor: DetailsController.isInLibrary ? Theme.accent : Theme.textPrimary
                        tooltipText: DetailsController.isInLibrary ? qsTr("Remove from Library") : qsTr(
                                                                         "Add to Library")
                        accessibleName: qsTr("Library")
                        toggleControl: true
                        checkable: true
                        checked: DetailsController.isInLibrary
                        onClicked: DiscoverController.toggleLibraryPreview(DetailsController.mediaId)
                    }

                    AppIconButton {
                        iconName: DetailsController.isWatched ? "eye-off" : "eye"
                        iconSize: Theme.iconMd
                        buttonSize: Theme.touchTargetMin
                        iconColor: DetailsController.isWatched ? Theme.accent : Theme.textPrimary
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
                }
            }

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                variant: "primary"
                iconName: "play"
                text: qsTr("Show")
                buttonRadius: Theme.radiusPill
                onClicked: DiscoverController.playPreview()
            }
        }
    }
}
