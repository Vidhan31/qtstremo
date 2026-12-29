pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: settingsPageRoot

    property int activeSection: 0
    property int activePlaybackSection: 0
    property bool showAdvancedTorrent: false
    property bool confirmClearSearchHistory: false
    property int lastAnnouncedInterfaceScale: SettingsController.interfaceScale
    readonly property bool compactLayout: width < Math.round(840 * Theme.uiScale)
    readonly property Item pageHeading: settingsSectionHeader.headingItem

    component PlaybackNumberRow: SettingsRow {
        id: numberRow

        required property int value
        required property int minimumValue
        required property int maximumValue
        property int stepSize: 1
        signal valueEdited(int newValue)

        AppStepper {
            accessibleName: numberRow.title
            value: numberRow.value
            minimumValue: numberRow.minimumValue
            maximumValue: numberRow.maximumValue
            stepSize: numberRow.stepSize
            onValueStepped: step => numberRow.valueEdited(Math.max(minimumValue, Math.min(maximumValue, value + step)))
        }
    }

    component SubtitleColorRow: SettingsRow {
        id: colorRow

        required property color currentColor
        signal colorEdited(color newColor)

        AppButton {
            text: qsTr("Choose color")
            Accessible.name: qsTr("Choose %1").arg(colorRow.title)
            onClicked: {
                subtitleColorDialog.selectedColor = colorRow.currentColor;
                subtitleColorDialog.open();
            }

            ColorDialog {
                id: subtitleColorDialog

                title: colorRow.title
                options: ColorDialog.ShowAlphaChannel
                onAccepted: colorRow.colorEdited(selectedColor)
            }
        }
    }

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

    onActivePlaybackSectionChanged: {
        if (activeSection === 1) {
            settingsFlickable.contentY = 0;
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
            return qsTr("Playback");
        case 2:
            return qsTr("Catalogs & Streams");
        case 3:
            return qsTr("Account & Integrations");
        case 4:
            return qsTr("Streaming");
        case 5:
            return qsTr("Shortcuts");
        case 6:
            return qsTr("About");
        default:
            return "";
        }
    }

    function playbackSectionTitle(index: int): string {
        switch (index) {
        case 0:
            return qsTr("Playback");
        case 1:
            return qsTr("Audio");
        case 2:
            return qsTr("Video");
        case 3:
            return qsTr("Subtitles");
        case 4:
            return qsTr("Advanced");
        default:
            return "";
        }
    }

    function sectionSubtitle(index: int): string {
        switch (index) {
        case 0:
            return qsTr("Language, interface, browsing, and window behavior.");
        case 1:
            return qsTr("Choose a category for playback, audio, video, or subtitle settings.");
        case 2:
            return qsTr("Reorder, rename, or hide catalogs across Board, Search, and Streams.");
        case 3:
            return qsTr("Connect services and manage your Stremio account and saved data.");
        case 4:
            return qsTr("Streaming server endpoints, cache limits, and torrent options.");
        case 5:
            return qsTr("Keyboard shortcuts for desktop navigation and window controls.");
        case 6:
            return qsTr("Application version details, support links, and legal information.");
        default:
            return "";
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        Item {
            visible: !settingsPageRoot.compactLayout
            Layout.preferredWidth: Math.round(320 * Theme.uiScale)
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
                        text: qsTr("APP & ACCOUNT")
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
                        text: qsTr("Playback")
                    }

                    SidebarNavButton {
                        id: navCatalogsButton
                        sectionIndex: 2
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navPlayerButton
                        KeyNavigation.down: navAccountButton
                        iconName: "filters"
                        text: qsTr("Catalogs & Streams")
                    }

                    SidebarNavButton {
                        id: navAccountButton
                        sectionIndex: 3
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navCatalogsButton
                        KeyNavigation.down: navStreamingButton
                        iconName: "settings"
                        text: qsTr("Account & Integrations")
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
                        sectionIndex: 4
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navAccountButton
                        KeyNavigation.down: navShortcutsButton
                        iconName: "download"
                        text: qsTr("Streaming")
                    }

                    SidebarNavButton {
                        id: navShortcutsButton
                        sectionIndex: 5
                        pageActiveSection: settingsPageRoot.activeSection
                        onActivated: settingsPageRoot.activeSection = sectionIndex
                        KeyNavigation.up: navStreamingButton
                        KeyNavigation.down: navAboutButton
                        iconName: "settings"
                        text: qsTr("Shortcuts")
                    }

                    SidebarNavButton {
                        id: navAboutButton
                        sectionIndex: 6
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
                            text: qsTr("Playback")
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
                            KeyNavigation.right: compactAccountChip
                            onClicked: settingsPageRoot.activeSection = 2
                        }

                        AppChip {
                            id: compactAccountChip
                            text: qsTr("Account & Integrations")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 3
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 3
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactCatalogsChip
                            KeyNavigation.right: compactStreamingChip
                            onClicked: settingsPageRoot.activeSection = 3
                        }

                        AppChip {
                            id: compactStreamingChip
                            text: qsTr("Streaming")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 4
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 4
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactAccountChip
                            KeyNavigation.right: compactShortcutsChip
                            onClicked: settingsPageRoot.activeSection = 4
                        }

                        AppChip {
                            id: compactShortcutsChip
                            text: qsTr("Shortcuts")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 5
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 5
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactStreamingChip
                            KeyNavigation.right: compactAboutChip
                            onClicked: settingsPageRoot.activeSection = 5
                        }

                        AppChip {
                            id: compactAboutChip
                            text: qsTr("About")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 6
                            Accessible.role: Accessible.PageTab
                            Accessible.selectable: true
                            Accessible.selected: settingsPageRoot.activeSection === 6
                            Accessible.checkable: false
                            Accessible.checked: false
                            KeyNavigation.left: compactShortcutsChip
                            onClicked: settingsPageRoot.activeSection = 6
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

            // Scrollable sections for general, playback, account, streaming, and app details.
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

                T.ScrollBar.vertical: AppScrollBar {
                    id: settingsScrollBar
                }

                SmoothWheelHandler {
                    targetFlickable: settingsFlickable
                    verticalScrollBar: settingsScrollBar
                }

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

                        SectionHeader {
                            id: settingsSectionHeader

                            Layout.fillWidth: true
                            title: settingsPageRoot.sectionTitle(settingsPageRoot.activeSection)
                            subtitle: settingsPageRoot.sectionSubtitle(settingsPageRoot.activeSection)
                        }

                        Flow {
                            objectName: "settingsPlaybackCategoryTabs"
                            visible: settingsPageRoot.activeSection === 1
                            Layout.fillWidth: true
                            spacing: Theme.spaceXs
                            Accessible.role: Accessible.PageTabList
                            Accessible.name: qsTr("Playback settings categories")

                            Repeater {
                                id: playbackCategoryTabs

                                model: 5

                                delegate: AppChip {
                                    required property int index

                                    text: settingsPageRoot.playbackSectionTitle(index)
                                    selectionControl: true
                                    selected: settingsPageRoot.activePlaybackSection === index
                                    Accessible.role: Accessible.PageTab
                                    Accessible.name: text
                                    Accessible.selectable: true
                                    Accessible.selected: settingsPageRoot.activePlaybackSection === index
                                    Accessible.checkable: false
                                    Accessible.checked: false
                                    KeyNavigation.left: index > 0 ? playbackCategoryTabs.itemAt(index - 1) : null
                                    KeyNavigation.right: index < playbackCategoryTabs.count - 1
                                                         ? playbackCategoryTabs.itemAt(index + 1) : null
                                    onClicked: settingsPageRoot.activePlaybackSection = index
                                }
                            }
                        }

                        // Section 0: General
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 0
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Language & display")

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
                                title: qsTr("Content preferences")

                                SettingsRow {
                                    title: qsTr("Hide spoilers")
                                    description: qsTr("Blur unwatched episode thumbnails and descriptions.")

                                    AppSwitch {
                                        objectName: "settingsSwitchHideSpoilers"
                                        checked: SettingsController.hideSpoilers
                                        onToggled: SettingsController.setHideSpoilers(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Input & window")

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
                                title: qsTr("Home screen")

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

                        // Playback and account pages share this settings layout. The category
                        // chips keep the audio/video controls focused while account controls
                        // remain grouped under their own top-level destination.
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 1 || settingsPageRoot.activeSection === 3
                            Layout.fillWidth: true
                            spacing: Theme.space2xl

                            SettingsCard {
                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 0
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

                                    AppSwitch {
                                        objectName: "settingsSwitchBingeWatching"
                                        checked: SettingsController.bingeWatching
                                        onToggled: SettingsController.setBingeWatching(checked)
                                    }
                                }

                                PlaybackNumberRow {
                                    title: qsTr("Long seek interval (seconds)")
                                    description: qsTr("Used by J and L or Shift with the arrow keys.")
                                    value: SettingsController.seekDuration
                                    minimumValue: 1
                                    maximumValue: 120
                                    onValueEdited: newValue => SettingsController.changeSeekDuration(newValue)
                                }

                                PlaybackNumberRow {
                                    title: qsTr("Short seek interval (seconds)")
                                    description: qsTr("Used by the seek buttons and the left and right arrow keys.")
                                    value: SettingsController.seekShortDuration
                                    minimumValue: 1
                                    maximumValue: 120
                                    onValueEdited: newValue => SettingsController.changeSeekShortDuration(newValue)
                                }

                                PlaybackNumberRow {
                                    title: qsTr("Next episode prompt (seconds)")
                                    description: qsTr(
                                                     "Show the prompt this long before the end when binge watching is enabled. Set to 0 to turn off the timed prompt.")
                                    value: SettingsController.nextVideoPopupDuration
                                    minimumValue: 0
                                    maximumValue: 300
                                    stepSize: 5
                                    onValueEdited: newValue => SettingsController.changeNextVideoPopupDuration(newValue)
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
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchPauseOnMinimize"
                                        checked: SettingsController.pauseOnMinimize
                                        onToggled: SettingsController.setPauseOnMinimize(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 1
                                Layout.fillWidth: true
                                title: qsTr("Audio output & normalization")

                                SettingsRow {
                                    title: qsTr("Audio output device")
                                    infoTooltip: qsTr(
                                                     "Pick which speakers, headphones, or HDMI receiver Stremio plays audio through. Leave on Automatic to follow your system default. If a saved USB or HDMI device is unplugged, playback falls back safely to Automatic.")
                                    description: MpvPlayerController.audioDeviceMissing ? qsTr(
                                                                                              "Saved device is currently disconnected; using Automatic output.") :
                                                                                          qsTr("Select an audio output device or follow the system default.")

                                    AppComboBox {
                                        objectName: "settingsAudioDeviceCombo"
                                        Layout.preferredWidth: Math.round(220 * Theme.uiScale)
                                        model: MpvPlayerController.audioDeviceLabels
                                        currentIndex: {
                                            const idx = MpvPlayerController.audioDeviceIds.indexOf(
                                                      SettingsController.audioDevice);
                                            return idx >= 0 ? idx : 0;
                                        }
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < MpvPlayerController.audioDeviceIds.length) {
                                                SettingsController.changeAudioDevice(
                                                            MpvPlayerController.audioDeviceIds[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("HDMI / SPDIF bitstream passthrough")
                                    infoTooltip: qsTr(
                                                     "Sends untouched surround sound directly to an AV receiver or soundbar that can decode it. While enabled, software volume normalization is bypassed and video sync locks to audio so bitstreams stay glitch-free.")
                                    description: SettingsController.audioPassthroughEnabled ? qsTr(
                                                                                                  "Active — display-resampled sync and motion interpolation are paused until passthrough is turned off.") :
                                                                                              qsTr("Send encoded surround audio directly to your receiver.")

                                    AppSwitch {
                                        objectName: "settingsSwitchAudioPassthrough"
                                        checked: SettingsController.audioPassthroughEnabled
                                        onToggled: SettingsController.setAudioPassthroughEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    visible: SettingsController.audioPassthroughEnabled
                                    title: qsTr("Passthrough codecs")
                                    infoTooltip: qsTr(
                                                     "Choose which surround formats your receiver understands. Unchecked formats are decoded normally by Stremio.")
                                    description: qsTr("Formats sent directly to your audio receiver.")

                                    Flow {
                                        Layout.maximumWidth: Math.round(320 * Theme.uiScale)
                                        spacing: Theme.spaceXs

                                        Repeater {
                                            model: SettingsController.supportedPassthroughCodecs

                                            delegate: AppChip {
                                                required property string modelData
                                                toggleControl: true
                                                text: modelData === "ac3" ? "AC3" : (modelData === "eac3" ? "EAC3" : (modelData
                                                                                                                      === "dts"
                                                                                                                      ? "DTS" : (
                                                                                                                            modelData
                                                                                                                            === "dts-hd"
                                                                                                                            ? "DTS-HD" :
                                                                                                                              "TRUEHD")))
                                                selected: SettingsController.audioPassthroughCodecs.indexOf(modelData)
                                                          >= 0
                                                onClicked: SettingsController.setAudioPassthroughCodecEnabled(modelData,
                                                                                                              !selected)
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Channel layout")
                                    infoTooltip: qsTr(
                                                     "Matches speaker output. Auto-safe adapts to your speakers without dropping channels; choose Stereo or Mono if dialogue sounds quiet or lopsided on headphones or laptop speakers.")
                                    description: qsTr("Speaker layout or downmix target.")

                                    AppComboBox {
                                        objectName: "settingsAudioChannelsCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.audioChannelsOptions
                                        currentIndex: Math.max(0, SettingsController.audioChannelsOptions.indexOf(
                                                                   SettingsController.audioChannels))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.audioChannelsOptions.length) {
                                                SettingsController.changeAudioChannels(
                                                            SettingsController.audioChannelsOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Normalize downmix")
                                    infoTooltip: qsTr(
                                                     "Prevents loud peaks and distortion when surround audio (like 5.1 or 7.1) is mixed down to fewer speakers such as stereo headphones.")
                                    description: qsTr("Keep volume balanced when downmixing surround tracks.")

                                    AppSwitch {
                                        objectName: "settingsSwitchAudioNormalizeDownmix"
                                        checked: SettingsController.audioNormalizeDownmix
                                        onToggled: SettingsController.setAudioNormalizeDownmix(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Loudness / dynamic range")
                                    infoTooltip: qsTr(
                                                     "Night mode gently boosts quiet dialogue and softens explosions. Broadcast (EBU R128) keeps overall volume consistent across episodes. Automatically bypassed during HDMI passthrough.")
                                    description: SettingsController.audioPassthroughEnabled ? qsTr(
                                                                                                  "Bypassed while HDMI passthrough is enabled.") :
                                                                                              qsTr("Off keeps original cinema dynamics.")

                                    AppComboBox {
                                        objectName: "settingsAudioLoudnessCombo"
                                        enabled: !SettingsController.audioPassthroughEnabled
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.audioLoudnessPresetOptions
                                        currentIndex: Math.max(0, SettingsController.audioLoudnessPresetOptions.indexOf(
                                                                   SettingsController.audioLoudnessPreset))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx
                                                    < SettingsController.audioLoudnessPresetOptions.length) {
                                                SettingsController.changeAudioLoudnessPreset(
                                                            SettingsController.audioLoudnessPresetOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Maximum volume cap")
                                    infoTooltip: qsTr(
                                                     "Sets how high the player volume slider can boost quiet videos. Above 100% amplifies audio digitally, which can clip very loud scenes.")
                                    description: qsTr("Upper limit for the player volume slider (%).")

                                    AppComboBox {
                                        objectName: "settingsVolumeMaxCombo"
                                        Layout.preferredWidth: Math.round(120 * Theme.uiScale)
                                        model: SettingsController.volumeMaxOptions
                                        currentIndex: Math.max(0, SettingsController.volumeMaxOptions.indexOf(
                                                                   SettingsController.volumeMax))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.volumeMaxOptions.length) {
                                                SettingsController.changeVolumeMax(
                                                            SettingsController.volumeMaxOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Pitch correction")
                                    infoTooltip: qsTr(
                                                     "Keeps voices sounding natural instead of chipmunk-high or slow-motion low when you change playback speed.")
                                    description: qsTr("Preserve voice pitch when speeding up or slowing down playback.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchAudioPitchCorrection"
                                        checked: SettingsController.audioPitchCorrection
                                        onToggled: SettingsController.setAudioPitchCorrection(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 2
                                Layout.fillWidth: true
                                title: qsTr("Video, HDR-to-SDR & motion")

                                SettingsRow {
                                    title: qsTr("Video renderer")
                                    infoTooltip: qsTr(
                                                     "gpu-next is the modern renderer with full HDR10, HDR10+, and Dolby Vision support. Only switch to legacy gpu if you hit a graphics-driver bug.")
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
                                    infoTooltip: qsTr(
                                                     "Uses your GPU's dedicated video chip for cooler, smoother playback. Auto picks the safest option and falls back to software decoding if needed.")
                                    description: qsTr(
                                                     "Auto selects hardware decoding with copy fallback. Disabled automatically on software renderers.")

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
                                    infoTooltip: qsTr(
                                                     "Makes small playback speed adjustments when the display refresh rate is close to a multiple of the video frame rate. A 24 fps movie still has uneven frame timing on a fixed 60 Hz display.")
                                    description: MpvPlayerController.passthroughOverridingSync ? qsTr(
                                                                                                     "Overridden to audio sync while HDMI passthrough is active. Your saved preference will resume when passthrough turns off.") :
                                                                                                 qsTr("Audio sync is the default. Display resampling works best at a compatible fixed refresh rate.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDisplayResampleSync"
                                        enabled: !MpvPlayerController.passthroughOverridingSync
                                        checked: SettingsController.displayResampleSync
                                        onToggled: SettingsController.setDisplayResampleSync(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Motion interpolation")
                                    infoTooltip: qsTr(
                                                     "Off shows exact original frames. Blend softly smooths uneven frame pacing. Motion synthesizes intermediate frames for extra smoothness when supported by your build (falls back to blend otherwise).")
                                    description: MpvPlayerController.passthroughOverridingSync ? qsTr(
                                                                                                     "Paused while HDMI passthrough is active.") :
                                                                                                 (MpvPlayerController.motionFallbackActive
                                                                                                  ? qsTr("Motion mode is unavailable on this build; using blend fallback.") :
                                                                                                    qsTr("Requires display-resampled sync."))

                                    AppComboBox {
                                        objectName: "settingsInterpolationModeCombo"
                                        enabled: SettingsController.displayResampleSync &&
                                                 !MpvPlayerController.passthroughOverridingSync
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.interpolationModeOptions
                                        currentIndex: Math.max(0, SettingsController.interpolationModeOptions.indexOf(
                                                                   SettingsController.interpolationMode))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.interpolationModeOptions.length) {
                                                SettingsController.changeInterpolationMode(
                                                            SettingsController.interpolationModeOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: SettingsController.interpolationMode === "motion"
                                    title: qsTr("Motion strength")
                                    infoTooltip: qsTr(
                                                     "Fine-tunes how aggressively motion interpolation smooths panning shots. Lower values look more film-like; higher values look smoother but can introduce shimmer.")
                                    description: {
                                        const scaled = Math.round(SettingsController.motionStrength * 100);
                                        const absScaled = Math.abs(scaled);
                                        const sign = scaled < 0 ? "-" : "";
                                        const frac = absScaled % 100;
                                        return qsTr("Current strength: %1%2.%3%4").arg(sign).arg(Math.floor(absScaled
                                                                                                            / 100)).arg(
                                                    frac < 10 ? "0" : "").arg(frac);
                                    }

                                    T.Slider {
                                        id: motionStrengthSlider

                                        objectName: "settingsMotionStrengthSlider"
                                        enabled: SettingsController.displayResampleSync &&
                                                 !MpvPlayerController.passthroughOverridingSync
                                                 && SettingsController.interpolationMode === "motion"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        implicitHeight: Theme.touchTargetMin
                                        from: -1.0
                                        to: 1.0
                                        stepSize: 0.05
                                        value: SettingsController.motionStrength
                                        Accessible.name: qsTr("Motion interpolation strength")
                                        onMoved: SettingsController.setMotionStrength(value)

                                        background: Item {
                                            x: motionStrengthSlider.leftPadding
                                            y: motionStrengthSlider.topPadding + motionStrengthSlider.availableHeight
                                               / 2 - height / 2
                                            width: motionStrengthSlider.availableWidth
                                            height: Theme.spaceXxs

                                            Rectangle {
                                                anchors.fill: parent
                                                radius: Theme.radiusXs
                                                color: Theme.overlayPressed
                                            }

                                            Rectangle {
                                                x: LayoutMirroring.enabled ? (parent.width - width) : 0
                                                width: motionStrengthSlider.position * parent.width
                                                height: parent.height
                                                radius: Theme.radiusXs
                                                color: motionStrengthSlider.enabled ? Theme.accent : Theme.textMuted
                                            }
                                        }

                                        handle: Rectangle {
                                            x: motionStrengthSlider.leftPadding + motionStrengthSlider.visualPosition * (
                                                   motionStrengthSlider.availableWidth - width)
                                            y: motionStrengthSlider.topPadding + motionStrengthSlider.availableHeight
                                               / 2 - height / 2
                                            implicitWidth: Theme.iconSm
                                            implicitHeight: Theme.iconSm
                                            radius: Theme.radiusPill
                                            color: motionStrengthSlider.enabled ? Theme.accent : Theme.textMuted
                                            border.color: motionStrengthSlider.visualFocus ? Theme.focusRingColor :
                                                                                             "transparent"
                                            border.width: motionStrengthSlider.visualFocus ? Theme.focusRingWidth : 0
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Tone-mapping algorithm")
                                    infoTooltip: qsTr(
                                                     "Controls how bright HDR movies are mapped onto a standard SDR screen. Auto works well for most titles; bt.2390 is popular for preserving highlights, while st2094-40 uses dynamic metadata.")
                                    description: qsTr("HDR-to-SDR color mapping curve.")

                                    AppComboBox {
                                        objectName: "settingsToneMappingCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.toneMappingOptions
                                        currentIndex: Math.max(0, SettingsController.toneMappingOptions.indexOf(
                                                                   SettingsController.toneMapping))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.toneMappingOptions.length) {
                                                SettingsController.changeToneMapping(
                                                            SettingsController.toneMappingOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("HDR-to-SDR target peak")
                                    infoTooltip: qsTr(
                                                     "Auto chooses a reference brightness for HDR-to-SDR conversion. Use a manual value only to match a measured, calibrated display.")
                                    description: qsTr("Display calibration override for HDR-to-SDR conversion.")

                                    AppComboBox {
                                        objectName: "settingsTargetPeakCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        readonly property list<string> presetLabels: [qsTr("Auto"), qsTr(
                                                "Bright (400 nits)"), qsTr("Standard (203 nits)"), qsTr(
                                                "Dark (100 nits)")]
                                        model: presetLabels
                                        currentIndex: Math.max(0, SettingsController.targetPeakOptions.indexOf(
                                                                   SettingsController.targetPeak))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.targetPeakOptions.length) {
                                                SettingsController.changeTargetPeak(
                                                            SettingsController.targetPeakOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Debanding")
                                    infoTooltip: qsTr(
                                                     "Smooths blocky color stripes in dark scenes, fog, or animated skies. Higher levels use more GPU power and are automatically lowered when Battery scaling is active.")
                                    description: MpvPlayerController.debandSuppressedForBattery ? qsTr(
                                                                                                      "Capped to Low while Battery scaling profile is active.") :
                                                                                                  qsTr("Reduce color banding artifacts in compressed video.")

                                    AppComboBox {
                                        objectName: "settingsDebandPresetCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.debandPresetOptions
                                        currentIndex: Math.max(0, SettingsController.debandPresetOptions.indexOf(
                                                                   SettingsController.debandPreset))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.debandPresetOptions.length) {
                                                SettingsController.changeDebandPreset(
                                                            SettingsController.debandPresetOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Deinterlacing")
                                    infoTooltip: qsTr(
                                                     "Removes horizontal combing lines in older TV broadcasts, live IPTV, and interlaced DVDs. Auto only turns it on when the video is actually interlaced.")
                                    description: qsTr("Automatically smooth interlaced TV and DVD streams.")

                                    AppComboBox {
                                        objectName: "settingsDeinterlaceModeCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.deinterlaceModeOptions
                                        currentIndex: Math.max(0, SettingsController.deinterlaceModeOptions.indexOf(
                                                                   SettingsController.deinterlaceMode))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.deinterlaceModeOptions.length) {
                                                SettingsController.changeDeinterlaceMode(
                                                            SettingsController.deinterlaceModeOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Scaling quality")
                                    infoTooltip: qsTr(
                                                     "Battery saves GPU power with fast bilinear scaling. Balanced is crisp for everyday playback. High Quality uses sharper EWA Lanczos scaling and reduces halos on sharp edges. Dithering and HDR tone-mapping stay on in all modes.")
                                    description: qsTr("Balance sharpness against GPU power draw.")

                                    AppComboBox {
                                        objectName: "settingsScalingProfileCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.scalingProfileOptions
                                        currentIndex: Math.max(0, SettingsController.scalingProfileOptions.indexOf(
                                                                   SettingsController.scalingProfile))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.scalingProfileOptions.length) {
                                                SettingsController.changeScalingProfile(
                                                            SettingsController.scalingProfileOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Dolby Vision Profile 7 fallback")
                                    infoTooltip: qsTr(
                                                     "Some dual-layer 4K Blu-ray remuxes have unusual enhancement layers that cause tinting or stutter. Turning this on plays the clean base layer instead.")
                                    description: qsTr(
                                                     "Discard the Profile 7 enhancement layer and play the base layer cleanly for problematic remuxes.")

                                    AppSwitch {
                                        objectName: "settingsSwitchDvP7ElFallback"
                                        checked: SettingsController.dvP7ElFallback
                                        onToggled: SettingsController.setDvP7ElFallback(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Screenshot format")
                                    infoTooltip: qsTr(
                                                     "PNG is lossless and universally compatible. WebP and JPEG XL (JXL) produce much smaller files with high image quality.")
                                    description: qsTr("File format saved when capturing video frames.")

                                    AppComboBox {
                                        objectName: "settingsScreenshotFormatCombo"
                                        Layout.preferredWidth: Math.round(120 * Theme.uiScale)
                                        model: SettingsController.screenshotFormatOptions
                                        currentIndex: Math.max(0, SettingsController.screenshotFormatOptions.indexOf(
                                                                   SettingsController.screenshotFormat))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.screenshotFormatOptions.length) {
                                                SettingsController.changeScreenshotFormat(
                                                            SettingsController.screenshotFormatOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Player & GPU diagnostics")
                                    infoTooltip: qsTr(
                                                     "Exports a privacy-safe summary of your renderer, GPU, active settings, and option keys — URLs, passwords, shader file paths, and option values are always scrubbed.")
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
                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 3
                                Layout.fillWidth: true
                                title: qsTr("Subtitles (libass)")

                                PlaybackNumberRow {
                                    title: qsTr("Primary subtitle size (%)")
                                    value: SettingsController.subtitlesSize
                                    minimumValue: 50
                                    maximumValue: 200
                                    stepSize: 5
                                    onValueEdited: newValue => SettingsController.changeSubtitlesSize(newValue)
                                }

                                PlaybackNumberRow {
                                    title: qsTr("Primary subtitle offset (%)")
                                    description: qsTr("Distance up from the bottom of the video.")
                                    value: SettingsController.subtitlesOffset
                                    minimumValue: 0
                                    maximumValue: 100
                                    stepSize: 5
                                    onValueEdited: newValue => SettingsController.changeSubtitlesOffset(newValue)
                                }

                                SettingsRow {
                                    title: qsTr("Bold primary subtitles")

                                    AppSwitch {
                                        checked: SettingsController.subtitlesBold
                                        onToggled: SettingsController.changeSubtitlesBold(checked)
                                    }
                                }

                                SubtitleColorRow {
                                    title: qsTr("Subtitle text color")
                                    currentColor: SettingsController.subtitlesTextColor
                                    onColorEdited: newColor => SettingsController.changeSubtitlesTextColor(newColor)
                                }

                                SubtitleColorRow {
                                    title: qsTr("Subtitle background color")
                                    currentColor: SettingsController.subtitlesBackgroundColor
                                    onColorEdited: newColor => SettingsController.changeSubtitlesBackgroundColor(
                                                                   newColor)
                                }

                                SubtitleColorRow {
                                    title: qsTr("Subtitle outline color")
                                    currentColor: SettingsController.subtitlesOutlineColor
                                    onColorEdited: newColor => SettingsController.changeSubtitlesOutlineColor(newColor)
                                }

                                SettingsRow {
                                    title: qsTr("ASS / SSA style override")
                                    infoTooltip: qsTr(
                                                     "Controls how strongly your custom subtitle look overrides styled anime/ASS subtitles. Auto follows your synced Stremio profile setting. No preserves original artwork; Scale only resizes; Force applies your font/colors; Strip removes all styling.")
                                    description: SettingsController.subAssOverride === "auto" ? qsTr(
                                                                                                    "Auto (currently %1 from your profile).").arg(
                                                                                                    MpvPlayerController.effectiveAssStylingNoOverride
                                                                                                    ? qsTr("no override") :
                                                                                                      qsTr("scale")) :
                                                                                                qsTr("Explicit local override for ASS/SSA subtitles.")

                                    AppComboBox {
                                        objectName: "settingsSubAssOverrideCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.subAssOverrideOptions
                                        currentIndex: Math.max(0, SettingsController.subAssOverrideOptions.indexOf(
                                                                   SettingsController.subAssOverride))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.subAssOverrideOptions.length) {
                                                SettingsController.changeSubAssOverride(
                                                            SettingsController.subAssOverrideOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Secondary subtitle scale")
                                    infoTooltip: qsTr(
                                                     "Makes the second subtitle track (used for bilingual watching) smaller or larger relative to the main subtitle.")
                                    description: {
                                        const scaled = Math.round(SettingsController.secondarySubScale * 100);
                                        const frac = scaled % 100;
                                        return qsTr("Scale: %1.%2%3×").arg(Math.floor(scaled / 100)).arg(frac < 10 ? "0" :
                                                                                                                     "").arg(frac);
                                    }

                                    T.Slider {
                                        id: secondarySubScaleSlider

                                        objectName: "settingsSecondarySubScaleSlider"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        implicitHeight: Theme.touchTargetMin
                                        from: 0.5
                                        to: 2.0
                                        stepSize: 0.05
                                        value: SettingsController.secondarySubScale
                                        Accessible.name: qsTr("Secondary subtitle scale")
                                        onMoved: SettingsController.setSecondarySubScale(value)

                                        background: Item {
                                            x: secondarySubScaleSlider.leftPadding
                                            y: secondarySubScaleSlider.topPadding
                                               + secondarySubScaleSlider.availableHeight / 2 - height / 2
                                            width: secondarySubScaleSlider.availableWidth
                                            height: Theme.spaceXxs

                                            Rectangle {
                                                anchors.fill: parent
                                                radius: Theme.radiusXs
                                                color: Theme.overlayPressed
                                            }

                                            Rectangle {
                                                x: LayoutMirroring.enabled ? (parent.width - width) : 0
                                                width: secondarySubScaleSlider.position * parent.width
                                                height: parent.height
                                                radius: Theme.radiusXs
                                                color: Theme.accent
                                            }
                                        }

                                        handle: Rectangle {
                                            x: secondarySubScaleSlider.leftPadding
                                               + secondarySubScaleSlider.visualPosition * (
                                                   secondarySubScaleSlider.availableWidth - width)
                                            y: secondarySubScaleSlider.topPadding
                                               + secondarySubScaleSlider.availableHeight / 2 - height / 2
                                            implicitWidth: Theme.iconSm
                                            implicitHeight: Theme.iconSm
                                            radius: Theme.radiusPill
                                            color: Theme.accent
                                            border.color: secondarySubScaleSlider.visualFocus ? Theme.focusRingColor :
                                                                                                "transparent"
                                            border.width: secondarySubScaleSlider.visualFocus ? Theme.focusRingWidth : 0
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Secondary subtitle position")
                                    infoTooltip: qsTr(
                                                     "Moves the secondary subtitle vertically. 0 places it near the top edge; 100 places it at the bottom.")
                                    description: qsTr("Vertical position: %1%").arg(SettingsController.secondarySubPos)

                                    T.Slider {
                                        id: secondarySubPosSlider

                                        objectName: "settingsSecondarySubPosSlider"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        implicitHeight: Theme.touchTargetMin
                                        from: 0
                                        to: 100
                                        stepSize: 1
                                        value: SettingsController.secondarySubPos
                                        Accessible.name: qsTr("Secondary subtitle vertical position")
                                        onMoved: SettingsController.setSecondarySubPos(Math.round(value))

                                        background: Item {
                                            x: secondarySubPosSlider.leftPadding
                                            y: secondarySubPosSlider.topPadding + secondarySubPosSlider.availableHeight
                                               / 2 - height / 2
                                            width: secondarySubPosSlider.availableWidth
                                            height: Theme.spaceXxs

                                            Rectangle {
                                                anchors.fill: parent
                                                radius: Theme.radiusXs
                                                color: Theme.overlayPressed
                                            }

                                            Rectangle {
                                                x: LayoutMirroring.enabled ? (parent.width - width) : 0
                                                width: secondarySubPosSlider.position * parent.width
                                                height: parent.height
                                                radius: Theme.radiusXs
                                                color: Theme.accent
                                            }
                                        }

                                        handle: Rectangle {
                                            x: secondarySubPosSlider.leftPadding + secondarySubPosSlider.visualPosition
                                               * (secondarySubPosSlider.availableWidth - width)
                                            y: secondarySubPosSlider.topPadding + secondarySubPosSlider.availableHeight
                                               / 2 - height / 2
                                            implicitWidth: Theme.iconSm
                                            implicitHeight: Theme.iconSm
                                            radius: Theme.radiusPill
                                            color: Theme.accent
                                            border.color: secondarySubPosSlider.visualFocus ? Theme.focusRingColor :
                                                                                              "transparent"
                                            border.width: secondarySubPosSlider.visualFocus ? Theme.focusRingWidth : 0
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Image subtitle HDR peak")
                                    infoTooltip: qsTr(
                                                     "Sets the reference brightness for embedded image subtitles in HDR video, such as Blu-ray PGS and DVD VobSub. Auto uses the player default.")
                                    description: qsTr("Reference brightness in nits for image subtitles.")

                                    AppComboBox {
                                        objectName: "settingsSubHdrPeakCombo"
                                        Layout.preferredWidth: Math.round(140 * Theme.uiScale)
                                        model: SettingsController.subHdrPeakOptions
                                        currentIndex: Math.max(0, SettingsController.subHdrPeakOptions.indexOf(
                                                                   SettingsController.subHdrPeak))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.subHdrPeakOptions.length) {
                                                SettingsController.changeSubHdrPeak(
                                                            SettingsController.subHdrPeakOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Fix overlapping subtitle timings")
                                    infoTooltip: qsTr(
                                                     "Automatically trims tiny overlaps in poorly timed SRT subtitles so lines don't briefly jump on top of each other.")
                                    description: qsTr("Smooth out overlapping subtitle timestamps.")
                                    showDivider: false

                                    AppSwitch {
                                        objectName: "settingsSwitchSubFixTiming"
                                        checked: SettingsController.subFixTiming
                                        onToggled: SettingsController.setSubFixTiming(checked)
                                    }
                                }
                            }

                            SettingsCard {
                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 0
                                Layout.fillWidth: true
                                title: qsTr("Streaming & cache")

                                SettingsRow {
                                    title: qsTr("Stream cache preset")
                                    infoTooltip: qsTr(
                                                     "Controls how much video Stremio buffers in RAM. Low saves memory on small devices; Balanced (128 MiB forward / 64 MiB back) suits most connections; Large (512 MiB / 150 MiB) helps with high-bitrate 4K streams.")
                                    description: qsTr("Memory budget for forward and backward stream buffering.")

                                    AppComboBox {
                                        objectName: "settingsCachePresetCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.cachePresetOptions
                                        currentIndex: Math.max(0, SettingsController.cachePresetOptions.indexOf(
                                                                   SettingsController.cachePreset))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.cachePresetOptions.length) {
                                                SettingsController.changeCachePreset(
                                                            SettingsController.cachePresetOptions[idx]);
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Seek precision")
                                    infoTooltip: qsTr(
                                                     "Exact lands on the precise second you click, even if it takes a brief moment to decode. Keyframe jumps slightly faster to the nearest keyframe.")
                                    description: qsTr("Balance exact landing timestamp against faster seek jumps.")
                                    showDivider: false

                                    AppComboBox {
                                        objectName: "settingsSeekPrecisionCombo"
                                        Layout.preferredWidth: Math.round(180 * Theme.uiScale)
                                        model: SettingsController.seekPrecisionOptions
                                        currentIndex: Math.max(0, SettingsController.seekPrecisionOptions.indexOf(
                                                                   SettingsController.seekPrecision))
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.seekPrecisionOptions.length) {
                                                SettingsController.changeSeekPrecision(
                                                            SettingsController.seekPrecisionOptions[idx]);
                                            }
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                id: advancedVideoCard

                                property bool expanded: false
                                property bool shaderPathsDirty: false
                                property bool advancedMpvDirty: false
                                property bool syncingEditors: false

                                function syncShaderPathsFromController() {
                                    if (advancedVideoCard.shaderPathsDirty) {
                                        return;
                                    }
                                    advancedVideoCard.syncingEditors = true;
                                    shaderPathsArea.text = SettingsController.customShaderPathsText;
                                    advancedVideoCard.syncingEditors = false;
                                }

                                function syncAdvancedMpvFromController() {
                                    if (advancedVideoCard.advancedMpvDirty) {
                                        return;
                                    }
                                    advancedVideoCard.syncingEditors = true;
                                    advancedMpvArea.text = SettingsController.advancedMpvOptionsText;
                                    advancedVideoCard.syncingEditors = false;
                                }

                                Component.onCompleted: {
                                    syncShaderPathsFromController();
                                    syncAdvancedMpvFromController();
                                }

                                Connections {
                                    target: SettingsController

                                    function onVideoEngineSettingsChanged() {
                                        advancedVideoCard.syncShaderPathsFromController();
                                        advancedVideoCard.syncAdvancedMpvFromController();
                                    }
                                }

                                visible: settingsPageRoot.activeSection === 1 && settingsPageRoot.activePlaybackSection
                                         === 4
                                Layout.fillWidth: true
                                title: qsTr("Advanced")
                                subtitle: qsTr(
                                              "Custom GLSL shaders and validated raw libmpv options (collapsed by default).")

                                SettingsRow {
                                    title: advancedVideoCard.expanded ? qsTr("Hide advanced controls") : qsTr(
                                                                            "Show advanced controls")
                                    description: qsTr(
                                                     "Only change these if you know what a specific shader or libmpv property does.")
                                    showDivider: advancedVideoCard.expanded

                                    AppButton {
                                        objectName: "settingsToggleAdvancedVideoButton"
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: advancedVideoCard.expanded ? qsTr("Collapse") : qsTr("Expand")
                                        onClicked: advancedVideoCard.expanded = !advancedVideoCard.expanded
                                    }
                                }

                                SettingsRow {
                                    visible: advancedVideoCard.expanded
                                    title: qsTr("Custom GLSL shader paths")
                                    infoTooltip: qsTr(
                                                     "Enter one full .glsl shader file path per line. Missing files are skipped safely, and paths are never written to logs. On Windows Direct3D 11, complex shaders may hit constant-buffer limits.")
                                    description: MpvPlayerController.shaderNotice.length > 0
                                                 ? MpvPlayerController.shaderNotice : qsTr(
                                                       "One file path per line. Leave blank to clear shaders. Complex shaders may hit D3D11 constant-buffer limits on Windows.")

                                    ColumnLayout {
                                        Layout.preferredWidth: Math.round(320 * Theme.uiScale)
                                        spacing: Theme.spaceXs

                                        Rectangle {
                                            Layout.fillWidth: true
                                            Layout.preferredHeight: Math.round(76 * Theme.uiScale)
                                            radius: Theme.radiusMd
                                            color: Theme.settingsControlBackground
                                            border.width: shaderPathsArea.activeFocus ? Theme.focusRingWidth :
                                                                                        Theme.borderWidth
                                            border.color: shaderPathsArea.activeFocus ? Theme.focusRingColor :
                                                                                        Theme.borderSubtle
                                            clip: true

                                            T.ScrollView {
                                                anchors.fill: parent

                                                T.TextArea {
                                                    id: shaderPathsArea

                                                    objectName: "settingsCustomShaderPathsArea"
                                                    width: parent.width
                                                    placeholderText: qsTr("/path/to/shader.glsl")
                                                    color: Theme.textPrimary
                                                    placeholderTextColor: Theme.textMuted
                                                    font.family: Theme.fontMono
                                                    font.pixelSize: Theme.fontCaption
                                                    wrapMode: TextEdit.WrapAnywhere
                                                    leftPadding: Theme.spaceSm
                                                    rightPadding: Theme.spaceSm
                                                    topPadding: Theme.spaceXs
                                                    bottomPadding: Theme.spaceXs
                                                    Accessible.name: qsTr("Custom GLSL shader paths")
                                                    onTextChanged: {
                                                        if (!advancedVideoCard.syncingEditors) {
                                                            advancedVideoCard.shaderPathsDirty = text
                                                                    !== SettingsController.customShaderPathsText;
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        RowLayout {
                                            Layout.alignment: Qt.AlignRight
                                            spacing: Theme.spaceXs

                                            AppButton {
                                                variant: "secondary"
                                                buttonRadius: Theme.radiusPill
                                                text: qsTr("Clear")
                                                onClicked: {
                                                    advancedVideoCard.shaderPathsDirty = false;
                                                    advancedVideoCard.syncingEditors = true;
                                                    shaderPathsArea.text = "";
                                                    advancedVideoCard.syncingEditors = false;
                                                    SettingsController.setCustomShaderPathsText("");
                                                }
                                            }

                                            AppButton {
                                                variant: "primary"
                                                buttonRadius: Theme.radiusPill
                                                text: qsTr("Apply")
                                                onClicked: {
                                                    advancedVideoCard.shaderPathsDirty = false;
                                                    SettingsController.setCustomShaderPathsText(shaderPathsArea.text);
                                                    advancedVideoCard.syncShaderPathsFromController();
                                                }
                                            }
                                        }
                                    }
                                }

                                SettingsRow {
                                    visible: advancedVideoCard.expanded
                                    title: qsTr("Raw libmpv options")
                                    infoTooltip: qsTr(
                                                     "Enter one key=value option per line. With gpu-next, allow-delayed-peak-detect=no uses the current frame to measure HDR brightness. It can reduce flicker at cuts and increase GPU load.")
                                    description: SettingsController.advancedMpvOptionsError.length > 0 ? qsTr(
                                                                                                             "Rejected: %1").arg(
                                                                                                             SettingsController.advancedMpvOptionsError) :
                                                                                                         qsTr("Validated key=value overrides. Blocked keys are rejected before saving or applying.")
                                    showDivider: false

                                    ColumnLayout {
                                        Layout.preferredWidth: Math.round(320 * Theme.uiScale)
                                        spacing: Theme.spaceXs

                                        Rectangle {
                                            Layout.fillWidth: true
                                            Layout.preferredHeight: Math.round(88 * Theme.uiScale)
                                            radius: Theme.radiusMd
                                            color: Theme.settingsControlBackground
                                            border.width: advancedMpvArea.activeFocus ? Theme.focusRingWidth :
                                                                                        Theme.borderWidth
                                            border.color: advancedMpvArea.activeFocus ? Theme.focusRingColor :
                                                                                        Theme.borderSubtle
                                            clip: true

                                            T.ScrollView {
                                                anchors.fill: parent

                                                T.TextArea {
                                                    id: advancedMpvArea

                                                    objectName: "settingsAdvancedMpvOptionsArea"
                                                    width: parent.width
                                                    placeholderText: qsTr("gamma=2\ncontrast=0")
                                                    color: Theme.textPrimary
                                                    placeholderTextColor: Theme.textMuted
                                                    font.family: Theme.fontMono
                                                    font.pixelSize: Theme.fontCaption
                                                    wrapMode: TextEdit.WrapAnywhere
                                                    leftPadding: Theme.spaceSm
                                                    rightPadding: Theme.spaceSm
                                                    topPadding: Theme.spaceXs
                                                    bottomPadding: Theme.spaceXs
                                                    Accessible.name: qsTr("Raw libmpv options")
                                                    onTextChanged: {
                                                        if (!advancedVideoCard.syncingEditors) {
                                                            advancedVideoCard.advancedMpvDirty = text
                                                                    !== SettingsController.advancedMpvOptionsText;
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        AppButton {
                                            Layout.alignment: Qt.AlignRight
                                            objectName: "settingsApplyAdvancedMpvOptionsButton"
                                            variant: "primary"
                                            buttonRadius: Theme.radiusPill
                                            text: qsTr("Validate & apply")
                                            onClicked: {
                                                SettingsController.setAdvancedMpvOptionsText(advancedMpvArea.text);
                                                if (SettingsController.advancedMpvOptionsError.length === 0) {
                                                    advancedVideoCard.advancedMpvDirty = false;
                                                    advancedVideoCard.syncAdvancedMpvFromController();
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            SettingsCard {
                                visible: settingsPageRoot.activeSection === 3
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
                                visible: settingsPageRoot.activeSection === 3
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

                        // Section 4: Streaming
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 4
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
                                    title: qsTr("Downloads storage")
                                    description: {
                                        const used = DownloadsController.formatBytes(DownloadsController.mediaBytes
                                                                                     + DownloadsController.assetBytes);
                                        if (DownloadsController.availableKnown) {
                                            return qsTr("%1 used across %2 saved items · %3 free").arg(used).arg(
                                                        DownloadsController.downloadCount).arg(
                                                        DownloadsController.formatBytes(
                                                            DownloadsController.availableBytes));
                                        }
                                        return qsTr("%1 used across %2 saved items").arg(used).arg(
                                                    DownloadsController.downloadCount);
                                    }

                                    AppButton {
                                        variant: "secondary"
                                        buttonRadius: Theme.radiusPill
                                        text: qsTr("Manage")
                                        onClicked: NavigationState.selectTab(NavigationState.DownloadsTab)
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

                        // Section 5: Shortcuts
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 5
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
                                            keyText: ThemeHelper.systemRightToLeft ? "Alt + Right" : "Alt + Left"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: ThemeHelper.systemRightToLeft ? "Alt + Left" : "Alt + Right"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Switch Main Views")
                                    description: qsTr("Jump to Board, Discover, Library, or Calendar.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "F1"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "F2"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "F3"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "F4"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Open Settings")
                                    description: qsTr("Go to application settings.")

                                    ShortcutKeyBadge {
                                        keyText: "Ctrl + ,"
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

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Player")

                                SettingsRow {
                                    title: qsTr("Play / Pause")
                                    description: qsTr("Toggle playback when the player is active.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "Space"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "K"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Seek")
                                    description: qsTr("Short seek with arrows, long seek with Shift+Arrows or J / L.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "← / →"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "J / L"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Jump to position")
                                    description: qsTr("Seek to 0%–90% of the video duration.")

                                    ShortcutKeyBadge {
                                        keyText: "0–9"
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Playback speed")
                                    description: qsTr("Decrease or increase playback speed.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "<"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: ">"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Volume / Mute")
                                    description: qsTr("Adjust volume by 5% or toggle mute.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "↑ / ↓"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "M"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Subtitles & Audio tracks")
                                    description: qsTr("Toggle subtitles, cycle subtitle track, or cycle audio track.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "C"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "V"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "B"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Subtitle / Audio delay")
                                    description: qsTr("Adjust subtitle delay (±100 ms) or audio delay (±50 ms).")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "Z / X"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "[ / ]"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Chapters & Next episode")
                                    description: qsTr("Switch chapters or play the next episode.")

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "PgUp / PgDn"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "Shift + P / N"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "N"
                                        }
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Skip segment / Stats / Fullscreen")
                                    description: qsTr(
                                                     "Skip active intro or recap, toggle playback stats, or toggle fullscreen.")
                                    showDivider: false

                                    RowLayout {
                                        spacing: Theme.spaceXs

                                        ShortcutKeyBadge {
                                            keyText: "S"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "I"
                                        }

                                        ShortcutKeyBadge {
                                            keyText: "F"
                                        }
                                    }
                                }
                            }
                        }

                        // Section 6: About
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 6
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
