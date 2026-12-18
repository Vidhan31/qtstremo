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
    width: Math.min(Theme.dialogWidthMd, parent ? parent.width - Theme.spaceXl * 2 : Theme.dialogWidthMd)
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl

    Connections {
        target: shareDialogRoot

        function onOpened(): void {
            shareDialogRoot.copied = false;
            shareUrlField.cursorPosition = 0;
        }
    }

    // Initial focus lands on the Facebook button, which sits after
    // the header close button in the tab order; wire its Shift-Tab
    // back to Close so the trap ends are actually reachable (DialogShell
    // only loops firstTrapItem/lastTrapItem).
    Component.onCompleted: facebookShareButton.KeyNavigation.backtab = closeShareButton

    Timer {
        id: copiedResetTimer

        interval: 1800
        repeat: false
        onTriggered: {
            shareDialogRoot.copied = false;
            A11y.reset(qsTr("Link copied to clipboard"));
        }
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
                font.weight: Font.DemiBold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeShareButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close")
                onClicked: shareDialogRoot.close()
            }
        }

        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: Theme.spaceMd

            AppButton {
                id: facebookShareButton

                variant: "facebook"
                buttonRadius: Theme.radiusPill
                iconName: "facebook"
                iconSize: Theme.iconLg
                implicitWidth: Theme.controlHeightLg
                implicitHeight: Theme.controlHeightLg
                leftPadding: 0
                rightPadding: 0
                accessibleName: qsTr("Share on Facebook")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("facebook");
                    } else {
                        DetailsController.shareSocial("facebook");
                    }
                }
            }

            AppButton {
                id: xShareButton

                variant: "x"
                buttonRadius: Theme.radiusPill
                iconName: "x"
                iconSize: Theme.iconLg
                implicitWidth: Theme.controlHeightLg
                implicitHeight: Theme.controlHeightLg
                leftPadding: 0
                rightPadding: 0
                accessibleName: qsTr("Share on X")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("x");
                    } else {
                        DetailsController.shareSocial("x");
                    }
                }
            }

            AppButton {
                id: redditShareButton

                variant: "reddit"
                buttonRadius: Theme.radiusPill
                iconName: "reddit"
                iconSize: Theme.iconLg
                implicitWidth: Theme.controlHeightLg
                implicitHeight: Theme.controlHeightLg
                leftPadding: 0
                rightPadding: 0
                accessibleName: qsTr("Share on Reddit")
                onClicked: {
                    if (shareDialogRoot.useCustomHandlers) {
                        shareDialogRoot.socialShareRequested("reddit");
                    } else {
                        DetailsController.shareSocial("reddit");
                    }
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: Theme.controlHeightLg
            radius: Theme.radiusPill
            color: Theme.settingsCardBackground
            border.color: shareUrlField.activeFocus ? Theme.focusRing : (Theme.highContrast ? Theme.border :
                                                                                              Theme.settingsCardBorder)
            border.width: shareUrlField.activeFocus ? Theme.focusRingWidth : Theme.borderWidth

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceLg
                anchors.rightMargin: Theme.spaceXs
                spacing: Theme.spaceSm

                // Plain TextInput (not T.TextField) so the field exposes
                // a text interface to AT-SPI; see AppTextField.
                TextInput {
                    id: shareUrlField

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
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
                    buttonRadius: Theme.radiusPill
                    iconName: shareDialogRoot.copied ? "checkmark" : "link"
                    text: shareDialogRoot.copied ? qsTr("Copied") : qsTr("Copy")
                    implicitHeight: Theme.touchTargetMin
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
