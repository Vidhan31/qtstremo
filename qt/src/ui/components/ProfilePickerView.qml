pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: profilePickerViewRoot

    property bool canDismiss: false
    property string mode: "pick" // "pick" | "pin" | "create" | "edit" | "import"
    property string pendingProfileId: ""
    property string pendingProfileName: ""
    property int pendingProfileAvatar: 0
    property bool pendingProfileHasGravatar: false
    property bool pendingProfileHasPin: false
    property bool pendingProfileCanManageAddons: true
    property bool pendingProfileIsMaster: false
    property int createAvatarIndex: 0
    property int editAvatarIndex: 0
    property int importAvatarIndex: 0
    property string importTargetProfileId: ""
    property double activeManagerOperationId: 0
    property Item previouslyFocusedItem: null
    // Preset pictures are the upstream-hosted images for indices
    // 0..ThemeHelper.avatarPresetCount-1; the stored profile value is
    // just the index, which syncs with the account like the Gravatar.
    readonly property list<int> autoLockPresetValues: [0, 300000, 900000, 1800000, 3600000, 14400000]
    property bool deleteConfirmArmed: false

    Connections {
        target: ProfilePickerController

        function onStateChanged(): void {
            if (ProfilePickerController.locked) {
                A11y.say(profilePickerViewRoot, qsTr("Profile Locked"), false);
            } else {
                A11y.reset(qsTr("Profile Locked"));
            }
        }
    }

    // Combo labels (presets + optional custom entry) are computed in
    // ProfilePickerController from the same snapshot; the preset values
    // here only map indices back to timeouts.
    function autoLockCurrentIndex(): int {
        const presetIndex = profilePickerViewRoot.autoLockPresetValues.indexOf(
                  ProfilePickerController.profileLockTimeoutMs);
        return presetIndex >= 0 ? presetIndex : profilePickerViewRoot.autoLockPresetValues.length;
    }

    // Spoken tile status, in the same priority order as the visible
    // status line below (Master, Locked, PIN, add-ons), with the
    // current profile appended when the tile is the active one.
    function profileStatusDescription(isMaster: bool, locked: bool, hasPin: bool, canManageAddons: bool, selected: bool):
    string {
        let description = "";
        if (isMaster) {
            description = qsTr("Master");
        }
        if (locked) {
            description = description.length > 0 ? qsTr("%1, %2").arg(description).arg(qsTr("Locked")) : qsTr("Locked");
        }
        if (hasPin) {
            description = description.length > 0 ? qsTr("%1, %2").arg(description).arg(qsTr("PIN protected")) : qsTr(
                                                       "PIN protected");
        }
        if (!canManageAddons) {
            description = description.length > 0 ? qsTr("%1, %2").arg(description).arg(qsTr("Add-ons locked")) : qsTr(
                                                       "Add-ons locked");
        }
        if (selected) {
            description = description.length > 0 ? qsTr("%1, %2").arg(description).arg(qsTr("Current profile")) : qsTr(
                                                       "Current profile");
        }
        return description;
    }

    visible: ProfilePickerController.open && AuthController.authenticated
    color: Theme.scrim
    z: 90
    Accessible.role: Accessible.Dialog
    Accessible.name: headingText.text
    Accessible.ignored: !visible

    // Main disables the splash/auth/workspace/player/banner layers while
    // the picker is open, so the tab chain cannot escape behind the
    // scrim; capture runs before those bindings settle and restore is
    // deferred until they have re-enabled.
    onVisibleChanged: {
        if (visible) {
            profilePickerViewRoot.capturePreviousFocus();
            initialFocusTimer.restart();
        } else if (profilePickerViewRoot.previouslyFocusedItem !== null) {
            restoreFocusTimer.restart();
        }
    }

    function capturePreviousFocus(): void {
        const focused = Window.window.activeFocusItem;
        profilePickerViewRoot.previouslyFocusedItem = (focused !== null && focused !== profilePickerViewRoot) ? focused :
                                                                                                                null;
    }

    function restorePreviousFocus(): void {
        if (profilePickerViewRoot.previouslyFocusedItem !== null) {
            profilePickerViewRoot.previouslyFocusedItem.forceActiveFocus();
            profilePickerViewRoot.previouslyFocusedItem = null;
        }
    }

    function focusFirstProfileTile(): void {
        if (!profilePickerViewRoot.visible || profilePickerViewRoot.mode !== "pick") {
            return;
        }
        const tile = profileGrid.itemAtIndex(0);
        if (tile !== null) {
            tile.forceActiveFocus();
        } else if (pickerCloseButton.visible) {
            pickerCloseButton.forceActiveFocus();
        }
    }

    function resetToPick(): void {
        profilePickerViewRoot.mode = "pick";
        profilePickerViewRoot.activeManagerOperationId = 0;
        if (profilePickerViewRoot.deleteConfirmArmed) {
            A11y.reset(profilePickerViewRoot.deleteConfirmMessage());
        }
        profilePickerViewRoot.deleteConfirmArmed = false;
        deleteConfirmTimer.stop();
        pinInput.clearInput();
        createNameInput.clearInput();
        createPinInput.clearInput();
        createCloneAddonsCheck.checked = true;
        createCanManageCheck.checked = true;
        profilePickerViewRoot.createAvatarIndex = 0;
        createGravatarEmailInput.clearInput();
        editNameInput.clearInput();
        editNewPinInput.clearInput();
        editRemovePinCheck.checked = false;
        profilePickerViewRoot.editAvatarIndex = 0;
        editCanManageCheck.checked = true;
        editGravatarEmailInput.clearInput();
        editRemoveGravatarCheck.checked = false;
        editAddonUrlInput.clearInput();
        importEmailInput.clearInput();
        importPasswordInput.clearInput();
        importIntoNewProfileCheck.checked = true;
        profilePickerViewRoot.importTargetProfileId = "";
        importNewNameInput.clearInput();
        importNewPinInput.clearInput();
        importCanManageCheck.checked = true;
        profilePickerViewRoot.importAvatarIndex = 0;
        profilePickerViewRoot.pendingProfileHasGravatar = false;
        ProfilePickerController.clearError();
        initialFocusTimer.restart();
    }

    function enterMode(nextMode: string): void {
        profilePickerViewRoot.activeManagerOperationId = 0;
        profilePickerViewRoot.mode = nextMode;
    }

    function submitCreateProfile(): void {
        // The email linked to the Gravatar is hashed on its way to the
        // API; a blank field leaves the new profile Gravatar-free.
        ProfilePickerController.createProfile(createNameInput.text, createCloneAddonsCheck.checked, createPinInput.text,
                                              createCanManageCheck.checked, profilePickerViewRoot.createAvatarIndex,
                                              createGravatarEmailInput.text);
        const operationId = ProfilePickerController.lastSubmittedOperationId;
        if (operationId !== 0) {
            profilePickerViewRoot.activeManagerOperationId = operationId;
        }
    }

    function submitUpdateProfile(): void {
        // A blank Gravatar email keeps the existing picture unless
        // removal was ticked; a typed email replaces it.
        ProfilePickerController.updateProfile(profilePickerViewRoot.pendingProfileId, editNameInput.text,
                                              editNewPinInput.text, editRemovePinCheck.checked,
                                              editCanManageCheck.checked, profilePickerViewRoot.editAvatarIndex,
                                              editGravatarEmailInput.text, editRemoveGravatarCheck.checked);
        const operationId = ProfilePickerController.lastSubmittedOperationId;
        if (operationId !== 0) {
            profilePickerViewRoot.activeManagerOperationId = operationId;
        }
    }

    function submitDeleteProfile(): void {
        ProfilePickerController.deleteProfile(profilePickerViewRoot.pendingProfileId);
        const operationId = ProfilePickerController.lastSubmittedOperationId;
        if (operationId !== 0) {
            profilePickerViewRoot.activeManagerOperationId = operationId;
        }
    }

    function submitImportAccount(): void {
        const targetId = importIntoNewProfileCheck.checked ? "" : profilePickerViewRoot.importTargetProfileId;
        ProfilePickerController.importAccount(importEmailInput.text, importPasswordInput.text, targetId,
                                              importNewNameInput.text, importNewPinInput.text,
                                              profilePickerViewRoot.importAvatarIndex, importCanManageCheck.checked);
        const operationId = ProfilePickerController.lastSubmittedOperationId;
        if (operationId !== 0) {
            profilePickerViewRoot.activeManagerOperationId = operationId;
        }
    }

    function deleteConfirmMessage(): string {
        return qsTr("Press again to delete profile %1. This cannot be undone.").arg(
                    profilePickerViewRoot.pendingProfileName);
    }

    function handleDeleteProfileActivation(): void {
        if (profilePickerViewRoot.deleteConfirmArmed) {
            profilePickerViewRoot.deleteConfirmArmed = false;
            deleteConfirmTimer.stop();
            A11y.reset(profilePickerViewRoot.deleteConfirmMessage());
            profilePickerViewRoot.submitDeleteProfile();
        } else {
            profilePickerViewRoot.deleteConfirmArmed = true;
            deleteConfirmTimer.restart();
            A11y.say(deleteProfileButton, profilePickerViewRoot.deleteConfirmMessage(), true);
        }
    }

    Timer {
        id: initialFocusTimer

        interval: 0
        repeat: false
        onTriggered: profilePickerViewRoot.focusFirstProfileTile()
    }

    Timer {
        id: restoreFocusTimer

        interval: 0
        repeat: false
        onTriggered: {
            if (!profilePickerViewRoot.visible) {
                profilePickerViewRoot.restorePreviousFocus();
            }
        }
    }

    Timer {
        id: deleteConfirmTimer

        interval: 5000
        repeat: false
        onTriggered: {
            profilePickerViewRoot.deleteConfirmArmed = false;
            A11y.reset(profilePickerViewRoot.deleteConfirmMessage());
        }
    }

    Connections {
        target: ProfilePickerController

        function onStateChanged(): void {
            if (!ProfilePickerController.open) {
                profilePickerViewRoot.resetToPick();
                ProfilePickerController.clearManagerMessage();
            }
        }

        function onManagerOperationCompleted(operationId: double): void {
            // The submitted operation's own success acknowledgment
            // resets the matching form; a profiles snapshot alone
            // (which arrives for many reasons) never signals success.
            if (operationId !== 0 && operationId === profilePickerViewRoot.activeManagerOperationId && (
                        profilePickerViewRoot.mode === "create" || profilePickerViewRoot.mode === "edit"
                        || profilePickerViewRoot.mode === "import")) {
                profilePickerViewRoot.resetToPick();
            }
        }
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
    }

    Keys.onEscapePressed: {
        if (profilePickerViewRoot.mode !== "pick") {
            profilePickerViewRoot.resetToPick();
            ProfilePickerController.clearManagerMessage();
        } else if (profilePickerViewRoot.canDismiss) {
            ProfilePickerController.closePicker();
        }
    }

    Rectangle {
        anchors.centerIn: parent
        width: Math.min(profilePickerViewRoot.width - 48, 580)
        height: Math.min(dialogCol.implicitHeight + Theme.space2xl * 2, Math.max(240, profilePickerViewRoot.height
                                                                                 - 48))

        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.modalBorder
        border.width: Theme.borderWidth

        Flickable {
            id: pickerDialogFlickable

            anchors.fill: parent
            anchors.margins: Theme.space2xl
            contentWidth: width
            contentHeight: dialogCol.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            function ensureVisible(item: Item): void {
                if (item === null) {
                    return;
                }
                var offsetY = 0;
                var current = item;
                while (current !== null && current !== contentItem) {
                    offsetY += current.y;
                    current = current.parent;
                }
                if (current !== contentItem) {
                    return;
                }
                if (offsetY < contentY) {
                    contentY = offsetY;
                } else if (offsetY + item.height > contentY + height) {
                    contentY = offsetY + item.height - height;
                }
                const maxY = Math.max(0, contentHeight - height);
                contentY = Math.max(0, Math.min(contentY, maxY));
            }

            Connections {
                target: pickerDialogFlickable.Window.window

                function onActiveFocusItemChanged(): void {
                    const win = pickerDialogFlickable.Window.window;
                    if (win === null) {
                        return;
                    }
                    var current = win.activeFocusItem;
                    while (current !== null) {
                        if (current === dialogCol) {
                            pickerDialogFlickable.ensureVisible(win.activeFocusItem);
                            break;
                        }
                        current = current.parent;
                    }
                }
            }

            ColumnLayout {
                id: dialogCol

                width: parent.width
                spacing: Theme.spaceLg

                RowLayout {
                    Layout.fillWidth: true

                    Item {
                        Layout.preferredWidth: 32
                        visible: profilePickerViewRoot.canDismiss
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        Text {
                            id: headingText

                            Layout.alignment: Qt.AlignHCenter
                            Accessible.role: Accessible.Heading
                            text: {
                                if (profilePickerViewRoot.mode === "pin") {
                                    return qsTr("Enter PIN for %1").arg(profilePickerViewRoot.pendingProfileName);
                                }
                                if (profilePickerViewRoot.mode === "create") {
                                    return qsTr("Create Profile");
                                }
                                if (profilePickerViewRoot.mode === "edit") {
                                    return qsTr("Edit %1").arg(profilePickerViewRoot.pendingProfileName);
                                }
                                if (profilePickerViewRoot.mode === "import") {
                                    return qsTr("Import Account");
                                }
                                if (ProfilePickerController.locked) {
                                    return qsTr("Profile Locked");
                                }
                                return qsTr("Who is watching?");
                            }
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontH1
                            font.weight: Font.DemiBold
                        }

                        Text {
                            Layout.alignment: Qt.AlignHCenter
                            text: {
                                if (profilePickerViewRoot.mode === "pin") {
                                    return qsTr("Enter this profile's PIN to continue");
                                }
                                if (profilePickerViewRoot.mode === "create") {
                                    return qsTr("Add a profile to your Stremio account");
                                }
                                if (profilePickerViewRoot.mode === "edit") {
                                    return qsTr("Update profile details, PIN, or remove this profile");
                                }
                                if (profilePickerViewRoot.mode === "import") {
                                    return qsTr("Import library items and add-ons from another Stremio account");
                                }
                                if (ProfilePickerController.locked) {
                                    return qsTr("Select a profile to continue");
                                }
                                return qsTr("Choose a profile on this account");
                            }
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                        }
                    }

                    AppIconButton {
                        id: pickerCloseButton

                        visible: profilePickerViewRoot.canDismiss
                        iconName: "close"
                        iconSize: Theme.iconMd
                        buttonSize: Theme.touchTargetMin
                        tooltipText: qsTr("Close")
                        onClicked: ProfilePickerController.closePicker()
                    }
                }

                AppBanner {
                    Layout.fillWidth: true
                    message: ProfilePickerController.errorMessage.length > 0 ? ProfilePickerController.errorMessage :
                                                                               ProfilePickerController.managerMessage
                    severity: {
                        if (ProfilePickerController.errorMessage.length > 0) {
                            return "error";
                        }
                        if (ProfilePickerController.managerIsWarning) {
                            return "warning";
                        }
                        return ProfilePickerController.managerIsSuccess ? "info" : "error";
                    }
                    onDismissed: {
                        ProfilePickerController.clearError();
                        ProfilePickerController.clearManagerMessage();
                    }
                }

                // Pick profile mode
                ColumnLayout {
                    visible: profilePickerViewRoot.mode === "pick"
                    Accessible.ignored: !visible
                    Layout.fillWidth: true
                    spacing: Theme.spaceLg

                    GridView {
                        id: profileGrid

                        Layout.fillWidth: true
                        Layout.preferredHeight: Math.min(contentHeight, 280)
                        cellWidth: 168
                        cellHeight: 136
                        clip: true
                        model: ProfilePickerController.profiles

                        delegate: T.Button {
                            id: profileTile

                            required property string profileId
                            required property string name
                            required property string avatarLetter
                            required property bool hasPin
                            required property bool canManageAddons
                            required property bool locked
                            required property int avatar
                            required property string gravatar
                            required property string avatarSource
                            required property bool isMaster
                            required property bool selected

                            width: 156
                            height: 126
                            focusPolicy: Qt.StrongFocus
                            Accessible.role: Accessible.Button
                            Accessible.name: profileTile.name
                            Accessible.selected: profileTile.selected
                            Accessible.description: profilePickerViewRoot.profileStatusDescription(profileTile.isMaster,
                                                                                                   profileTile.locked,
                                                                                                   profileTile.hasPin,
                                                                                                   profileTile.canManageAddons,
                                                                                                   profileTile.selected)
                            onClicked: {
                                ProfilePickerController.clearError();
                                ProfilePickerController.clearManagerMessage();
                                if (profileTile.selected && !ProfilePickerController.locked) {
                                    ProfilePickerController.closePicker();
                                } else if (profileTile.hasPin) {
                                    profilePickerViewRoot.pendingProfileId = profileTile.profileId;
                                    profilePickerViewRoot.pendingProfileName = profileTile.name;
                                    profilePickerViewRoot.enterMode("pin");
                                    pinInput.clearInput();
                                    pinInput.forceInputFocus();
                                } else {
                                    ProfilePickerController.selectProfile(profileTile.profileId, "");
                                }
                            }

                            background: Rectangle {
                                radius: Theme.radiusMd
                                color: profileTile.hovered ? Theme.surfaceHover : Theme.settingsCardBackground
                                border.color: profileTile.visualFocus ? Theme.focusRingColor : (profileTile.selected
                                                                                                ? Theme.accent : (
                                                                                                      Theme.highContrast
                                                                                                      ? Theme.border :
                                                                                                        Theme.settingsCardBorder))
                                border.width: profileTile.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                            }

                            contentItem: Item {
                                ColumnLayout {
                                    anchors.centerIn: parent
                                    width: parent.width - Theme.spaceMd
                                    spacing: Theme.spaceSm

                                    AppAvatar {
                                        Layout.alignment: Qt.AlignHCenter
                                        avatarSource: profileTile.avatarSource
                                        avatarLetter: profileTile.avatarLetter
                                        avatarSize: 52
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: profileTile.name
                                        textFormat: Text.PlainText
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontBody
                                        font.weight: Font.DemiBold
                                        horizontalAlignment: Text.AlignHCenter
                                        elide: Text.ElideRight
                                    }

                                    RowLayout {
                                        Layout.alignment: Qt.AlignHCenter
                                        spacing: Theme.spaceXs

                                        AppIcon {
                                            visible: profileTile.hasPin && !profileTile.isMaster
                                            iconName: "lock"
                                            iconSize: Theme.iconXs
                                            tintColor: Theme.textMuted
                                        }

                                        Text {
                                            text: {
                                                if (profileTile.isMaster) {
                                                    return qsTr("Master");
                                                }
                                                if (profileTile.locked) {
                                                    return qsTr("Locked");
                                                }
                                                if (profileTile.hasPin) {
                                                    return qsTr("PIN protected");
                                                }
                                                return profileTile.canManageAddons ? "" : qsTr("Add-ons locked");
                                            }
                                            textFormat: Text.PlainText
                                            color: Theme.textMuted
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontMicro
                                        }
                                    }
                                }

                                AppIconButton {
                                    visible: ProfilePickerController.canManageProfiles &&
                                             !ProfilePickerController.locked && ContentSettingsController.canCustomize
                                             && profileTile.profileId !== ProfilePickerController.activeProfileId
                                    anchors.top: parent.top
                                    anchors.right: editProfileButton.left
                                    anchors.rightMargin: Theme.spaceXs
                                    iconName: "sort-up-down"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    tooltipText: qsTr("Customize catalogs for %1").arg(profileTile.name)
                                    accessibleName: qsTr("Customize catalogs for %1").arg(profileTile.name)
                                    onClicked: {
                                        ContentSettingsController.setTargetProfile(profileTile.profileId);
                                        ContentSettingsController.openForGroup("Board");
                                    }
                                }

                                AppIconButton {
                                    id: editProfileButton

                                    visible: ProfilePickerController.canManageProfiles &&
                                             !ProfilePickerController.locked
                                    anchors.top: parent.top
                                    anchors.right: parent.right
                                    iconName: "settings-outline"
                                    iconSize: Theme.iconSm
                                    buttonSize: Theme.touchTargetMin
                                    tooltipText: qsTr("Edit profile %1").arg(profileTile.name)
                                    accessibleName: qsTr("Edit profile %1").arg(profileTile.name)
                                    onClicked: {
                                        ProfilePickerController.clearError();
                                        ProfilePickerController.clearManagerMessage();
                                        ProfilePickerController.selectProfileForEdit(profileTile.profileId);
                                        profilePickerViewRoot.pendingProfileId = profileTile.profileId;
                                        profilePickerViewRoot.pendingProfileName = profileTile.name;
                                        profilePickerViewRoot.pendingProfileAvatar = profileTile.avatar;
                                        profilePickerViewRoot.pendingProfileHasGravatar = profileTile.gravatar.length
                                                > 0;
                                        profilePickerViewRoot.pendingProfileHasPin = profileTile.hasPin;
                                        profilePickerViewRoot.pendingProfileCanManageAddons
                                                = profileTile.canManageAddons;
                                        profilePickerViewRoot.pendingProfileIsMaster = profileTile.isMaster;
                                        editNameInput.text = profileTile.name;
                                        profilePickerViewRoot.editAvatarIndex = Math.max(0, Math.min(
                                                                                             ThemeHelper.avatarPresetCount
                                                                                             - 1, profileTile.avatar));

                                        editCanManageCheck.checked = profileTile.canManageAddons;
                                        editNewPinInput.clearInput();
                                        editRemovePinCheck.checked = false;
                                        editGravatarEmailInput.clearInput();
                                        editRemoveGravatarCheck.checked = false;
                                        profilePickerViewRoot.enterMode("edit");
                                        editNameInput.forceInputFocus();
                                    }
                                }
                            }
                        }
                    }

                    RowLayout {
                        visible: ProfilePickerController.canManageProfiles && !ProfilePickerController.locked
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            visible: ProfilePickerController.maxProfiles === 0
                                     || ProfilePickerController.profiles.count < ProfilePickerController.maxProfiles
                            Layout.fillWidth: true
                            variant: "secondary"
                            iconName: "add-to-library"
                            text: qsTr("Add Profile")
                            onClicked: {
                                ProfilePickerController.clearError();
                                ProfilePickerController.clearManagerMessage();
                                createNameInput.clearInput();
                                createPinInput.clearInput();
                                createCloneAddonsCheck.checked = true;
                                createCanManageCheck.checked = true;
                                profilePickerViewRoot.createAvatarIndex = 0;
                                createGravatarEmailInput.clearInput();
                                profilePickerViewRoot.enterMode("create");
                                createNameInput.forceInputFocus();
                            }
                        }

                        AppButton {
                            visible: ProfilePickerController.isMasterAccount
                            Layout.fillWidth: true
                            variant: "secondary"
                            iconName: "download"
                            text: qsTr("Import Account")
                            onClicked: {
                                ProfilePickerController.clearError();
                                ProfilePickerController.clearManagerMessage();
                                importEmailInput.clearInput();
                                importPasswordInput.clearInput();
                                importIntoNewProfileCheck.checked = true;
                                profilePickerViewRoot.importTargetProfileId = "";
                                importNewNameInput.clearInput();
                                importNewPinInput.clearInput();
                                importCanManageCheck.checked = true;
                                profilePickerViewRoot.importAvatarIndex = 0;
                                profilePickerViewRoot.enterMode("import");
                                importEmailInput.forceInputFocus();
                            }
                        }
                    }

                    RowLayout {
                        visible: !ProfilePickerController.locked && ProfilePickerController.canLockProfile
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        Text {
                            id: autoLockLabel

                            Layout.fillWidth: true
                            text: qsTr("Auto-lock after inactivity")
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                        }

                        AppComboBox {
                            id: autoLockCombo

                            Layout.preferredWidth: 180
                            enabled: ProfilePickerController.canEditProfileLockTimeout
                            Accessible.labelledBy: autoLockLabel
                            model: ProfilePickerController.autoLockLabels
                            currentIndex: profilePickerViewRoot.autoLockCurrentIndex()

                            onActivated: index => {
                                if (index >= profilePickerViewRoot.autoLockPresetValues.length) {
                                    return;
                                }
                                const value = profilePickerViewRoot.autoLockPresetValues[index];
                                if (value !== ProfilePickerController.profileLockTimeoutMs) {
                                    ProfilePickerController.setProfileLockTimeoutMs(value);
                                }
                            }
                        }
                    }

                    Text {
                        visible: !ProfilePickerController.locked && ProfilePickerController.canLockProfile &&
                                 !ProfilePickerController.canEditProfileLockTimeout
                        Layout.fillWidth: true
                        text: qsTr("Only the master account can change auto-lock.")
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                    }
                }

                // PIN unlock mode
                ColumnLayout {
                    visible: profilePickerViewRoot.mode === "pin"
                    Accessible.ignored: !visible
                    Layout.fillWidth: true
                    spacing: Theme.spaceLg

                    AppTextField {
                        id: pinInput

                        Layout.fillWidth: true
                        label: qsTr("Profile PIN")
                        placeholderText: qsTr("Enter PIN")
                        isPassword: true
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
                        hasError: ProfilePickerController.errorMessage.length > 0
                        onSubmitted: ProfilePickerController.selectProfile(profilePickerViewRoot.pendingProfileId,
                                                                           pinInput.text)
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            Layout.fillWidth: true
                            variant: "secondary"
                            text: qsTr("Back")
                            onClicked: profilePickerViewRoot.resetToPick()
                        }

                        AppButton {
                            Layout.fillWidth: true
                            variant: "primary"
                            text: qsTr("Unlock Profile")
                            Accessible.defaultButton: true
                            onClicked: ProfilePickerController.selectProfile(profilePickerViewRoot.pendingProfileId,
                                                                             pinInput.text)
                        }
                    }
                }

                // Create profile mode
                ColumnLayout {
                    visible: profilePickerViewRoot.mode === "create"
                    Accessible.ignored: !visible
                    Layout.fillWidth: true
                    spacing: Theme.spaceMd

                    AppTextField {
                        id: createNameInput

                        Layout.fillWidth: true
                        label: qsTr("Profile Name")
                        placeholderText: qsTr("e.g. Kids, Guest, Living Room")
                    }

                    AppTextField {
                        id: createPinInput

                        Layout.fillWidth: true
                        label: qsTr("Profile PIN (optional)")
                        placeholderText: qsTr("Leave blank for no PIN")
                        isPassword: true
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
                    }

                    AppCheckBox {
                        id: createCanManageCheck

                        Layout.fillWidth: true
                        text: qsTr("Can manage add-ons")
                        checked: true
                    }

                    AppCheckBox {
                        id: createCloneAddonsCheck

                        Layout.fillWidth: true
                        text: qsTr("Start with a copy of my add-ons")
                        checked: true
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        Text {
                            text: qsTr("Avatar")
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Medium
                        }

                        GridLayout {
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignHCenter
                            columns: 6
                            columnSpacing: Theme.spaceSm
                            rowSpacing: Theme.spaceSm

                            Repeater {
                                model: ThemeHelper.avatarPresetCount

                                delegate: T.Button {
                                    id: createAvatarSwatch

                                    required property int index

                                    Layout.preferredWidth: 36
                                    Layout.preferredHeight: 36
                                    padding: 0
                                    checkable: true
                                    checked: index === profilePickerViewRoot.createAvatarIndex
                                    focusPolicy: Qt.StrongFocus
                                    Accessible.role: Accessible.RadioButton
                                    Accessible.checkable: true
                                    Accessible.checked: createAvatarSwatch.checked
                                    Accessible.name: qsTr("Avatar preset %1").arg(index + 1)
                                    onClicked: profilePickerViewRoot.createAvatarIndex = index

                                    background: Rectangle {
                                        id: createAvatarBackground

                                        radius: createAvatarSwatch.height / 2
                                        clip: true
                                        color: Theme.surface
                                        border.color: createAvatarSwatch.visualFocus ? Theme.focusRingColor : (
                                                                                           createAvatarSwatch.checked
                                                                                           ? Theme.textPrimary :
                                                                                             "transparent")
                                        border.width: createAvatarSwatch.visualFocus ? Theme.focusRingWidth :
                                                                                       Theme.borderWidth

                                        Image {
                                            objectName: "createAvatarPresetImage"
                                            anchors.fill: parent
                                            // Inset by the border so the opaque
                                            // image cannot cover the focus ring.
                                            anchors.margins: createAvatarBackground.border.width
                                            // Only load while the create form is shown: the
                                            // hidden form exists from startup, before the
                                            // session image provider is ready.
                                            source: profilePickerViewRoot.mode === "create"
                                                    ? ThemeHelper.profileAvatarSource("", createAvatarSwatch.index) : ""
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: true
                                            sourceSize.width: ThemeHelper.cappedLogicalSize(36, Screen.devicePixelRatio,
                                                                                            256)
                                            sourceSize.height: ThemeHelper.cappedLogicalSize(36, Screen.devicePixelRatio,
                                                                                             256)
                                        }
                                    }

                                    contentItem: Item {
                                        AppIcon {
                                            anchors.centerIn: parent
                                            visible: createAvatarSwatch.checked
                                            iconName: "checkmark"
                                            iconSize: Theme.iconMd
                                            tintColor: Theme.textOnAccent
                                        }
                                    }
                                }
                            }
                        }
                    }

                    AppTextField {
                        id: createGravatarEmailInput

                        Layout.fillWidth: true
                        label: qsTr("Gravatar email (optional)")
                        placeholderText: qsTr("Email linked to your Gravatar picture")
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            Layout.fillWidth: true
                            variant: "secondary"
                            text: qsTr("Back")
                            onClicked: {
                                profilePickerViewRoot.resetToPick();
                                ProfilePickerController.clearManagerMessage();
                            }
                        }

                        AppButton {
                            Layout.fillWidth: true
                            variant: "primary"
                            text: qsTr("Create Profile")
                            onClicked: profilePickerViewRoot.submitCreateProfile()
                        }
                    }
                }

                // Edit profile mode
                ColumnLayout {
                    visible: profilePickerViewRoot.mode === "edit"
                    Accessible.ignored: !visible
                    Layout.fillWidth: true
                    spacing: Theme.spaceMd

                    AppTextField {
                        id: editNameInput

                        Layout.fillWidth: true
                        label: qsTr("Profile Name")
                        placeholderText: qsTr("Profile name")
                    }

                    AppTextField {
                        id: editNewPinInput

                        Layout.fillWidth: true
                        label: qsTr("New PIN (optional)")
                        placeholderText: qsTr("Leave blank to keep existing PIN")
                        isPassword: true
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
                        enabled: !editRemovePinCheck.checked
                    }

                    AppCheckBox {
                        id: editRemovePinCheck

                        visible: profilePickerViewRoot.pendingProfileHasPin &&
                                 !profilePickerViewRoot.pendingProfileIsMaster
                        Layout.fillWidth: true
                        text: qsTr("Remove PIN")
                    }

                    AppCheckBox {
                        id: editCanManageCheck

                        Layout.fillWidth: true
                        text: qsTr("Can manage add-ons")
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        Text {
                            text: qsTr("Avatar")
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Medium
                        }

                        GridLayout {
                            Layout.fillWidth: true
                            Layout.alignment: Qt.AlignHCenter
                            columns: 6
                            columnSpacing: Theme.spaceSm
                            rowSpacing: Theme.spaceSm

                            Repeater {
                                model: ThemeHelper.avatarPresetCount

                                delegate: T.Button {
                                    id: editAvatarSwatch

                                    required property int index

                                    Layout.preferredWidth: 36
                                    Layout.preferredHeight: 36
                                    padding: 0
                                    checkable: true
                                    checked: index === profilePickerViewRoot.editAvatarIndex
                                    focusPolicy: Qt.StrongFocus
                                    Accessible.role: Accessible.RadioButton
                                    Accessible.checkable: true
                                    Accessible.checked: editAvatarSwatch.checked
                                    Accessible.name: qsTr("Avatar preset %1").arg(index + 1)
                                    onClicked: profilePickerViewRoot.editAvatarIndex = index

                                    background: Rectangle {
                                        id: editAvatarBackground

                                        radius: editAvatarSwatch.height / 2
                                        clip: true
                                        color: Theme.surface
                                        border.color: editAvatarSwatch.visualFocus ? Theme.focusRingColor : (
                                                                                         editAvatarSwatch.checked
                                                                                         ? Theme.textPrimary :
                                                                                           "transparent")
                                        border.width: editAvatarSwatch.visualFocus ? Theme.focusRingWidth :
                                                                                     Theme.borderWidth

                                        Image {
                                            objectName: "editAvatarPresetImage"
                                            anchors.fill: parent
                                            anchors.margins: editAvatarBackground.border.width
                                            // Only load while the edit form is shown (see create).
                                            source: profilePickerViewRoot.mode === "edit"
                                                    ? ThemeHelper.profileAvatarSource("", editAvatarSwatch.index) : ""
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: true
                                            sourceSize.width: ThemeHelper.cappedLogicalSize(36, Screen.devicePixelRatio,
                                                                                            256)
                                            sourceSize.height: ThemeHelper.cappedLogicalSize(36, Screen.devicePixelRatio,
                                                                                             256)
                                        }
                                    }

                                    contentItem: Item {
                                        AppIcon {
                                            anchors.centerIn: parent
                                            visible: editAvatarSwatch.checked
                                            iconName: "checkmark"
                                            iconSize: Theme.iconMd
                                            tintColor: Theme.textOnAccent
                                        }
                                    }
                                }
                            }
                        }
                    }

                    AppTextField {
                        id: editGravatarEmailInput

                        Layout.fillWidth: true
                        label: qsTr("Gravatar email (optional)")
                        placeholderText: profilePickerViewRoot.pendingProfileHasGravatar ? qsTr(
                                                                                               "Leave blank to keep current Gravatar picture") :
                                                                                           qsTr("Email linked to your Gravatar picture")
                        enabled: !editRemoveGravatarCheck.checked
                    }

                    AppCheckBox {
                        id: editRemoveGravatarCheck

                        visible: profilePickerViewRoot.pendingProfileHasGravatar
                        Layout.fillWidth: true
                        text: qsTr("Remove Gravatar picture")
                    }

                    ColumnLayout {
                        visible: ProfilePickerController.isMasterAccount &&
                                 !profilePickerViewRoot.pendingProfileIsMaster
                        Layout.fillWidth: true
                        spacing: Theme.spaceSm

                        Text {
                            text: qsTr("Profile Add-ons")
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Medium
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceSm

                            AppTextField {
                                id: editAddonUrlInput

                                Layout.fillWidth: true
                                placeholderText: qsTr("Manifest URL (https://.../manifest.json)")
                                onSubmitted: {
                                    if (editAddonUrlInput.text.length > 0 && !ProfilePickerController.loading) {
                                        ProfilePickerController.installAddonForProfile(
                                                    profilePickerViewRoot.pendingProfileId, editAddonUrlInput.text);
                                        if (ProfilePickerController.lastSubmittedOperationId !== 0) {
                                            editAddonUrlInput.clearInput();
                                        }
                                    }
                                }
                            }

                            AppButton {
                                variant: "secondary"
                                text: qsTr("Install")
                                enabled: editAddonUrlInput.text.length > 0 && !ProfilePickerController.loading
                                onClicked: {
                                    ProfilePickerController.installAddonForProfile(
                                                profilePickerViewRoot.pendingProfileId, editAddonUrlInput.text);
                                    if (ProfilePickerController.lastSubmittedOperationId !== 0) {
                                        editAddonUrlInput.clearInput();
                                    }
                                }
                            }
                        }

                        Text {
                            visible: ProfilePickerController.selectedProfileAddons.count === 0
                            text: qsTr("No add-ons installed on this profile")
                            color: Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                        }

                        Repeater {
                            model: ProfilePickerController.selectedProfileAddons

                            delegate: Rectangle {
                                id: profileAddonRow

                                required property string name
                                required property string version
                                required property string transportUrl

                                Layout.fillWidth: true
                                implicitHeight: addonRowLayout.implicitHeight + Theme.spaceSm * 2
                                radius: Theme.radiusMd
                                color: Theme.surface
                                border.color: Theme.border
                                border.width: Theme.borderWidth

                                RowLayout {
                                    id: addonRowLayout

                                    anchors.fill: parent
                                    anchors.margins: Theme.spaceSm
                                    spacing: Theme.spaceSm

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2

                                        Text {
                                            Layout.fillWidth: true
                                            text: profileAddonRow.name
                                            textFormat: Text.PlainText
                                            color: Theme.textPrimary
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontBody
                                            elide: Text.ElideRight
                                        }

                                        Text {
                                            visible: profileAddonRow.version.length > 0
                                            Layout.fillWidth: true
                                            text: qsTr("v%1").arg(profileAddonRow.version)
                                            color: Theme.textMuted
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontCaption
                                            elide: Text.ElideRight
                                        }
                                    }

                                    AppIconButton {
                                        iconName: "close"
                                        iconSize: Theme.iconSm
                                        buttonSize: Theme.touchTargetMin
                                        tooltipText: qsTr("Remove %1").arg(profileAddonRow.name)
                                        accessibleName: qsTr("Remove %1").arg(profileAddonRow.name)
                                        enabled: !ProfilePickerController.loading
                                        onClicked: ProfilePickerController.uninstallAddonForProfile(
                                                       profilePickerViewRoot.pendingProfileId,
                                                       profileAddonRow.transportUrl)
                                    }
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            Layout.fillWidth: true
                            variant: "secondary"
                            text: qsTr("Back")
                            onClicked: {
                                profilePickerViewRoot.resetToPick();
                                ProfilePickerController.clearManagerMessage();
                            }
                        }

                        AppButton {
                            id: deleteProfileButton

                            visible: !profilePickerViewRoot.pendingProfileIsMaster
                                     && profilePickerViewRoot.pendingProfileId
                                     !== ProfilePickerController.selectedProfileId
                            Layout.fillWidth: true
                            variant: "danger"
                            text: profilePickerViewRoot.deleteConfirmArmed ? qsTr("Confirm delete") : qsTr("Delete")
                            accessibleName: profilePickerViewRoot.deleteConfirmArmed ? qsTr("Confirm delete %1?").arg(
                                                                                           profilePickerViewRoot.pendingProfileName) :
                                                                                       ""
                            onClicked: profilePickerViewRoot.handleDeleteProfileActivation()
                        }

                        AppButton {
                            Layout.fillWidth: true
                            variant: "primary"
                            text: qsTr("Save")
                            onClicked: profilePickerViewRoot.submitUpdateProfile()
                        }
                    }
                }

                // Import account mode
                ColumnLayout {
                    visible: profilePickerViewRoot.mode === "import"
                    Accessible.ignored: !visible
                    Layout.fillWidth: true
                    spacing: Theme.spaceMd

                    AppTextField {
                        id: importEmailInput

                        Layout.fillWidth: true
                        label: qsTr("Source Account Email")
                        placeholderText: qsTr("email@example.com")
                    }

                    AppTextField {
                        id: importPasswordInput

                        Layout.fillWidth: true
                        label: qsTr("Source Account Password")
                        placeholderText: qsTr("Enter password")
                        isPassword: true
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
                    }

                    AppCheckBox {
                        id: importIntoNewProfileCheck

                        Layout.fillWidth: true
                        text: qsTr("Create a new profile")
                        checked: true
                    }

                    ColumnLayout {
                        visible: !importIntoNewProfileCheck.checked
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        Text {
                            text: qsTr("Target Profile")
                            color: Theme.textSecondary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontCaption
                            font.weight: Font.Medium
                        }

                        Flow {
                            Layout.fillWidth: true
                            spacing: Theme.spaceSm

                            Repeater {
                                model: ProfilePickerController.profiles

                                delegate: AppButton {
                                    id: importTargetChip

                                    required property string profileId
                                    required property string name

                                    variant: profilePickerViewRoot.importTargetProfileId === profileId ? "primary" :
                                                                                                         "secondary"
                                    text: importTargetChip.name
                                    onClicked: profilePickerViewRoot.importTargetProfileId = importTargetChip.profileId
                                }
                            }
                        }
                    }

                    ColumnLayout {
                        visible: importIntoNewProfileCheck.checked
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppTextField {
                            id: importNewNameInput

                            Layout.fillWidth: true
                            label: qsTr("New Profile Name")
                            placeholderText: qsTr("e.g. Kids, Guest, Living Room")
                        }

                        AppTextField {
                            id: importNewPinInput

                            Layout.fillWidth: true
                            label: qsTr("Profile PIN (optional)")
                            placeholderText: qsTr("Leave blank for no PIN")
                            isPassword: true
                            inputMethodHints: Qt.ImhSensitiveData | Qt.ImhHiddenText | Qt.ImhNoPredictiveText
                        }

                        AppCheckBox {
                            id: importCanManageCheck

                            Layout.fillWidth: true
                            text: qsTr("Can manage add-ons")
                            checked: true
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceXs

                            Text {
                                text: qsTr("Avatar")
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                font.weight: Font.Medium
                            }

                            GridLayout {
                                Layout.fillWidth: true
                                Layout.alignment: Qt.AlignHCenter
                                columns: 6
                                columnSpacing: Theme.spaceSm
                                rowSpacing: Theme.spaceSm

                                Repeater {
                                    model: ThemeHelper.avatarPresetCount

                                    delegate: T.Button {
                                        id: importAvatarSwatch

                                        required property int index

                                        Layout.preferredWidth: 36
                                        Layout.preferredHeight: 36
                                        padding: 0
                                        checkable: true
                                        checked: index === profilePickerViewRoot.importAvatarIndex
                                        focusPolicy: Qt.StrongFocus
                                        Accessible.role: Accessible.RadioButton
                                        Accessible.checkable: true
                                        Accessible.checked: importAvatarSwatch.checked
                                        Accessible.name: qsTr("Avatar preset %1").arg(index + 1)
                                        onClicked: profilePickerViewRoot.importAvatarIndex = index

                                        background: Rectangle {
                                            id: importAvatarBackground

                                            radius: importAvatarSwatch.height / 2
                                            clip: true
                                            color: Theme.surface
                                            border.color: importAvatarSwatch.visualFocus ? Theme.focusRingColor : (
                                                                                               importAvatarSwatch.checked
                                                                                               ? Theme.textPrimary :
                                                                                                 "transparent")
                                            border.width: importAvatarSwatch.visualFocus ? Theme.focusRingWidth :
                                                                                           Theme.borderWidth

                                            Image {
                                                anchors.fill: parent
                                                anchors.margins: importAvatarBackground.border.width
                                                source: profilePickerViewRoot.mode === "import"
                                                        && importIntoNewProfileCheck.checked
                                                        ? ThemeHelper.profileAvatarSource("", importAvatarSwatch.index) :
                                                          ""
                                                fillMode: Image.PreserveAspectCrop
                                                asynchronous: true
                                                cache: true
                                                sourceSize.width: ThemeHelper.cappedLogicalSize(36,
                                                                                                Screen.devicePixelRatio,
                                                                                                256)
                                                sourceSize.height: ThemeHelper.cappedLogicalSize(36,
                                                                                                 Screen.devicePixelRatio,
                                                                                                 256)
                                            }
                                        }

                                        contentItem: Item {
                                            AppIcon {
                                                anchors.centerIn: parent
                                                visible: importAvatarSwatch.checked
                                                iconName: "checkmark"
                                                iconSize: Theme.iconMd
                                                tintColor: Theme.textOnAccent
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceMd

                        AppButton {
                            Layout.fillWidth: true
                            variant: "secondary"
                            text: qsTr("Back")
                            onClicked: {
                                profilePickerViewRoot.resetToPick();
                                ProfilePickerController.clearManagerMessage();
                            }
                        }

                        AppButton {
                            Layout.fillWidth: true
                            variant: "primary"
                            text: qsTr("Import")
                            enabled: importEmailInput.text.length > 0 && importPasswordInput.text.length > 0 && (
                                         importIntoNewProfileCheck.checked ? importNewNameInput.text.length > 0 :
                                                                             profilePickerViewRoot.importTargetProfileId.length
                                                                             > 0) && !ProfilePickerController.loading
                            onClicked: profilePickerViewRoot.submitImportAccount()
                        }
                    }
                }
            }
        }
    }
}
