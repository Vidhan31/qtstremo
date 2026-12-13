pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.Popup {
    id: deleteAccountDialogRoot

    property string validationError: ""
    property Item previouslyFocusedItem: null

    modal: true
    focus: true
    anchors.centerIn: T.Overlay.overlay
    width: 420
    implicitHeight: implicitContentHeight + topPadding + bottomPadding
    padding: Theme.spaceXl
    closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside

    function capturePreviousFocus(): void {
        const focused = Window.window ? Window.window.activeFocusItem : null;
        deleteAccountDialogRoot.previouslyFocusedItem = (focused !== null && focused !== deleteAccountDialogRoot
                                                         && focused !== deleteAccountDialogRoot.contentItem) ? focused :
                                                                                                               null;
    }

    function restorePreviousFocus(): void {
        if (deleteAccountDialogRoot.previouslyFocusedItem !== null) {
            deleteAccountDialogRoot.previouslyFocusedItem.forceActiveFocus();
            deleteAccountDialogRoot.previouslyFocusedItem = null;
        }
    }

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

    // Record the opener before the popup takes focus into its content.
    onAboutToShow: deleteAccountDialogRoot.capturePreviousFocus()

    onOpened: {
        deleteAccountDialogRoot.validationError = "";
        passwordInput.text = "";
        passwordInput.forceInputFocus();
        passwordInput.setInputKeyNavigationTab(cancelButton);
        passwordInput.setInputKeyNavigationBacktab(deleteButton);
    }

    onClosed: {
        passwordInput.text = "";
        deleteAccountDialogRoot.restorePreviousFocus();
    }

    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.borderStrong
        border.width: Theme.borderWidth
    }

    contentItem: ColumnLayout {
        spacing: Theme.spaceLg

        Text {
            text: qsTr("Delete Account")
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH2
            font.weight: Font.Bold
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
            isPassword: true
            hasError: deleteAccountDialogRoot.validationError.length > 0
            placeholderText: qsTr("Account password")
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
