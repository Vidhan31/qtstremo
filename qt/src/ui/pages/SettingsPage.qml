pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: settingsPageRoot

    property int activeSection: 0
    property bool showAdvancedTorrent: false
    property bool confirmClearSearchHistory: false
    property int lastAnnouncedInterfaceScale: SettingsController.interfaceScale
    readonly property bool compactLayout: width < Math.round(840 * Theme.uiScale)
    readonly property Item pageHeading: settingsSectionHeader.headingItem

    // Settings section title + subtitle. The heading is the page's initial
    // focus target (see onActiveSectionChanged), so it carries an underline
    // while focused instead of landing invisibly.
    component SectionHeader: ColumnLayout {
        id: sectionHeaderRoot

        property string title: ""
        property string subtitle: ""
        property alias headingItem: headingText

        spacing: Theme.spaceXxs

        Text {
            id: headingText

            focus: true
            Accessible.role: Accessible.Heading
            text: sectionHeaderRoot.title
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH1
            font.weight: Font.Medium
        }

        Text {
            Layout.fillWidth: true
            text: sectionHeaderRoot.subtitle
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            lineHeight: Theme.lineHeightBody
            wrapMode: Text.WordWrap
        }
    }

    onVisibleChanged: {
        if (visible && BridgeClient.sessionReady && !SettingsController.boardCatalogsLoaded) {
            SettingsController.loadBoardCatalogs(false);
        }
    }

    onActiveSectionChanged: {
        settingsFlickable.contentY = 0;
        A11y.say(settingsPageRoot, sectionTitle(activeSection), false);
        if (activeSection === 2) {
            catalogsSectionHeader.headingItem.forceActiveFocus();
        } else if (settingsSectionHeader.headingItem !== null) {
            settingsSectionHeader.headingItem.forceActiveFocus();
        }
    }

    Connections {
        target: SettingsController

        function onSettingsChanged(): void {
            if (SettingsController.interfaceScale !== settingsPageRoot.lastAnnouncedInterfaceScale) {
                settingsPageRoot.lastAnnouncedInterfaceScale = SettingsController.interfaceScale;
                A11y.say(settingsPageRoot, qsTr("Interface scale %1 percent").arg(SettingsController.interfaceScale),
                         false);
            }
        }
    }

    function sectionTitle(index: int): string {
        switch (index) {
        case 0:
            return qsTr("General");
        case 1:
            return qsTr("Player & Integrations");
        case 2:
            return qsTr("Catalogs & Streams");
        case 3:
            return qsTr("Streaming");
        case 4:
            return qsTr("Shortcuts");
        case 5:
            return qsTr("About");
        default:
            return "";
        }
    }

    function sectionSubtitle(index: int): string {
        switch (index) {
        case 0:
            return qsTr("Language preferences, spoiler protection, and input devices.");
        case 1:
            return qsTr("Playback behavior, connected services, and account data.");
        case 2:
            return qsTr("Reorder, rename, or hide catalogs across Board, Search, and Streams.");
        case 3:
            return qsTr("Streaming server endpoints, cache limits, and torrent options.");
        case 4:
            return qsTr("Keyboard shortcuts for desktop navigation and window controls.");
        case 5:
            return qsTr("Application version details, support links, and legal information.");
        default:
            return "";
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Wide-screen left navigation sidebar
        Item {
            visible: !settingsPageRoot.compactLayout
            Layout.preferredWidth: Math.round(284 * Theme.uiScale)
            Layout.fillHeight: true

            ColumnLayout {
                anchors.fill: parent
                anchors.topMargin: Theme.space2xl
                anchors.bottomMargin: Theme.spaceXl
                anchors.leftMargin: Theme.spaceXl
                anchors.rightMargin: Theme.spaceXl
                spacing: Theme.space2xl

                // Account summary header (borderless, matching official layout)
                Item {
                    Layout.fillWidth: true
                    visible: AuthController.authenticated || AuthController.guest
                    implicitHeight: profileRow.implicitHeight + Theme.spaceXs * 2

                    RowLayout {
                        id: profileRow

                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceMd

                        AppAvatar {
                            avatarSource: AuthController.avatarSource
                            avatarLetter: AuthController.avatarLetter
                            guest: AuthController.guest
                            avatarSize: 36
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2

                            Text {
                                Layout.fillWidth: true
                                text: AuthController.guest ? qsTr("Guest") : (AuthController.email.length > 0
                                                                              ? AuthController.email : qsTr("Account"))
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontBody
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                            }

                            Text {
                                Layout.fillWidth: true
                                text: AuthController.guest ? qsTr("Local profile") : qsTr("Signed in")
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                elide: Text.ElideRight
                            }
                        }

                        AppIcon {
                            iconName: "chevron-forward"
                            iconSize: Theme.iconSm
                            tintColor: Theme.textMuted
                            Layout.alignment: Qt.AlignVCenter
                        }
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs
                    Accessible.role: Accessible.PageTabList

                    AppEyebrow {
                        Layout.leftMargin: Theme.spaceLg
                        Layout.bottomMargin: Theme.spaceXs
                        text: qsTr("PREFERENCES")
                    }

                    SidebarNavButton {
                        id: navGeneralButton
                        sectionIndex: 0
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.down: navPlayerButton
                        iconName: "settings-outline"
                        text: qsTr("General")
                    }

                    SidebarNavButton {
                        id: navPlayerButton
                        sectionIndex: 1
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navGeneralButton
                        KeyNavigation.down: navCatalogsButton
                        iconName: "play"
                        text: qsTr("Player & Integrations")
                    }

                    SidebarNavButton {
                        id: navCatalogsButton
                        sectionIndex: 2
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navPlayerButton
                        KeyNavigation.down: navStreamingButton
                        iconName: "filters"
                        text: qsTr("Catalogs & Streams")
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs
                    Accessible.role: Accessible.PageTabList

                    AppEyebrow {
                        Layout.leftMargin: Theme.spaceLg
                        Layout.bottomMargin: Theme.spaceXs
                        text: qsTr("THIS DEVICE")
                    }

                    SidebarNavButton {
                        id: navStreamingButton
                        sectionIndex: 3
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navCatalogsButton
                        KeyNavigation.down: navShortcutsButton
                        iconName: "download"
                        text: qsTr("Streaming")
                    }

                    SidebarNavButton {
                        id: navShortcutsButton
                        sectionIndex: 4
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navStreamingButton
                        KeyNavigation.down: navAboutButton
                        iconName: "settings"
                        text: qsTr("Shortcuts")
                    }

                    SidebarNavButton {
                        id: navAboutButton
                        sectionIndex: 5
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navShortcutsButton
                        iconName: "notifications-outline"
                        text: qsTr("About")
                    }
                }

                Item {
                    Layout.fillHeight: true
                }
            }
        }

        // Main content column (compact header + active section)
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            // Compact-screen top section strip
            Rectangle {
                visible: settingsPageRoot.compactLayout
                Layout.fillWidth: true
                implicitHeight: compactTabRow.implicitHeight + Theme.spaceMd * 2
                color: Theme.backgroundElevated

                Flickable {
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    contentWidth: compactTabRow.implicitWidth
                    contentHeight: compactTabRow.implicitHeight
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    RowLayout {
                        id: compactTabRow

                        Accessible.role: Accessible.PageTabList
                        spacing: Theme.spaceSm

                        AppChip {
                            id: compactGeneralChip
                            text: qsTr("General")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 0
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 0
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.right: compactPlayerChip
                            onClicked: settingsPageRoot.activeSection = 0
                        }

                        AppChip {
                            id: compactPlayerChip
                            text: qsTr("Player & Integrations")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 1
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 1
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactGeneralChip
                            KeyNavigation.right: compactCatalogsChip
                            onClicked: settingsPageRoot.activeSection = 1
                        }

                        AppChip {
                            id: compactCatalogsChip
                            text: qsTr("Catalogs & Streams")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 2
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 2
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactPlayerChip
                            KeyNavigation.right: compactStreamingChip
                            onClicked: settingsPageRoot.activeSection = 2
                        }

                        AppChip {
                            id: compactStreamingChip
                            text: qsTr("Streaming")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 3
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 3
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactCatalogsChip
                            KeyNavigation.right: compactShortcutsChip
                            onClicked: settingsPageRoot.activeSection = 3
                        }

                        AppChip {
                            id: compactShortcutsChip
                            text: qsTr("Shortcuts")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 4
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 4
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactStreamingChip
                            KeyNavigation.right: compactAboutChip
                            onClicked: settingsPageRoot.activeSection = 4
                        }

                        AppChip {
                            id: compactAboutChip
                            text: qsTr("About")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 5
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 5
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactShortcutsChip
                            onClicked: settingsPageRoot.activeSection = 5
                        }
                    }
                }

                Rectangle {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: 1
                    color: Theme.borderSubtle
                }
            }

            // Full-height Catalogs & Streams pane (manages its own ListView scrolling)
            ColumnLayout {
                visible: settingsPageRoot.activeSection === 2
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.margins: Theme.space2xl
                spacing: Theme.spaceXl

                SectionHeader {
                    id: catalogsSectionHeader

                    Layout.fillWidth: true
                    Layout.maximumWidth: Math.round(700 * Theme.uiScale)
                    title: settingsPageRoot.sectionTitle(2)
                    subtitle: settingsPageRoot.sectionSubtitle(2)
                }

                CatalogCustomizationPane {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.maximumWidth: Math.round(700 * Theme.uiScale)
                }
            }

            // Scrollable settings sections (General, Player & Integrations, Streaming)
            Flickable {
                id: settingsFlickable

                objectName: "settingsFlickable"

                visible: settingsPageRoot.activeSection !== 2
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: width
                contentHeight: contentWrapper.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                T.ScrollBar.vertical: AppScrollBar {}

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

                function onWindowActiveFocusChanged(): void {
                    var current = Window.window.activeFocusItem;
                    while (current !== null) {
                        if (current === contentWrapper) {
                            ensureVisible(Window.window.activeFocusItem);
                            break;
                        }
                        current = current.parent;
                    }
                }

                Connections {
                    target: settingsFlickable.Window.window
                    function onActiveFocusItemChanged(): void {
                        settingsFlickable.onWindowActiveFocusChanged();
                    }
                }

                Item {
                    id: contentWrapper

                    width: settingsFlickable.width
                    implicitHeight: settingsColumn.implicitHeight + Theme.space2xl * 2

                    ColumnLayout {
                        id: settingsColumn

                        anchors.top: parent.top
                        anchors.left: parent.left
                        anchors.topMargin: Theme.space2xl
                        anchors.leftMargin: Theme.space2xl
                        anchors.bottomMargin: Theme.space2xl
                        width: Math.max(200, Math.min(parent.width - Theme.space2xl * 2, Math.round(700
                                                                                                    * Theme.uiScale)))

                        spacing: Theme.space2xl

                        // Section header
                        SectionHeader {
                            id: settingsSectionHeader

                            Layout.fillWidth: true
                            title: settingsPageRoot.sectionTitle(settingsPageRoot.activeSection)
                            subtitle: settingsPageRoot.sectionSubtitle(settingsPageRoot.activeSection)
                        }

                        // ==========================================
                        // Section 0: General
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 0
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Language")

                                SettingsRow {
                                    title: qsTr("Interface language")
                                    description: qsTr("Translations are not yet available in this build.")

                                    AppComboBox {
                                        // No QTranslator/.qm catalogs ship with the Qt
                                        // frontend yet, so selecting a language cannot
                                        // retranslate the UI. Keep the picker visible but
                                        // disabled until translations are wired up.
                                        enabled: false
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.interfaceLanguage))
                                        objectName: "settingsInterfaceLanguageCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.interfaceLanguageOptions.length) {
                                                SettingsController.changeInterfaceLanguage(
                                                            SettingsController.interfaceLanguageOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Subtitles language")
                                    description: qsTr("Default preferred language for subtitles.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.subtitlesLanguage))
                                        objectName: "settingsSubtitlesLanguageCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.interfaceLanguageOptions.length) {
                                                SettingsController.changeSubtitlesLanguage(
                                                            SettingsController.interfaceLanguageOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Audio language")
                                    description: qsTr("Default preferred audio track language.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.audioLanguage))
                                        objectName: "settingsAudioLanguageCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.interfaceLanguageOptions.length) {
                                                SettingsController.changeAudioLanguage(
                                                            SettingsController.interfaceLanguageOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Interface zoom")
                                    description: qsTr("Scale interface typography and spacing (Ctrl + / - / 0).")
                                    showDivider: false

                                    Rectangle {
                                        radius: Theme.radiusPill
                                        color: Theme.settingsControlBackground
                                        implicitWidth: zoomRow.implicitWidth + 8
                                        implicitHeight: zoomRow.implicitHeight + 6

                                        RowLayout {
                                            id: zoomRow

                                            anchors.centerIn: parent
                                            spacing: 2

                                            Repeater {
                                                model: SettingsController.interfaceScaleOptions

                                                delegate: T.Button {
                                                    id: zoomChip

                                                    required property int modelData
                                                    readonly property bool isSelected:
                                                        SettingsController.interfaceScale === modelData

                                                    implicitWidth: Math.max(40, implicitContentWidth + Theme.spaceMd
                                                                            * 2)
                                                    implicitHeight: Math.max(30, Math.round(30 * Theme.uiScale))
                                                    focusPolicy: Qt.StrongFocus
                                                    text: qsTr("%1%").arg(modelData)
                                                    Accessible.role: Accessible.RadioButton
                                                    Accessible.name: text
                                                    Accessible.checkable: true
                                                    Accessible.checked: isSelected
                                                    onClicked: SettingsController.changeInterfaceScale(modelData)

                                                    background: Rectangle {
                                                        radius: Theme.radiusPill
                                                        color: zoomChip.isSelected ? (zoomChip.hovered
                                                                                      ? Theme.accentFillHover :
                                                                                        Theme.accent) : (
                                                                                         zoomChip.hovered
                                                                                         ? Theme.overlayHover :
                                                                                           "transparent")
                                                        border.color: zoomChip.visualFocus ? Theme.focusRingColor :
                                                                                             "transparent"
                                                        border.width: zoomChip.visualFocus ? Theme.focusRingWidth : 0
                                                    }

                                                    contentItem: Text {
                                                        text: zoomChip.text
                                                        color: zoomChip.isSelected ? Theme.textOnAccent :
                                                                                     Theme.textSecondary
                                                        font.family: Theme.fontFamily
                                                        font.pixelSize: Theme.fontCaption
                                                        font.weight: zoomChip.isSelected ? Font.DemiBold : Font.Medium
                                                        horizontalAlignment: Text.AlignHCenter
                                                        verticalAlignment: Text.AlignVCenter
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Behavior & input")

                                SettingsRow {
                                    title: qsTr("Hide spoilers")
                                    description: qsTr("Blur unwatched episode thumbnails and descriptions.")

                                    AppSwitch {
                                        objectName: "settingsSwitchHideSpoilers"
                                        checked: SettingsController.hideSpoilers
                                        onToggled: SettingsController.setHideSpoilers(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Gamepad support")
                                    description: qsTr("Enable controller navigation across the interface.")

                                    AppSwitch {
                                        objectName: "settingsSwitchGamepadSupport"
                                        checked: SettingsController.gamepadSupport
                                        onToggled: SettingsController.setGamepadSupport(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Play in background")
                                    description: qsTr("Keep audio playback active when the app is in the background.")

                                    AppSwitch {
                                        objectName: "settingsSwitchPlayInBackground"
                                        checked: SettingsController.playInBackground
                                        onToggled: SettingsController.setPlayInBackground(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Pause on minimize")
                                    description: qsTr("Automatically pause playback when the window is minimized.")

                                    AppSwitch {
                                        objectName: "settingsSwitchPauseOnMinimize"
                                        checked: SettingsController.pauseOnMinimize
                                        onToggled: SettingsController.setPauseOnMinimize(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Escape key exits full screen")
                                    description: qsTr("Pressing Escape while in full screen returns to windowed mode.")

                                    AppSwitch {
                                        objectName: "settingsSwitchEscExitFullscreen"
                                        checked: SettingsController.escExitFullscreen
                                        onToggled: SettingsController.setEscExitFullscreen(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Custom title bar")
                                    description: qsTr(
                                                     "Use the integrated frameless window title bar instead of the system frame.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchCustomTitlebar"
                                        checked: SettingsController.customTitlebar
                                        onToggled: SettingsController.setCustomTitlebar(checked)
                                    }
                                }

                                // No "Quit on close" switch yet: closing the
                                // window always quits (there is no tray to
                                // recover a hidden window from), so offering
                                // the preference would be misleading.
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Board spotlight")

                                SettingsRow {
                                    title: qsTr("Enable Board spotlight")
                                    description: qsTr("Show featured spotlight hero on the home board.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBoardSpotlightEnabled"
                                        checked: SettingsController.boardSpotlightEnabled
                                        onToggled: SettingsController.setBoardSpotlightEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Show spotlight catalog rows")
                                    description: qsTr(
                                                     "Keep catalogs featured in the spotlight visible as rows on the board.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBoardSpotlightShowCatalogRows"
                                        checked: SettingsController.boardSpotlightShowCatalogRows
                                        onToggled: SettingsController.setBoardSpotlightShowCatalogRows(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Spotlight catalogs")
                                    description: SettingsController.boardSpotlightCatalogsSummary
                                    showDivider: false

                                    AppButton {
                                        objectName: "settingsButtonResetSpotlightCatalogs"
                                        variant: "ghost"
                                        buttonRadius: Theme.radiusPill
                                        visible: SettingsController.boardSpotlightHasCustomCatalogs
                                        text: qsTr("Reset")
                                        onClicked: SettingsController.resetBoardSpotlightCatalogs()
                                    }

                                    AppButton {
                                        objectName: "settingsButtonChooseSpotlightCatalogs"
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Choose catalogs")
                                        onClicked: spotlightCatalogsDialog.open()
                                    }
                                }
                            }
                        }

                        // ==========================================
                        // Section 1: Player & Integrations
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 1
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Playback")

                                SettingsRow {
                                    title: qsTr("Hardware acceleration")
                                    description: qsTr("Use GPU decoding when available for smoother playback.")

                                    AppSwitch {
                                        objectName: "settingsSwitchHardwareAcceleration"
                                        checked: SettingsController.hardwareAcceleration
                                        onToggled: SettingsController.setHardwareAcceleration(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Binge watching")
                                    description: qsTr("Automatically play the next episode when the current one ends.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchBingeWatching"
                                        checked: SettingsController.bingeWatching
                                        onToggled: SettingsController.setBingeWatching(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Video engine & diagnostics")

                                SettingsRow {
                                    title: qsTr("Video renderer")
                                    description: qsTr(
                                                     "Default gpu-next handles HDR10, HDR10+, and Dolby Vision. Legacy gpu breaks Dolby Vision Profile 5.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.videoRendererOptions
                                        currentIndex: Math.max(0, SettingsController.videoRendererOptions.indexOf(
                                                                   SettingsController.videoRenderer))
                                        objectName: "settingsVideoRendererCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.videoRendererOptions.length) {
                                                SettingsController.changeVideoRenderer(
                                                            SettingsController.videoRendererOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Hardware decoder")
                                    description: qsTr(
                                                     "Auto selects zero-copy vaapi/nvdec with copy fallback. Disabled automatically on software OpenGL renderers.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.hwdecOverrideOptions
                                        currentIndex: Math.max(0, SettingsController.hwdecOverrideOptions.indexOf(
                                                                   SettingsController.hwdecOverride))
                                        objectName: "settingsHwdecOverrideCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.hwdecOverrideOptions.length) {
                                                SettingsController.changeHwdecOverride(
                                                            SettingsController.hwdecOverrideOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Display-resampled sync")
                                    description: qsTr(
                                                     "Off (audio sync) is recommended for 120Hz+, VRR, battery, and HDMI passthrough. Enable to lock frames to monitor refresh rate.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDisplayResampleSync"
                                        checked: SettingsController.displayResampleSync
                                        onToggled: SettingsController.setDisplayResampleSync(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Motion interpolation")
                                    description: qsTr(
                                                     "Smooths frame-rate mismatch with temporal oversampling. Requires display-resampled sync.")

                                    AppSwitch {
                                        objectName: "settingsSwitchMotionInterpolation"
                                        enabled: SettingsController.displayResampleSync
                                        checked: SettingsController.motionInterpolation
                                        onToggled: SettingsController.setMotionInterpolation(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Dolby Vision Profile 7 fallback")
                                    description: qsTr(
                                                     "Discard the Profile 7 enhancement layer and play the base layer cleanly for problematic remuxes.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDvP7ElFallback"
                                        checked: SettingsController.dvP7ElFallback
                                        onToggled: SettingsController.setDvP7ElFallback(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Battery-friendly scaling")
                                    description: qsTr(
                                                     "Use lighter bilinear scaling to reduce GPU power without disabling dithering or HDR/Dolby Vision tone-mapping.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBatteryScalingProfile"
                                        checked: SettingsController.batteryScalingProfile
                                        onToggled: SettingsController.setBatteryScalingProfile(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Player & GPU diagnostics")
                                    description: MpvPlayerController.diagnosticsExportStatus.length > 0
                                                 ? MpvPlayerController.diagnosticsExportStatus : qsTr(
                                                       "Copy or save a redacted renderer, GPU, hwdec, and sync report.")
                                    showDivider: false

                                    RowLayout {
                                        spacing: Theme.spaceSm

                                        AppButton {
                                            objectName: "settingsCopyPlayerDiagnosticsButton"
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Copy")
                                            onClicked: MpvPlayerController.copyDiagnostics()
                                        }

                                        AppButton {
                                            objectName: "settingsExportPlayerDiagnosticsButton"
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Export report")
                                            onClicked: MpvPlayerController.exportDiagnostics()
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Integrations")

                                SettingsRow {
                                    title: qsTr("Discord rich presence")
                                    description: qsTr("Show what you are watching on your Discord profile.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDiscordRpcEnabled"
                                        checked: SettingsController.discordRpcEnabled
                                        onToggled: SettingsController.setDiscordRpcEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Trakt")
                                    description: SettingsController.traktAuthenticated ? qsTr(
                                                                                             "Connected — watch history and progress sync with Trakt.") :
                                                                                         qsTr("Connect your Trakt account to scrobble and sync history.")

                                    RowLayout {
                                        spacing: Theme.spaceMd

                                        RowLayout {
                                            spacing: Theme.spaceXs

                                            Rectangle {
                                                implicitWidth: 8
                                                implicitHeight: 8
                                                radius: 4
                                                color: SettingsController.traktAuthenticated ? Theme.success :
                                                                                               Theme.textMuted
                                            }

                                            Text {
                                                text: SettingsController.traktAuthenticated ? qsTr("Connected") : qsTr(
                                                                                                  "Disconnected")
                                                color: SettingsController.traktAuthenticated ? Theme.success :
                                                                                               Theme.textMuted
                                                font.family: Theme.fontFamily
                                                font.pixelSize: Theme.fontCaption
                                                font.weight: Font.Medium
                                            }
                                        }

                                        AppButton {
                                            variant: SettingsController.traktAuthenticated ? "secondary" : "primary"
                                            buttonRadius: Theme.radiusPill
                                            text: SettingsController.traktAuthenticated ? qsTr("Disconnect Trakt") :
                                                                                          qsTr("Connect Trakt")
                                            trailingIconName: SettingsController.traktAuthenticated ? "" :
                                                                                                      "external-link"
                                            iconSize: Theme.iconSm
                                            onClicked: SettingsController.toggleTrakt()
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Calendar")
                                    description: AuthController.authenticated && !AuthController.guest ? qsTr(
                                                                                                             "Add new episodes from your library to your calendar app.") :
                                                                                                         qsTr("Log in to subscribe.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Subscribe")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        enabled: AuthController.authenticated && !AuthController.guest
                                                 && SettingsController.userId.length > 0
                                        onClicked: SettingsController.subscribeCalendar()
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("TheIntroDB (TIDB) API key")
                                    description: SettingsController.tidbHasApiKey ? qsTr(
                                                                                        "API key saved in system keychain. Enter a new key to replace or clear.") :
                                                                                    qsTr("Optional API key for community intro, recap, and credits markers.")

                                    RowLayout {
                                        spacing: Theme.spaceSm

                                        AppTextField {
                                            id: tidbApiKeyField

                                            Layout.preferredWidth: Math.round(240 * Theme.uiScale)
                                            accessibleName: qsTr("TheIntroDB (TIDB) API key")
                                            isPassword: true
                                            placeholderText: SettingsController.tidbHasApiKey ? "••••••••••••" : qsTr(
                                                                                                    "Enter TIDB API key")
                                            onSubmitted: {
                                                SettingsController.changeTidbApiKey(text);
                                                A11y.say(settingsPageRoot, qsTr("TIDB API key saved"), false);
                                            }
                                        }

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Save")
                                            accessibleName: qsTr("Save TIDB API key")
                                            onClicked: {
                                                SettingsController.changeTidbApiKey(tidbApiKeyField.text);
                                                A11y.say(settingsPageRoot, qsTr("TIDB API key saved"), false);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("TIDB: Intro markers")
                                    description: qsTr("Show skip button for episode intros when available.")

                                    AppSwitch {
                                        objectName: "settingsSwitchTidbShowIntro"
                                        checked: SettingsController.tidbShowIntro
                                        onToggled: SettingsController.setTidbShowIntro(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("TIDB: Recap markers")
                                    description: qsTr("Show skip button for episode recaps when available.")

                                    AppSwitch {
                                        objectName: "settingsSwitchTidbShowRecap"
                                        checked: SettingsController.tidbShowRecap
                                        onToggled: SettingsController.setTidbShowRecap(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("TIDB: Credits markers")
                                    description: qsTr("Show skip button for end credits when available.")

                                    AppSwitch {
                                        objectName: "settingsSwitchTidbShowCredits"
                                        checked: SettingsController.tidbShowCredits
                                        onToggled: SettingsController.setTidbShowCredits(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("TIDB: Preview markers")
                                    description: qsTr("Show skip button for next-episode previews when available.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchTidbShowPreview"
                                        checked: SettingsController.tidbShowPreview
                                        onToggled: SettingsController.setTidbShowPreview(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Data & privacy")

                                SettingsRow {
                                    title: qsTr("Search history")
                                    description: qsTr("Remove saved search queries from this profile.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: settingsPageRoot.confirmClearSearchHistory ? qsTr(
                                                                                               "Click again to clear search history") :
                                                                                           qsTr("Clear search history")
                                        accessibleName: settingsPageRoot.confirmClearSearchHistory ? qsTr(
                                                                                                         "Confirm clear search history") :
                                                                                                     qsTr("Clear search history")
                                        onClicked: {
                                            if (!settingsPageRoot.confirmClearSearchHistory) {
                                                settingsPageRoot.confirmClearSearchHistory = true;
                                                clearSearchConfirmTimer.restart();
                                                A11y.say(settingsPageRoot, qsTr(
                                                             "Search history will be permanently deleted. Activate again to confirm."),
                                                         false);
                                            } else {
                                                settingsPageRoot.confirmClearSearchHistory = false;
                                                clearSearchConfirmTimer.stop();
                                                SettingsController.clearSearchHistory();
                                                A11y.say(settingsPageRoot, qsTr("Search history cleared"), false);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Export data")
                                    description: qsTr("Request an export of your account data.")
                                    showDivider: AuthController.dataExportMessage.length > 0
                                                 || AuthController.authenticated || AuthController.guest

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Export data")
                                        onClicked: SettingsController.exportData()
                                    }
                                }

                                SettingsRow {
                                    visible: AuthController.authenticated || AuthController.guest
                                    title: AuthController.guest ? qsTr("Sign in") : qsTr("Sign out")
                                    description: AuthController.guest ? qsTr(
                                                                            "Leave guest mode and sign in with a Stremio account.") :
                                                                        qsTr("Sign out of your Stremio account on this device.")
                                    showDivider: (AuthController.authenticated && !AuthController.guest)
                                                 || AuthController.dataExportMessage.length > 0

                                    AppButton {
                                        variant: AuthController.guest ? "primary" : "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: AuthController.guest ? qsTr("Sign in") : qsTr("Sign out")
                                        onClicked: AuthController.logout()
                                    }
                                }

                                SettingsRow {
                                    visible: AuthController.authenticated && !AuthController.guest
                                             && AuthController.email.length > 0
                                    title: qsTr("Change password")
                                    description: qsTr("Open the Stremio password reset page for your account.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Change password")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        onClicked: SettingsController.openChangePassword(AuthController.email)
                                    }
                                }

                                SettingsRow {
                                    visible: AuthController.authenticated && !AuthController.guest
                                    title: qsTr("Delete account")
                                    description: qsTr("Permanently delete your Stremio account and synced data.")
                                    showDivider: AuthController.dataExportMessage.length > 0

                                    AppButton {
                                        variant: "danger"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Delete account")
                                        onClicked: deleteAccountDialog.open()
                                    }
                                }

                                RowLayout {
                                    Layout.fillWidth: true
                                    Layout.margins: Theme.spaceLg
                                    visible: AuthController.dataExportMessage.length > 0
                                    spacing: Theme.spaceSm

                                    AppIcon {
                                        iconName: "notifications"
                                        iconSize: Theme.iconMd
                                        tintColor: Theme.info
                                        Layout.alignment: Qt.AlignVCenter
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        text: AuthController.dataExportMessage
                                        color: Theme.textSecondary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        wrapMode: Text.WordWrap
                                    }
                                }
                            }
                        }

                        // ==========================================
                        // Section 3: Streaming
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 3
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Streaming server")
                                subtitle: qsTr("Manage local or remote streaming server endpoints.")
                                badgeText: SettingsController.serverVersion.length > 0 ? qsTr("v%1").arg(
                                                                                             SettingsController.serverVersion) :
                                                                                         ""

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    Layout.margins: Theme.spaceLg
                                    spacing: Theme.spaceMd

                                    RowLayout {
                                        Layout.fillWidth: true
                                        Layout.leftMargin: Theme.spaceLg
                                        Layout.rightMargin: Theme.spaceXl

                                        Text {
                                            Layout.fillWidth: true
                                            text: qsTr("URL")
                                            color: Theme.textMuted
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontCaption
                                        }

                                        Text {
                                            text: qsTr("Status")
                                            color: Theme.textMuted
                                            font.family: Theme.fontFamily
                                            font.pixelSize: Theme.fontCaption
                                        }
                                    }

                                    Repeater {
                                        model: SettingsController.streamingServerUrls

                                        delegate: Rectangle {
                                            id: serverUrlRow

                                            required property string modelData
                                            property bool awaitingRemoveConfirm: false
                                            readonly property bool isSelected: serverUrlRow.modelData
                                                                               === SettingsController.streamingServerUrl
                                            readonly property bool isDefaultUrl:
                                                SettingsController.isDefaultStreamingServerUrl(serverUrlRow.modelData)

                                            Layout.fillWidth: true
                                            implicitHeight: Math.max(Theme.touchTargetMin, Math.round(46
                                                                                                      * Theme.uiScale))
                                            radius: Theme.radiusPill
                                            color: isSelected ? Theme.settingsControlHover : (
                                                                    serverRowMouseArea.containsMouse
                                                                    ? Theme.settingsControlHover :
                                                                      Theme.settingsControlBackground)
                                            border.color: Theme.highContrast ? (isSelected ? Theme.accent :
                                                                                             Theme.borderSubtle) :
                                                                               "transparent"
                                            border.width: Theme.highContrast ? Theme.borderWidth : 0

                                            Timer {
                                                id: removeConfirmTimer

                                                interval: 4000
                                                repeat: false
                                                onTriggered: serverUrlRow.awaitingRemoveConfirm = false
                                            }

                                            MouseArea {
                                                id: serverRowMouseArea

                                                anchors.fill: parent
                                                cursorShape: Qt.PointingHandCursor
                                                hoverEnabled: true
                                                onClicked: {
                                                    if (!serverUrlRow.isSelected) {
                                                        SettingsController.selectStreamingServerUrl(
                                                                    serverUrlRow.modelData);
                                                    }
                                                    serverUrlRadio.forceActiveFocus();
                                                }
                                            }

                                            RowLayout {
                                                anchors.fill: parent
                                                anchors.leftMargin: Theme.spaceMd
                                                anchors.rightMargin: Theme.spaceSm
                                                spacing: Theme.spaceMd

                                                AppRadioButton {
                                                    id: serverUrlRadio

                                                    checked: serverUrlRow.isSelected
                                                    objectName: "settingsServerUrlSelectRadio"
                                                    Accessible.name: qsTr("Select %1").arg(serverUrlRow.modelData)
                                                    onClicked: {
                                                        if (!serverUrlRow.isSelected) {
                                                            SettingsController.selectStreamingServerUrl(
                                                                        serverUrlRow.modelData);
                                                        }
                                                    }
                                                }

                                                Text {
                                                    Layout.fillWidth: true
                                                    text: serverUrlRow.modelData
                                                    color: Theme.textPrimary
                                                    font.family: Theme.fontFamily
                                                    font.pixelSize: Theme.fontBody
                                                    elide: Text.ElideMiddle
                                                }

                                                AppBadge {
                                                    visible: serverUrlRow.isSelected
                                                             && SettingsController.streamingServerStatus.length > 0
                                                    text: SettingsController.streamingServerStatus
                                                    fillColor: "transparent"
                                                    borderColor: Theme.highContrast ? Theme.borderSubtle : "transparent"
                                                    labelColor: Theme.textPrimary
                                                    dotColor: {
                                                        if (SettingsController.streamingServerStatus === "Online") {
                                                            return Theme.success;
                                                        }
                                                        if (SettingsController.streamingServerStatus === "Error") {
                                                            return Theme.danger;
                                                        }
                                                        if (SettingsController.streamingServerStatus === "Loading") {
                                                            return Theme.warning;
                                                        }
                                                        return Theme.textMuted;
                                                    }
                                                }

                                                AppIconButton {
                                                    iconName: "close"
                                                    iconSize: Theme.iconMd
                                                    buttonSize: Theme.touchTargetMin
                                                    tooltipText: serverUrlRow.awaitingRemoveConfirm ? qsTr(
                                                                                                          "Click again to confirm removal") :
                                                                                                      qsTr("Remove server URL")
                                                    objectName: "settingsServerUrlDeleteButton"
                                                    accessibleName: serverUrlRow.awaitingRemoveConfirm ? qsTr(
                                                                                                             "Confirm remove %1").arg(
                                                                                                             serverUrlRow.modelData) :
                                                                                                         qsTr("Remove %1").arg(
                                                                                                             serverUrlRow.modelData)
                                                    enabled: !serverUrlRow.isDefaultUrl
                                                    onClicked: {
                                                        if (!serverUrlRow.awaitingRemoveConfirm) {
                                                            serverUrlRow.awaitingRemoveConfirm = true;
                                                            removeConfirmTimer.restart();
                                                            A11y.say(serverUrlRow, qsTr(
                                                                         "%1 will be removed. Activate remove again to confirm.").arg(
                                                                         serverUrlRow.modelData), false);
                                                        } else {
                                                            serverUrlRow.awaitingRemoveConfirm = false;
                                                            removeConfirmTimer.stop();
                                                            SettingsController.deleteStreamingServerUrl(
                                                                        serverUrlRow.modelData);
                                                            newServerUrlField.forceInputFocus();
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: Theme.spaceSm

                                        AppTextField {
                                            id: newServerUrlField

                                            Layout.fillWidth: true
                                            accessibleName: qsTr("Streaming server URL")
                                            inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoPredictiveText
                                            placeholderText: qsTr("https://server.example:11470")
                                            onSubmitted: {
                                                if (text.length > 0) {
                                                    if (SettingsController.addStreamingServerUrl(text)) {
                                                        A11y.say(settingsPageRoot, qsTr("Streaming server URL added"),
                                                                 false);
                                                        text = "";
                                                    } else {
                                                        A11y.say(settingsPageRoot, qsTr("Invalid streaming server URL"),
                                                                 true);
                                                    }
                                                }
                                            }
                                        }

                                        AppButton {
                                            variant: "primary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Add URL")
                                            enabled: newServerUrlField.text.length > 0
                                            onClicked: {
                                                if (newServerUrlField.text.length > 0) {
                                                    if (SettingsController.addStreamingServerUrl(
                                                                newServerUrlField.text)) {
                                                        A11y.say(settingsPageRoot, qsTr("Streaming server URL added"),
                                                                 false);
                                                        newServerUrlField.text = "";
                                                    } else {
                                                        A11y.say(settingsPageRoot, qsTr("Invalid streaming server URL"),
                                                                 true);
                                                    }
                                                }
                                            }
                                        }

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Reload")
                                            onClicked: SettingsController.reloadStreamingServer()
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Server options")

                                SettingsRow {
                                    title: qsTr("Torrent profile")
                                    description: qsTr("Balances download speed against network resource usage.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.torrentProfileOptions
                                        currentIndex: Math.max(0, SettingsController.torrentProfileOptions.indexOf(
                                                                   SettingsController.torrentProfile))
                                        objectName: "settingsTorrentProfileCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.torrentProfileOptions.length) {
                                                SettingsController.changeTorrentProfile(
                                                            SettingsController.torrentProfileOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Remote HTTPS endpoint")
                                    description: qsTr("Optional network interface for remote HTTPS access.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.streamingHttpsEndpointOptions
                                        currentIndex: Math.max(0,
                                                               SettingsController.streamingHttpsEndpointOptions.indexOf(
                                                                   SettingsController.streamingHttpsEndpoint))
                                        objectName: "settingsHttpsEndpointCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx
                                                    < SettingsController.streamingHttpsEndpointOptions.length) {
                                                SettingsController.changeStreamingHttpsEndpoint(
                                                            SettingsController.streamingHttpsEndpointOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Transcode profile")
                                    description: qsTr("Hardware acceleration profile used when transcoding.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.streamingTranscodeProfileOptions
                                        currentIndex: Math.max(0,
                                                               SettingsController.streamingTranscodeProfileOptions.indexOf(
                                                                   SettingsController.streamingTranscodeProfile))
                                        objectName: "settingsTranscodeProfileCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx
                                                    < SettingsController.streamingTranscodeProfileOptions.length) {
                                                SettingsController.changeStreamingTranscodeProfile(
                                                            SettingsController.streamingTranscodeProfileOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Cache size")
                                    description: qsTr("Maximum disk space reserved for torrent caching.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(160 * Theme.uiScale)
                                        model: SettingsController.cacheSizeOptions
                                        currentIndex: Math.max(0, SettingsController.cacheSizeOptions.indexOf(
                                                                   SettingsController.cacheSize))
                                        objectName: "settingsCacheSizeCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.cacheSizeOptions.length) {
                                                SettingsController.changeCacheSize(
                                                            SettingsController.cacheSizeOptions[idx]);
                                            }
                                        }
                                    }

                                    AppTextField {
                                        id: customCacheSizeField

                                        Layout.preferredWidth: Math.round(130 * Theme.uiScale)
                                        objectName: "settingsCacheSizeCustomField"
                                        accessibleName: qsTr("Custom cache size in gigabytes")
                                        inputMethodHints: Qt.ImhDigitsOnly | Qt.ImhNoPredictiveText
                                        placeholderText: qsTr("Custom GB")
                                        onSubmitted: {
                                            if (SettingsController.applyCacheSettingsText(text)) {
                                                A11y.say(settingsPageRoot, qsTr("Custom cache size applied"), false);
                                            } else {
                                                A11y.say(settingsPageRoot, qsTr("Invalid custom cache size"), true);
                                            }
                                        }
                                    }

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Apply")
                                        accessibleName: qsTr("Apply custom cache size")
                                        objectName: "settingsCacheSizeCustomApplyButton"
                                        enabled: customCacheSizeField.text.length > 0
                                        onClicked: {
                                            if (SettingsController.applyCacheSettingsText(customCacheSizeField.text)) {
                                                A11y.say(settingsPageRoot, qsTr("Custom cache size applied"), false);
                                            } else {
                                                A11y.say(settingsPageRoot, qsTr("Invalid custom cache size"), true);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Caching directory")
                                    description: SettingsController.cacheRoot.length > 0 ? SettingsController.cacheRoot :
                                                                                           qsTr("Default server cache location.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Change...")
                                        onClicked: cacheRootDialog.open()
                                    }
                                }

                                SettingsRow {
                                    visible: SettingsController.streamingRemoteUrl.length > 0
                                    title: qsTr("Remote access URL")
                                    description: SettingsController.streamingRemoteUrl

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Copy URL")
                                        onClicked: {
                                            SettingsController.copyRemoteUrl();
                                            A11y.say(settingsPageRoot, qsTr("Remote access URL copied"), false);
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Proxy streams")
                                    description: qsTr("Proxy HTTP streams through the local streaming server.")

                                    AppSwitch {
                                        objectName: "settingsSwitchProxyStreamsEnabled"
                                        checked: SettingsController.proxyStreamsEnabled
                                        onToggled: SettingsController.setProxyStreamsEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Log level")
                                    description: qsTr(
                                                     "Verbosity of the application log (stremio.log). Applies immediately; debug/trace are for bug reports.")
                                    showDivider: false

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.logLevelOptions
                                        currentIndex: Math.max(0, SettingsController.logLevelOptions.indexOf(
                                                                   SettingsController.logLevel))
                                        objectName: "settingsLogLevelCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.logLevelOptions.length) {
                                                SettingsController.setLogLevel(SettingsController.logLevelOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Server logs")
                                    description: qsTr(
                                                     "Inspect recent application and streaming server logs or open the log folder.")
                                    showDivider: SettingsController.streamingLogsText.length > 0

                                    RowLayout {
                                        spacing: Theme.spaceSm

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Refresh logs")
                                            onClicked: SettingsController.refreshLogs()
                                        }

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Open logs folder")
                                            onClicked: SettingsController.openLogsFolder()
                                        }
                                    }
                                }

                                Rectangle {
                                    visible: SettingsController.streamingLogsText.length > 0
                                    Layout.fillWidth: true
                                    implicitHeight: 200
                                    radius: Theme.radiusMd
                                    color: Theme.settingsControlBackground
                                    border.color: Theme.settingsCardBorder
                                    border.width: Theme.highContrast ? Theme.borderWidth : 1
                                    clip: true

                                    T.ScrollView {
                                        anchors.fill: parent
                                        anchors.margins: Theme.spaceSm

                                        TextEdit {
                                            width: parent.width
                                            readOnly: true
                                            Accessible.name: qsTr("Server logs")
                                            selectByMouse: true
                                            wrapMode: TextEdit.WrapAnywhere
                                            text: SettingsController.streamingLogsText
                                            color: Theme.textSecondary
                                            font.family: "monospace"
                                            font.pixelSize: Theme.fontCaption
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Torrent & network")

                                SettingsRow {
                                    title: qsTr("Seeding")
                                    description: qsTr("Continue uploading downloaded pieces to peers.")

                                    AppSwitch {
                                        objectName: "settingsSwitchSeedingEnabled"
                                        checked: SettingsController.seedingEnabled
                                        onToggled: SettingsController.setSeedingEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("DHT")
                                    description: qsTr("Distributed Hash Table for trackerless peer discovery.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDhtEnabled"
                                        checked: SettingsController.dhtEnabled
                                        onToggled: SettingsController.setDhtEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("PEX")
                                    description: qsTr("Peer Exchange to discover peers from connected peers.")

                                    AppSwitch {
                                        objectName: "settingsSwitchPexEnabled"
                                        checked: SettingsController.pexEnabled
                                        onToggled: SettingsController.setPexEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("LSD")
                                    description: qsTr("Local Service Discovery for peers on your local network.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchLsdEnabled"
                                        checked: SettingsController.lsdEnabled
                                        onToggled: SettingsController.setLsdEnabled(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Advanced torrent & proxy")
                                subtitle: qsTr("Power-user BitTorrent encryption, privacy, and proxy routing.")

                                SettingsRow {
                                    title: qsTr("Show advanced options")
                                    description: qsTr(
                                                     "Reveal protocol encryption, SSRF mitigation, and BitTorrent proxy settings.")
                                    showDivider: settingsPageRoot.showAdvancedTorrent

                                    AppSwitch {
                                        objectName: "settingsSwitchShowAdvancedTorrent"
                                        checked: settingsPageRoot.showAdvancedTorrent
                                        Accessible.expandable: true
                                        Accessible.expanded: settingsPageRoot.showAdvancedTorrent
                                        onToggled: settingsPageRoot.showAdvancedTorrent = checked
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("Protocol encryption")
                                    description: qsTr("Controls peer connection encryption negotiation.")

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.btEncryptionModeOptions
                                        currentIndex: Math.max(0, SettingsController.btEncryptionModeOptions.indexOf(
                                                                   SettingsController.btEncryptionMode))
                                        objectName: "settingsBtEncryptionCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.btEncryptionModeOptions.length) {
                                                SettingsController.changeBtEncryptionMode(
                                                            SettingsController.btEncryptionModeOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("Anonymous mode")
                                    description: qsTr("Omit client user-agent and identifying peer metadata.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtAnonymousMode"
                                        checked: SettingsController.btAnonymousMode
                                        onToggled: SettingsController.setBtAnonymousMode(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("Multiple connections per IP")
                                    description: qsTr("Allow multiple simultaneous peer connections from the same IP.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtAllowMultipleConnectionsPerIp"
                                        checked: SettingsController.btAllowMultipleConnectionsPerIp
                                        onToggled: SettingsController.setBtAllowMultipleConnectionsPerIp(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("Validate HTTPS trackers")
                                    description: qsTr("Verify TLS certificates when contacting HTTPS trackers.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtValidateHttpsTrackers"
                                        checked: SettingsController.btValidateHttpsTrackers
                                        onToggled: SettingsController.setBtValidateHttpsTrackers(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("SSRF mitigation")
                                    description: qsTr(
                                                     "Block trackers and peers from targeting private or local addresses.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtSsrfMitigation"
                                        checked: SettingsController.btSsrfMitigation
                                        onToggled: SettingsController.setBtSsrfMitigation(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent
                                    title: qsTr("BitTorrent proxy")
                                    description: qsTr("Route BitTorrent traffic through an external proxy.")
                                    showDivider: SettingsController.btProxyType !== "None"

                                    AppComboBox {
                                        Layout.preferredWidth: Math.round(215 * Theme.uiScale)
                                        model: SettingsController.btProxyTypeOptions
                                        currentIndex: Math.max(0, SettingsController.btProxyTypeOptions.indexOf(
                                                                   SettingsController.btProxyType))
                                        objectName: "settingsBtProxyTypeCombo"
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.btProxyTypeOptions.length) {
                                                SettingsController.changeBtProxyType(
                                                            SettingsController.btProxyTypeOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && SettingsController.btProxyType
                                             !== "None"
                                    title: qsTr("Proxy host & port")
                                    description: qsTr("Hostname or IP and port of the BitTorrent proxy.")

                                    RowLayout {
                                        spacing: Theme.spaceSm

                                        AppTextField {
                                            id: btProxyHostField

                                            Layout.preferredWidth: Math.round(200 * Theme.uiScale)
                                            text: SettingsController.btProxyHost
                                            accessibleName: qsTr("Proxy host")
                                            inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoPredictiveText
                                            placeholderText: qsTr("127.0.0.1")
                                            onSubmitted: {
                                                SettingsController.changeBtProxyHost(text);
                                                A11y.say(settingsPageRoot, qsTr("Proxy host saved"), false);
                                            }
                                        }

                                        AppTextField {
                                            id: btProxyPortField

                                            Layout.preferredWidth: Math.round(96 * Theme.uiScale)
                                            text: SettingsController.btProxyPort > 0 ? (""
                                                                                        + SettingsController.btProxyPort) :
                                                                                       ""
                                            accessibleName: qsTr("Proxy port")
                                            inputMethodHints: Qt.ImhDigitsOnly | Qt.ImhNoPredictiveText
                                            placeholderText: qsTr("1080")
                                            onSubmitted: {
                                                if (SettingsController.changeBtProxyPortText(text)) {
                                                    A11y.say(settingsPageRoot, qsTr("Proxy port saved"), false);
                                                } else {
                                                    A11y.say(settingsPageRoot, qsTr("Invalid proxy port"), true);
                                                }
                                            }
                                        }

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Save")
                                            accessibleName: qsTr("Save proxy host and port")
                                            onClicked: {
                                                // Capture both values before saving:
                                                // saving the host refreshes the port
                                                // field's binding from saved state.
                                                const host = btProxyHostField.text;
                                                const portText = btProxyPortField.text;
                                                if (SettingsController.changeBtProxyHostPort(host, portText)) {
                                                    A11y.say(settingsPageRoot, qsTr("Proxy host and port saved"),
                                                             false);
                                                } else {
                                                    A11y.say(settingsPageRoot, qsTr("Invalid proxy port"), true);
                                                }
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && (SettingsController.btProxyType
                                                                                      === "SOCKS5 (Password)"
                                                                                      || SettingsController.btProxyType
                                                                                      === "HTTP (Password)")
                                    title: qsTr("Proxy credentials")
                                    description: qsTr("Username and password for authenticated proxies.")

                                    RowLayout {
                                        spacing: Theme.spaceSm

                                        AppTextField {
                                            id: btProxyUsernameField

                                            Layout.preferredWidth: Math.round(150 * Theme.uiScale)
                                            text: SettingsController.btProxyUsername
                                            accessibleName: qsTr("Proxy username")
                                            placeholderText: qsTr("Username")
                                            onSubmitted: {
                                                SettingsController.changeBtProxyUsername(text);
                                                A11y.say(settingsPageRoot, qsTr("Proxy username saved"), false);
                                            }
                                        }

                                        AppTextField {
                                            id: btProxyPasswordField

                                            Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                            isPassword: true
                                            text: SettingsController.btProxyPassword
                                            accessibleName: qsTr("Proxy password")
                                            placeholderText: qsTr("Password")
                                            onSubmitted: {
                                                SettingsController.changeBtProxyPassword(text);
                                                A11y.say(settingsPageRoot, qsTr("Proxy password saved"), false);
                                            }
                                        }

                                        AppButton {
                                            variant: "secondary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Save")
                                            accessibleName: qsTr("Save proxy credentials")
                                            onClicked: {
                                                const username = btProxyUsernameField.text;
                                                const password = btProxyPasswordField.text;
                                                SettingsController.changeBtProxyCredentials(username, password);
                                                A11y.say(settingsPageRoot, qsTr("Proxy credentials saved"), false);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && SettingsController.btProxyType
                                             !== "None"
                                    title: qsTr("Proxy hostnames")
                                    description: qsTr("Resolve tracker hostnames through the proxy.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtProxyHostnames"
                                        checked: SettingsController.btProxyHostnames
                                        onToggled: SettingsController.setBtProxyHostnames(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && SettingsController.btProxyType
                                             !== "None"
                                    title: qsTr("Proxy peer connections")
                                    description: qsTr("Route BitTorrent peer traffic through the proxy.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtProxyPeerConnections"
                                        checked: SettingsController.btProxyPeerConnections
                                        onToggled: SettingsController.setBtProxyPeerConnections(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && SettingsController.btProxyType
                                             !== "None"
                                    title: qsTr("Proxy tracker connections")
                                    description: qsTr("Route tracker announcements through the proxy.")

                                    AppSwitch {
                                        objectName: "settingsSwitchBtProxyTrackerConnections"
                                        checked: SettingsController.btProxyTrackerConnections
                                        onToggled: SettingsController.setBtProxyTrackerConnections(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: settingsPageRoot.showAdvancedTorrent && SettingsController.btProxyType
                                             !== "None"
                                    title: qsTr("Send host in CONNECT")
                                    description: qsTr("Include target hostname in HTTP CONNECT proxy requests.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchBtProxySendHostInConnect"
                                        checked: SettingsController.btProxySendHostInConnect
                                        onToggled: SettingsController.setBtProxySendHostInConnect(checked)
                                    }
                                }
                            }
                        }

                        // ==========================================
                        // Section 4: Shortcuts
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 4
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("General")

                                SettingsRow {
                                    title: qsTr("Interface zoom")
                                    description: qsTr("Decrease, increase, or reset UI scale.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "Ctrl + -"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "Ctrl + +"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "Ctrl + 0"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Go to Search")
                                    description: qsTr("Focus the top search bar.")

                                    ShortcutKeyBadge {
                                        keyText: "Ctrl + F"
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Navigate History")
                                    description: qsTr("Move back or forward in navigation history.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "Alt + Left"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "Alt + Right"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Toggle Fullscreen")
                                    description: qsTr("Switch between windowed and full screen mode.")

                                    ShortcutKeyBadge {
                                        keyText: "F11"
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Exit Fullscreen")
                                    description: qsTr("Return to windowed mode when Escape exit is enabled.")
                                    showDivider: false

                                    ShortcutKeyBadge {
                                        keyText: "Esc"
                                    }
                                }
                            }
                        }

                        // ==========================================
                        // Section 5: About
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 5
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("About Stremio")

                                SettingsRow {
                                    title: qsTr("App version")
                                    description: SettingsController.appVersion.length > 0
                                                 ? SettingsController.appVersion : qsTr("Unknown")
                                }

                                SettingsRow {
                                    title: qsTr("Build version")
                                    description: SettingsController.buildVersion.length > 0
                                                 ? SettingsController.buildVersion : qsTr("Unknown")
                                    showDivider: SettingsController.serverVersion.length > 0
                                }

                                SettingsRow {
                                    visible: SettingsController.serverVersion.length > 0
                                    title: qsTr("Server version")
                                    description: SettingsController.serverVersion
                                }

                                SettingsRow {
                                    title: qsTr("Version details")
                                    description: qsTr("Copy app, build, and server version details to clipboard.")
                                    showDivider: false

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Copy details")
                                        onClicked: {
                                            SettingsController.copyVersionDetails();
                                            A11y.say(settingsPageRoot, qsTr("Version details copied"), false);
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Help & legal")

                                SettingsRow {
                                    title: qsTr("Contact support")
                                    description: qsTr("Visit the Stremio Help Center.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Open")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        accessibleName: qsTr("Open Contact support")
                                        onClicked: Qt.openUrlExternally("https://stremio.zendesk.com/hc/en-us")
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Source code")
                                    description: qsTr("View the upstream Stremio Web repository.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Open")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        accessibleName: qsTr("Open Source code")
                                        onClicked: Qt.openUrlExternally("https://github.com/stremio/stremio-web")
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Terms of Service")
                                    description: qsTr("Read the Stremio Terms of Service.")

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Open")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        accessibleName: qsTr("Open Terms of Service")
                                        onClicked: Qt.openUrlExternally("https://www.stremio.com/tos")
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Privacy Policy")
                                    description: qsTr("Read the Stremio Privacy Policy.")
                                    showDivider: false

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Open")
                                        trailingIconName: "external-link"
                                        iconSize: Theme.iconSm
                                        accessibleName: qsTr("Open Privacy Policy")
                                        onClicked: Qt.openUrlExternally("https://www.stremio.com/privacy")
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Timer {
        id: clearSearchConfirmTimer

        interval: 4000
        repeat: false
        onTriggered: settingsPageRoot.confirmClearSearchHistory = false
    }

    DeleteAccountDialog {
        id: deleteAccountDialog
    }

    SpotlightCatalogsDialog {
        id: spotlightCatalogsDialog
    }

    FolderDialog {
        id: cacheRootDialog

        title: qsTr("Select caching directory")
        onAccepted: SettingsController.changeCacheRootUrl(cacheRootDialog.selectedFolder)
    }
}
