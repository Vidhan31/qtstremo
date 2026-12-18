pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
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
    property bool pill: false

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
        readonly property bool keepFocusOnClick: true

        Layout.fillWidth: true
        implicitHeight: appTextFieldRoot.pill ? Theme.controlHeightMin : Theme.controlHeightLgMin
        radius: appTextFieldRoot.pill ? Theme.radiusPill : Theme.radiusMd
        color: {
            if (!input.enabled) {
                return Theme.overlay;
            }
            if (appTextFieldRoot.pill) {
                return input.activeFocus ? Theme.searchBarFocused : Theme.searchBarBackground;
            }
            return Theme.controlBackground;
        }
        border.color: {
            if (input.activeFocus) {
                return Theme.focusRing;
            }
            if (!input.enabled) {
                return Theme.borderSubtle;
            }
            if (appTextFieldRoot.hasError) {
                return Theme.danger;
            }
            if (appTextFieldRoot.pill) {
                return Theme.highContrast ? Theme.borderSubtle : "transparent";
            }
            return Theme.border;
        }
        border.width: input.activeFocus ? Theme.focusRingWidth : (appTextFieldRoot.pill && !appTextFieldRoot.hasError &&
                                                                  !Theme.highContrast ? 0 : Theme.borderWidth)

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: appTextFieldRoot.pill ? Theme.spaceLg : Theme.spaceMd
            anchors.rightMargin: Theme.spaceSm
            spacing: Theme.spaceSm

            AppIcon {
                visible: appTextFieldRoot.leadingIcon.length > 0
                iconName: appTextFieldRoot.leadingIcon
                iconSize: Theme.iconMd
                tintColor: Theme.textMuted
                Layout.alignment: Qt.AlignVCenter
            }

            // Plain TextInput, not T.TextField: GUI probing showed the
            // Templates control exposes no editable-text interface to
            // AT-SPI (its accessible object is the wrapper, and its
            // contentItem is not QML-assignable), while TextInput's
            // own accessible implementation provides it natively
            // (QQuickTextInputAccessible). All properties used here
            // are TextInput's own, so the swap is behaviour-neutral.
            TextInput {
                id: input

                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                color: input.enabled ? Theme.textPrimary : Theme.textMuted
                selectionColor: Theme.accentSoft
                selectedTextColor: Theme.textPrimary
                echoMode: (appTextFieldRoot.isPassword && !appTextFieldRoot.passwordVisible) ? TextInput.Password :
                                                                                               TextInput.Normal
                verticalAlignment: TextInput.AlignVCenter
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                inputMethodHints: appTextFieldRoot.inputMethodHints
                selectByMouse: true
                activeFocusOnTab: true
                // Automation contract (showing-state filtering, dialog
                // scoping, masked password names): docs/accessibility-e2e.md.
                Accessible.role: Accessible.EditableText
                Accessible.focusable: true
                Accessible.editable: !readOnly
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

                // Plain TextInput has no placeholder rendering (that is a
                // TextField-control feature), so draw it as an overlay
                // parented to the input itself: filling the input keeps
                // it in the input's text-area coordinates instead of
                // shifting by the RowLayout's left margin.
                Text {
                    anchors.fill: parent
                    visible: input.text.length === 0 && !input.preeditText
                    enabled: false
                    text: appTextFieldRoot.placeholderText
                    color: Theme.textMuted
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    Accessible.ignored: true
                }
            }

            AppIconButton {
                id: clearButton

                visible: appTextFieldRoot.clearable && input.text.length > 0
                iconName: "close"
                iconSize: Theme.iconSm
                buttonSize: Theme.touchTargetMin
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
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                iconColor: Theme.textSecondary
                tooltipText: appTextFieldRoot.passwordVisible ? qsTr("Hide password") : qsTr("Show password")
                accessibleName: appTextFieldRoot.passwordVisible ? qsTr("Hide password") : qsTr("Show password")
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
