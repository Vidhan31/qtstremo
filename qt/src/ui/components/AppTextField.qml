pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

ColumnLayout {
    id: appTextFieldRoot

    property string label: ""
    property alias text: input.text
    property string placeholderText: ""
    property bool isPassword: false
    property bool passwordVisible: false
    property bool clearable: false
    property bool hasError: false
    // Spoken as the input's Accessible.description and shown under the
    // field while hasError is set; helperText shows otherwise.
    property string errorText: ""
    property string helperText: ""
    property string accessibleDescription: ""
    // Name override without the visible caption that `label` renders
    // (for rows whose visible title already labels the field).
    property string accessibleName: ""
    property int inputMethodHints: Qt.ImhNoPredictiveText
    property string leadingIcon: ""
    property alias inputEnabled: input.enabled
    property alias textInputItem: input
    property alias clearButtonItem: clearButton
    property alias labelItem: fieldLabel
    property bool searchEdit: false

    signal submitted
    signal cleared
    signal textEditedByUser(string value)

    spacing: Theme.spaceXs

    function forceInputFocus(): void {
        input.forceActiveFocus();
    }

    function clearInput(): void {
        input.clear();
    }

    // Dialogs trap Tab by linking the inner input into their focus loop.
    function setInputKeyNavigationTab(item: Item): void {
        input.KeyNavigation.tab = item;
    }

    function setInputKeyNavigationBacktab(item: Item): void {
        input.KeyNavigation.backtab = item;
    }

    function updateLabelledBy(): void {
        // labelledBy cannot be assigned null in Qt 6.12 (it warns), so
        // only set it when a label exists. Labels are static per field
        // instance in practice, so no stale reference can outlive one.
        if (appTextFieldRoot.label.length > 0) {
            input.Accessible.labelledBy = fieldLabel;
        }
    }

    Component.onCompleted: appTextFieldRoot.updateLabelledBy()
    onLabelChanged: appTextFieldRoot.updateLabelledBy()

    Text {
        id: fieldLabel

        visible: appTextFieldRoot.label.length > 0
        text: appTextFieldRoot.label
        color: input.enabled ? Theme.textSecondary : Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        font.weight: Font.Medium
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: Theme.controlHeightLgMin
        radius: Theme.radiusMd
        color: Theme.controlBackground
        border.color: input.activeFocus ? Theme.focusRing : (appTextFieldRoot.hasError ? Theme.danger : Theme.border)
        border.width: input.activeFocus ? Theme.focusRingWidth : Theme.borderWidth

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.spaceMd
            anchors.rightMargin: Theme.spaceSm
            spacing: Theme.spaceSm

            AppIcon {
                visible: appTextFieldRoot.leadingIcon.length > 0
                iconName: appTextFieldRoot.leadingIcon
                iconSize: 16
                tintColor: Theme.textMuted
                Layout.alignment: Qt.AlignVCenter
            }

            T.TextField {
                id: input

                Layout.fillWidth: true
                Layout.fillHeight: true
                color: Theme.textPrimary
                placeholderText: appTextFieldRoot.placeholderText
                placeholderTextColor: Theme.textMuted
                selectionColor: Theme.accentSoft
                selectedTextColor: Theme.textPrimary
                echoMode: (appTextFieldRoot.isPassword && !appTextFieldRoot.passwordVisible) ? TextInput.Password :
                                                                                               TextInput.Normal
                verticalAlignment: TextInput.AlignVCenter
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                inputMethodHints: appTextFieldRoot.inputMethodHints
                focus: true
                Accessible.name: appTextFieldRoot.accessibleName.length > 0 ? appTextFieldRoot.accessibleName : (
                                                                                  appTextFieldRoot.label.length > 0
                                                                                  ? appTextFieldRoot.label :
                                                                                    appTextFieldRoot.placeholderText)
                Accessible.description: (appTextFieldRoot.hasError && appTextFieldRoot.errorText.length > 0)
                                        ? appTextFieldRoot.errorText : appTextFieldRoot.accessibleDescription
                Accessible.searchEdit: appTextFieldRoot.searchEdit
                Accessible.passwordEdit: appTextFieldRoot.isPassword && !appTextFieldRoot.passwordVisible
                onTextEdited: appTextFieldRoot.textEditedByUser(input.text)
                onAccepted: appTextFieldRoot.submitted()
            }

            AppIconButton {
                id: clearButton

                visible: appTextFieldRoot.clearable && input.text.length > 0
                iconName: "close"
                iconSize: 13
                buttonSize: 28
                iconColor: Theme.textMuted
                tooltipText: qsTr("Clear")
                Layout.alignment: Qt.AlignVCenter
                onClicked: {
                    input.clear();
                    appTextFieldRoot.textEditedByUser("");
                    appTextFieldRoot.cleared();
                    // The button hides itself once empty; hand focus
                    // back to the input instead of dropping it.
                    appTextFieldRoot.forceInputFocus();
                }
            }

            AppIconButton {
                visible: appTextFieldRoot.isPassword
                iconName: appTextFieldRoot.passwordVisible ? "eye-off" : "eye"
                iconSize: 16
                buttonSize: 30
                iconColor: Theme.textSecondary
                tooltipText: appTextFieldRoot.passwordVisible ? qsTr("Hide password") : qsTr("Show password")
                accessibleName: qsTr("Show password")
                toggleControl: true
                checkable: true
                checked: appTextFieldRoot.passwordVisible
                Layout.alignment: Qt.AlignVCenter
                onClicked: {
                    appTextFieldRoot.passwordVisible = !appTextFieldRoot.passwordVisible;
                    A11y.say(appTextFieldRoot, appTextFieldRoot.passwordVisible ? qsTr("Password visible") : qsTr(
                                                                                      "Password hidden"), false);
                }
            }
        }
    }

    Text {
        visible: appTextFieldRoot.hasError && appTextFieldRoot.errorText.length > 0
        text: appTextFieldRoot.errorText
        color: Theme.danger
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        wrapMode: Text.WordWrap
        Layout.fillWidth: true
        Accessible.ignored: true
    }

    Text {
        visible: !appTextFieldRoot.hasError && appTextFieldRoot.helperText.length > 0
        text: appTextFieldRoot.helperText
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        wrapMode: Text.WordWrap
        Layout.fillWidth: true
        Accessible.ignored: true
    }
}
