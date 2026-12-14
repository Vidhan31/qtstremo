pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: shareDialogRoot

    property bool copied: false
    property string shareUrl: DetailsController.shareUrl
    property bool useCustomHandlers: false
    property bool copySucceeded: false

    signal copyRequested
    signal socialShareRequested(string platform)

    titleText: qsTr("Share")
    firstFocusItem: facebookShareButton
    firstTrapItem: closeShareButton
    lastTrapItem: copyShareButton
    anchors.centerIn: T.Overlay.overlay
    width: 420
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl

    Connections {
        target: shareDialogRoot

        function onOpened(): void {
            shareDialogRoot.copied = false;
        }
    }

    Timer {
        id: copiedResetTimer

        interval: 1800
        repeat: false
        onTriggered: {
            shareDialogRoot.copied = false;
            A11y.reset(qsTr("Link copied to clipboard"));
        }
    }

    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.borderStrong
        border.width: Theme.borderWidth
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: shareDialogRoot.titleText
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true

            Text {
                Layout.fillWidth: true
                text: shareDialogRoot.titleText
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.Bold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeShareButton

                iconName: "close"
                iconSize: 16
                buttonSize: 32
                tooltipText: qsTr("Close")
                onClicked: shareDialogRoot.close()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            T.Button {
                id: facebookShareButton

                Layout.fillWidth: true
                implicitHeight: Theme.controlHeightLg
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Share on Facebook")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("facebook");
                    } else {
                        DetailsController.shareSocial("facebook");
                    }
                }

                background: Rectangle {
                    radius: Theme.radiusMd
                    color: facebookShareButton.hovered ? Theme.facebookBlueHover : Theme.facebookBlue
                    border.color: facebookShareButton.visualFocus ? Theme.focusRingColor : "transparent"
                    border.width: facebookShareButton.visualFocus ? Theme.focusRingWidth : 0
                }

                contentItem: Item {
                    AppIcon {
                        anchors.centerIn: parent
                        iconName: "facebook"
                        iconSize: 18
                        tintColor: Theme.textOnAccent
                    }
                }
            }

            T.Button {
                id: xShareButton

                Layout.fillWidth: true
                implicitHeight: Theme.controlHeightLg
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Share on X")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("x");
                    } else {
                        DetailsController.shareSocial("x");
                    }
                }

                background: Rectangle {
                    radius: Theme.radiusMd
                    color: xShareButton.hovered ? Theme.surfaceHover : Theme.controlBackground
                    border.color: xShareButton.visualFocus ? Theme.focusRingColor : Theme.borderStrong
                    border.width: xShareButton.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                }

                contentItem: Item {
                    AppIcon {
                        anchors.centerIn: parent
                        iconName: "x"
                        iconSize: 18
                        tintColor: Theme.textPrimary
                    }
                }
            }

            T.Button {
                id: redditShareButton

                Layout.fillWidth: true
                implicitHeight: Theme.controlHeightLg
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Share on Reddit")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("reddit");
                    } else {
                        DetailsController.shareSocial("reddit");
                    }
                }

                background: Rectangle {
                    radius: Theme.radiusMd
                    color: redditShareButton.hovered ? "#ff571a" : "#ff4500"
                    border.color: redditShareButton.visualFocus ? Theme.focusRingColor : "transparent"
                    border.width: redditShareButton.visualFocus ? Theme.focusRingWidth : 0
                }

                contentItem: Item {
                    AppIcon {
                        anchors.centerIn: parent
                        iconName: "reddit"
                        iconSize: 18
                        tintColor: Theme.textOnAccent
                    }
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: Theme.controlHeightLg
            radius: Theme.radiusMd
            color: Theme.controlBackground
            border.color: Theme.border
            border.width: Theme.borderWidth

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceMd
                anchors.rightMargin: Theme.spaceXs
                spacing: Theme.spaceSm

                // Plain TextInput (not T.TextField) so the field exposes
                // a text interface to AT-SPI; see AppTextField.
                TextInput {
                    id: shareUrlField

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    text: shareDialogRoot.shareUrl
                    readOnly: true
                    selectByMouse: true
                    color: Theme.textSecondary
                    selectionColor: Theme.accentSoft
                    selectedTextColor: Theme.textPrimary
                    verticalAlignment: TextInput.AlignVCenter
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    activeFocusOnTab: true
                    Accessible.role: Accessible.EditableText
                    Accessible.focusable: true
                    Accessible.editable: !readOnly
                    Accessible.name: qsTr("Share link")
                }

                AppButton {
                    id: copyShareButton

                    variant: "primary"
                    iconName: shareDialogRoot.copied ? "checkmark" : "link"
                    text: shareDialogRoot.copied ? qsTr("Copied") : qsTr("Copy")
                    implicitHeight: 36
                    Accessible.defaultButton: true
                    onClicked: {
                        shareDialogRoot.copied = false;
                        shareDialogRoot.copySucceeded = false;
                        if (shareDialogRoot.useCustomHandlers) {
                            shareDialogRoot.copyRequested();
                        } else {
                            shareDialogRoot.copySucceeded = DetailsController.copyShareLink();
                        }
                        if (shareDialogRoot.copySucceeded) {
                            shareDialogRoot.copied = true;
                            copiedResetTimer.restart();
                            A11y.say(shareDialogRoot.contentItem, qsTr("Link copied to clipboard"), false);
                        }
                    }
                }
            }
        }
    }
}
