pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: passwordResetDialogRoot

    property string initialEmail: ""
    property string validationError: ""

    titleText: qsTr("Reset Password")
    firstFocusItem: emailInput.textInputItem
    firstTrapItem: closeResetButton
    lastTrapItem: continueResetButton
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(Theme.dialogWidthMd, parent ? parent.width - Theme.spaceXl * 2 : Theme.dialogWidthMd)
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl

    Component.onCompleted: {
        closeResetButton.KeyNavigation.tab = emailInput.textInputItem;
        emailInput.setInputKeyNavigationTab(cancelResetButton);
        emailInput.setInputKeyNavigationBacktab(closeResetButton);
    }

    function submitReset(): void {
        if (!AuthController.requestPasswordReset(emailInput.text)) {
            passwordResetDialogRoot.validationError = qsTr("Please enter a valid email address");
            return;
        }
        passwordResetDialogRoot.validationError = "";
        passwordResetDialogRoot.close();
    }

    Connections {
        target: passwordResetDialogRoot

        function onOpened(): void {
            passwordResetDialogRoot.validationError = "";
            emailInput.text = passwordResetDialogRoot.initialEmail;
        }
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: passwordResetDialogRoot.titleText
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: qsTr("Reset Password")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeResetButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close")
                onClicked: passwordResetDialogRoot.close()
            }
        }

        Text {
            Layout.fillWidth: true
            text: qsTr("Enter your account email address and we will open Stremio password recovery in your browser.")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            lineHeight: Theme.lineHeightBody
            wrapMode: Text.WordWrap
        }

        AppTextField {
            id: emailInput

            Layout.fillWidth: true
            label: qsTr("Email address")
            placeholderText: qsTr("you@example.com")
            inputMethodHints: Qt.ImhEmailCharactersOnly | Qt.ImhNoAutoUppercase
            hasError: passwordResetDialogRoot.validationError.length > 0
            errorText: passwordResetDialogRoot.validationError
            onTextEditedByUser: passwordResetDialogRoot.validationError = ""
            onSubmitted: passwordResetDialogRoot.submitReset()
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                id: cancelResetButton

                variant: "secondary"
                buttonRadius: Theme.radiusPill
                text: qsTr("Cancel")
                KeyNavigation.tab: continueResetButton
                KeyNavigation.backtab: emailInput.textInputItem
                onClicked: passwordResetDialogRoot.close()
            }

            AppButton {
                id: continueResetButton

                variant: "primary"
                buttonRadius: Theme.radiusPill
                text: qsTr("Continue")
                Accessible.defaultButton: true
                KeyNavigation.backtab: cancelResetButton
                onClicked: passwordResetDialogRoot.submitReset()
            }
        }
    }
}
