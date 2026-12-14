pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

DialogShell {
    id: deleteAccountDialogRoot

    property string validationError: ""

    titleText: qsTr("Delete Account")
    firstFocusItem: passwordInput.textInputItem
    firstTrapItem: passwordInput.textInputItem
    lastTrapItem: deleteButton
    anchors.centerIn: T.Overlay.overlay
    width: 420
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl

    function submitDelete(): void {
        if (passwordInput.text.length === 0) {
            deleteAccountDialogRoot.validationError = qsTr("Please enter your account password to confirm.");
            return;
        }
        deleteAccountDialogRoot.validationError = "";
        AuthController.deleteAccount(passwordInput.text);
        passwordInput.text = "";
        deleteAccountDialogRoot.close();
    }

    Component.onCompleted: {
        passwordInput.setInputKeyNavigationTab(cancelButton);
        passwordInput.setInputKeyNavigationBacktab(deleteButton);
    }

    Connections {
        target: deleteAccountDialogRoot

        function onOpened(): void {
            deleteAccountDialogRoot.validationError = "";
            passwordInput.text = "";
        }

        function onClosed(): void {
            passwordInput.text = "";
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
        Accessible.name: deleteAccountDialogRoot.titleText
        Accessible.description: qsTr("This permanently deletes your Stremio account, library, and synced settings.")
        spacing: Theme.spaceLg

        Text {
            text: qsTr("Delete Account")
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH2
            font.weight: Font.Bold
            Accessible.ignored: true
        }

        Text {
            Layout.fillWidth: true
            text: qsTr(
                      "This permanently deletes your Stremio account, library, and synced settings. Enter your password to confirm.")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            wrapMode: Text.WordWrap
        }

        AppBanner {
            Layout.fillWidth: true
            message: deleteAccountDialogRoot.validationError
            severity: "error"
            dismissible: false
            visible: message.length > 0
        }

        AppTextField {
            id: passwordInput
            objectName: "deleteAccountPasswordInput"

            Layout.fillWidth: true
            label: qsTr("Account password")
            isPassword: true
            inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
            hasError: deleteAccountDialogRoot.validationError.length > 0
            errorText: deleteAccountDialogRoot.validationError
            placeholderText: qsTr("Enter your password")
            onTextEditedByUser: deleteAccountDialogRoot.validationError = ""
            onSubmitted: deleteAccountDialogRoot.submitDelete()
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            Item {
                Layout.fillWidth: true
            }

            AppButton {
                id: cancelButton
                objectName: "deleteAccountCancelButton"

                variant: "secondary"
                text: qsTr("Cancel")
                KeyNavigation.tab: deleteButton
                KeyNavigation.backtab: passwordInput.textInputItem
                onClicked: deleteAccountDialogRoot.close()
            }

            AppButton {
                id: deleteButton
                objectName: "deleteAccountDeleteButton"

                variant: "danger"
                text: qsTr("Delete Account")
                KeyNavigation.backtab: cancelButton
                onClicked: deleteAccountDialogRoot.submitDelete()
            }
        }
    }
}
