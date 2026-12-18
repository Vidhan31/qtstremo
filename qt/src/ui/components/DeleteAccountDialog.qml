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
    firstTrapItem: closeDeleteButton
    lastTrapItem: deleteButton
    anchors.centerIn: T.Overlay.overlay
    width: Math.min(Theme.dialogWidthMd, parent ? parent.width - Theme.spaceXl * 2 : Theme.dialogWidthMd)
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
        closeDeleteButton.KeyNavigation.tab = passwordInput.textInputItem;
        passwordInput.setInputKeyNavigationTab(cancelButton);
        passwordInput.setInputKeyNavigationBacktab(closeDeleteButton);
    }

    Connections {
        target: deleteAccountDialogRoot

        function onOpened(): void {
            deleteAccountDialogRoot.validationError = "";
            passwordInput.text = "";
        }

        function onAboutToHide(): void {
            passwordInput.text = "";
        }

        function onClosed(): void {
            passwordInput.text = "";
        }
    }

    contentItem: ColumnLayout {
        Accessible.role: Accessible.Dialog
        Accessible.name: deleteAccountDialogRoot.titleText
        Accessible.description: qsTr("This permanently deletes your Stremio account, library, and synced settings.")
        spacing: Theme.spaceLg

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: qsTr("Delete Account")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                Accessible.ignored: true
            }

            AppIconButton {
                id: closeDeleteButton

                iconName: "close"
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close")
                onClicked: deleteAccountDialogRoot.close()
            }
        }

        Text {
            Layout.fillWidth: true
            text: qsTr(
                      "This permanently deletes your Stremio account, library, and synced settings. Enter your password to confirm.")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            lineHeight: Theme.lineHeightBody
            wrapMode: Text.WordWrap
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
                buttonRadius: Theme.radiusPill
                text: qsTr("Cancel")
                KeyNavigation.tab: deleteButton
                KeyNavigation.backtab: passwordInput.textInputItem
                onClicked: deleteAccountDialogRoot.close()
            }

            AppButton {
                id: deleteButton
                objectName: "deleteAccountDeleteButton"

                variant: "danger"
                buttonRadius: Theme.radiusPill
                text: qsTr("Delete Account")
                KeyNavigation.backtab: cancelButton
                onClicked: deleteAccountDialogRoot.submitDelete()
            }
        }
    }
}
