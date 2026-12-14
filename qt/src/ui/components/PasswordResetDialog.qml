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
    firstTrapItem: emailInput.textInputItem
    lastTrapItem: continueResetButton
    anchors.centerIn: T.Overlay.overlay
    width: 400
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl

    Component.onCompleted: {
        emailInput.setInputKeyNavigationTab(cancelResetButton);
        emailInput.setInputKeyNavigationBacktab(continueResetButton);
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

    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.borderStrong
        border.width: Theme.borderWidth
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: passwordResetDialogRoot.titleText
        spacing: Theme.spaceLg

        Text {
            text: qsTr("Reset Password")
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH2
            font.weight: Font.Bold
            Accessible.ignored: true
        }

        Text {
            Layout.fillWidth: true
            text: qsTr("Enter your account email address and we will open Stremio password recovery in your browser.")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            wrapMode: Text.WordWrap
        }

        AppBanner {
            Layout.fillWidth: true
            message: passwordResetDialogRoot.validationError
            severity: "error"
            // No dismiss button: it would sit inside the dialog focus trap
            // and break the loop. The error clears as soon as the user edits.
            dismissible: false
            onDismissed: passwordResetDialogRoot.validationError = ""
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
            spacing: Theme.spaceMd

            AppButton {
                id: cancelResetButton

                Layout.fillWidth: true
                variant: "secondary"
                text: qsTr("Cancel")
                KeyNavigation.tab: continueResetButton
                KeyNavigation.backtab: emailInput.textInputItem
                onClicked: passwordResetDialogRoot.close()
            }

            AppButton {
                id: continueResetButton

                Layout.fillWidth: true
                variant: "primary"
                text: qsTr("Continue")
                Accessible.defaultButton: true
                onClicked: passwordResetDialogRoot.submitReset()
            }
        }
    }
}
