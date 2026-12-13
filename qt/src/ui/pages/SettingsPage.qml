pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: settingsPageRoot

    property int activeSection: 0
    readonly property bool compactLayout: width < 840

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
        default:
            return "";
        }
    }

    component SidebarNavButton: T.Button {
        id: navBtn

        required property int sectionIndex
        required property string iconName

        readonly property bool isActive: settingsPageRoot.activeSection === sectionIndex

        Layout.fillWidth: true
        implicitHeight: 42
        leftPadding: Theme.spaceMd
        rightPadding: Theme.spaceMd
        focusPolicy: Qt.StrongFocus
        Accessible.role: Accessible.Button
        Accessible.name: text
        Accessible.checkable: true
        Accessible.checked: isActive
        onClicked: settingsPageRoot.activeSection = sectionIndex

        background: Rectangle {
            radius: Theme.radiusPill
            color: {
                if (navBtn.isActive) {
                    return navBtn.hovered ? Theme.surfaceHover : Theme.surface;
                }
                return navBtn.down ? Theme.overlayPressed : (navBtn.hovered ? Theme.overlayHover : "transparent");
            }
            border.color: navBtn.visualFocus ? Theme.focusRingColor : (navBtn.isActive ? Theme.border : "transparent")
            border.width: navBtn.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

            Behavior on color {
                enabled: !Theme.reducedMotion
                ColorAnimation {
                    duration: Theme.animFast
                }
            }
        }

        contentItem: RowLayout {
            spacing: Theme.spaceMd

            AppIcon {
                iconName: navBtn.iconName
                iconSize: 17
                tintColor: navBtn.isActive ? Theme.textPrimary : Theme.textSecondary
                Layout.alignment: Qt.AlignVCenter
            }

            Text {
                Layout.fillWidth: true
                text: navBtn.text
                color: navBtn.isActive ? Theme.textPrimary : Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: navBtn.isActive ? Font.DemiBold : Font.Medium
                elide: Text.ElideRight
                verticalAlignment: Text.AlignVCenter
            }
        }
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Wide-screen left navigation sidebar
        Rectangle {
            visible: !settingsPageRoot.compactLayout
            Layout.preferredWidth: 256
            Layout.fillHeight: true
            color: Theme.backgroundElevated

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceLg

                // Account summary header
                Rectangle {
                    Layout.fillWidth: true
                    visible: AuthController.authenticated || AuthController.guest
                    implicitHeight: profileRow.implicitHeight + Theme.spaceMd * 2
                    radius: Theme.radiusLg
                    color: Theme.surface
                    border.color: Theme.borderSubtle
                    border.width: Theme.borderWidth

                    RowLayout {
                        id: profileRow

                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.margins: Theme.spaceMd
                        spacing: Theme.spaceMd

                        AppAvatar {
                            avatarSource: AuthController.avatarSource
                            avatarLetter: AuthController.avatarLetter
                            guest: AuthController.guest
                            avatarSize: 38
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
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXxs

                    Text {
                        Layout.leftMargin: Theme.spaceMd
                        Layout.bottomMargin: Theme.spaceXs
                        text: qsTr("PREFERENCES")
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        font.weight: Font.Bold
                        font.letterSpacing: 0.8
                    }

                    SidebarNavButton {
                        sectionIndex: 0
                        iconName: "settings-outline"
                        text: qsTr("General")
                    }

                    SidebarNavButton {
                        sectionIndex: 1
                        iconName: "play"
                        text: qsTr("Player & Integrations")
                    }

                    SidebarNavButton {
                        sectionIndex: 2
                        iconName: "filters"
                        text: qsTr("Catalogs & Streams")
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXxs

                    Text {
                        Layout.leftMargin: Theme.spaceMd
                        Layout.bottomMargin: Theme.spaceXs
                        text: qsTr("THIS DEVICE")
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        font.weight: Font.Bold
                        font.letterSpacing: 0.8
                    }

                    SidebarNavButton {
                        sectionIndex: 3
                        iconName: "download"
                        text: qsTr("Streaming")
                    }
                }

                Item {
                    Layout.fillHeight: true
                }
            }

            Rectangle {
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.right: parent.right
                width: 1
                color: Theme.borderSubtle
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

                        spacing: Theme.spaceSm

                        AppChip {
                            text: qsTr("General")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 0
                            onClicked: settingsPageRoot.activeSection = 0
                        }

                        AppChip {
                            text: qsTr("Player & Integrations")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 1
                            onClicked: settingsPageRoot.activeSection = 1
                        }

                        AppChip {
                            text: qsTr("Catalogs & Streams")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 2
                            onClicked: settingsPageRoot.activeSection = 2
                        }

                        AppChip {
                            text: qsTr("Streaming")
                            selectionControl: true
                            selected: settingsPageRoot.activeSection === 3
                            onClicked: settingsPageRoot.activeSection = 3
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
                Layout.margins: Theme.spaceXl
                spacing: Theme.spaceLg

                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.maximumWidth: 780
                    spacing: Theme.spaceXxs

                    Text {
                        text: settingsPageRoot.sectionTitle(2)
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH1
                        font.weight: Font.Bold
                    }

                    Text {
                        Layout.fillWidth: true
                        text: settingsPageRoot.sectionSubtitle(2)
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        wrapMode: Text.WordWrap
                    }
                }

                CatalogCustomizationPane {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Layout.maximumWidth: 780
                }
            }

            // Scrollable settings sections (General, Player & Integrations, Streaming)
            Flickable {
                id: settingsFlickable

                visible: settingsPageRoot.activeSection !== 2
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: width
                contentHeight: contentWrapper.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                T.ScrollBar.vertical: AppScrollBar {}

                Item {
                    id: contentWrapper

                    width: settingsFlickable.width
                    implicitHeight: settingsColumn.implicitHeight + Theme.spaceXl * 2

                    ColumnLayout {
                        id: settingsColumn

                        anchors.top: parent.top
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.margins: Theme.spaceXl
                        width: Math.min(parent.width - Theme.spaceXl * 2, 760)
                        spacing: Theme.spaceXl

                        // Section header
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceXxs

                            Text {
                                text: settingsPageRoot.sectionTitle(settingsPageRoot.activeSection)
                                color: Theme.textPrimary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontH1
                                font.weight: Font.Bold
                            }

                            Text {
                                Layout.fillWidth: true
                                text: settingsPageRoot.sectionSubtitle(settingsPageRoot.activeSection)
                                color: Theme.textSecondary
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                wrapMode: Text.WordWrap
                            }
                        }

                        // ==========================================
                        // Section 0: General
                        // ==========================================
                        ColumnLayout {
                            visible: settingsPageRoot.activeSection === 0
                            Layout.fillWidth: true
                            spacing: Theme.spaceXl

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
                                        Layout.preferredWidth: 200
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.interfaceLanguage))
                                        Accessible.name: qsTr("Interface language")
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
                                        Layout.preferredWidth: 200
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.subtitlesLanguage))
                                        Accessible.name: qsTr("Subtitles language")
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
                                    showDivider: false

                                    AppComboBox {
                                        Layout.preferredWidth: 200
                                        model: SettingsController.interfaceLanguageOptions
                                        currentIndex: Math.max(0, SettingsController.interfaceLanguageOptions.indexOf(
                                                                   SettingsController.audioLanguage))
                                        Accessible.name: qsTr("Audio language")
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.interfaceLanguageOptions.length) {
                                                SettingsController.changeAudioLanguage(
                                                            SettingsController.interfaceLanguageOptions[idx]);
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
                                        checked: SettingsController.hideSpoilers
                                        Accessible.name: qsTr("Hide spoilers")
                                        onToggled: SettingsController.setHideSpoilers(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Gamepad support")
                                    description: qsTr("Enable controller navigation across the interface.")

                                    AppSwitch {
                                        checked: SettingsController.gamepadSupport
                                        Accessible.name: qsTr("Gamepad support")
                                        onToggled: SettingsController.setGamepadSupport(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Pause on minimize")
                                    description: qsTr("Automatically pause playback when the window is minimized.")

                                    AppSwitch {
                                        checked: SettingsController.pauseOnMinimize
                                        Accessible.name: qsTr("Pause on minimize")
                                        onToggled: SettingsController.setPauseOnMinimize(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Quit on close")
                                    description: qsTr("Exit the application completely when closing the window.")
                                    showDivider: false

                                    AppSwitch {
                                        checked: SettingsController.quitOnClose
                                        Accessible.name: qsTr("Quit on close")
                                        onToggled: SettingsController.setQuitOnClose(checked)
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
                            spacing: Theme.spaceXl

                            SettingsCard {
                                Layout.fillWidth: true
                                title: qsTr("Playback")

                                SettingsRow {
                                    title: qsTr("Hardware acceleration")
                                    description: qsTr("Use GPU decoding when available for smoother playback.")

                                    AppSwitch {
                                        checked: SettingsController.hardwareAcceleration
                                        Accessible.name: qsTr("Hardware acceleration")
                                        onToggled: SettingsController.setHardwareAcceleration(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Binge watching")
                                    description: qsTr("Automatically play the next episode when the current one ends.")
                                    showDivider: false

                                    AppSwitch {
                                        checked: SettingsController.bingeWatching
                                        Accessible.name: qsTr("Binge watching")
                                        onToggled: SettingsController.setBingeWatching(checked)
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
                                        checked: SettingsController.discordRpcEnabled
                                        Accessible.name: qsTr("Discord rich presence")
                                        onToggled: SettingsController.setDiscordRpcEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Trakt")
                                    description: SettingsController.traktAuthenticated ? qsTr(
                                                                                             "Connected — watch history and progress sync with Trakt.") :
                                                                                         qsTr("Connect your Trakt account to scrobble and sync history.")
                                    showDivider: false

                                    RowLayout {
                                        spacing: Theme.spaceMd

                                        RowLayout {
                                            spacing: Theme.spaceXs

                                            Rectangle {
                                                width: 8
                                                height: 8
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
                                            text: SettingsController.traktAuthenticated ? qsTr("Disconnect Trakt") :
                                                                                          qsTr("Connect Trakt")
                                            onClicked: SettingsController.toggleTrakt()
                                        }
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
                                        text: qsTr("Clear search history")
                                        onClicked: SettingsController.clearSearchHistory()
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("Export data")
                                    description: qsTr("Request an export of your account data.")
                                    showDivider: AuthController.dataExportMessage.length > 0
                                                 || AuthController.authenticated || AuthController.guest

                                    AppButton {
                                        variant: "secondary"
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
                                    showDivider: AuthController.dataExportMessage.length > 0

                                    AppButton {
                                        variant: AuthController.guest ? "primary" : "secondary"
                                        text: AuthController.guest ? qsTr("Sign in") : qsTr("Sign out")
                                        onClicked: AuthController.logout()
                                    }
                                }

                                RowLayout {
                                    Layout.fillWidth: true
                                    Layout.margins: Theme.spaceLg
                                    visible: AuthController.dataExportMessage.length > 0
                                    spacing: Theme.spaceSm

                                    AppIcon {
                                        iconName: "notifications"
                                        iconSize: 16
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
                            spacing: Theme.spaceXl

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

                                    Repeater {
                                        model: SettingsController.streamingServerUrls

                                        delegate: Rectangle {
                                            id: serverUrlRow

                                            required property string modelData

                                            Layout.fillWidth: true
                                            implicitHeight: 46
                                            radius: Theme.radiusMd
                                            color: Theme.controlBackground
                                            border.color: Theme.borderSubtle
                                            border.width: Theme.borderWidth

                                            RowLayout {
                                                anchors.fill: parent
                                                anchors.leftMargin: Theme.spaceMd
                                                anchors.rightMargin: Theme.spaceSm
                                                spacing: Theme.spaceMd

                                                Rectangle {
                                                    width: 8
                                                    height: 8
                                                    radius: 4
                                                    color: Theme.accent
                                                }

                                                Text {
                                                    Layout.fillWidth: true
                                                    text: serverUrlRow.modelData
                                                    color: Theme.textPrimary
                                                    font.family: Theme.fontFamily
                                                    font.pixelSize: Theme.fontBody
                                                    elide: Text.ElideMiddle
                                                }

                                                AppIconButton {
                                                    iconName: "close"
                                                    iconSize: 15
                                                    buttonSize: 32
                                                    tooltipText: qsTr("Remove server URL")
                                                    accessibleName: qsTr("Remove %1").arg(serverUrlRow.modelData)
                                                    enabled: SettingsController.streamingServerUrls.length > 1
                                                    onClicked: SettingsController.deleteStreamingServerUrl(
                                                                   serverUrlRow.modelData)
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
                                            placeholderText: qsTr("https://server.example:11470")
                                            onSubmitted: {
                                                if (text.length > 0) {
                                                    SettingsController.addStreamingServerUrl(text);
                                                    text = "";
                                                }
                                            }
                                        }

                                        AppButton {
                                            variant: "primary"
                                            text: qsTr("Add URL")
                                            enabled: newServerUrlField.text.length > 0
                                            onClicked: {
                                                if (newServerUrlField.text.length > 0) {
                                                    SettingsController.addStreamingServerUrl(newServerUrlField.text);
                                                    newServerUrlField.text = "";
                                                }
                                            }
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
                                        Layout.preferredWidth: 200
                                        model: SettingsController.torrentProfileOptions
                                        currentIndex: Math.max(0, SettingsController.torrentProfileOptions.indexOf(
                                                                   SettingsController.torrentProfile))
                                        Accessible.name: qsTr("Torrent profile")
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
                                        Layout.preferredWidth: 200
                                        model: SettingsController.streamingHttpsEndpointOptions
                                        currentIndex: Math.max(0,
                                                               SettingsController.streamingHttpsEndpointOptions.indexOf(
                                                                   SettingsController.streamingHttpsEndpoint))
                                        Accessible.name: qsTr("Remote HTTPS endpoint")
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
                                        Layout.preferredWidth: 200
                                        model: SettingsController.streamingTranscodeProfileOptions
                                        currentIndex: Math.max(0,
                                                               SettingsController.streamingTranscodeProfileOptions.indexOf(
                                                                   SettingsController.streamingTranscodeProfile))
                                        Accessible.name: qsTr("Transcode profile")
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
                                    showDivider: false

                                    AppComboBox {
                                        Layout.preferredWidth: 200
                                        model: SettingsController.cacheSizeOptions
                                        currentIndex: Math.max(0, SettingsController.cacheSizeOptions.indexOf(
                                                                   SettingsController.cacheSize))
                                        Accessible.name: qsTr("Cache size")
                                        onActivated: idx => {
                                            if (idx >= 0 && idx < SettingsController.cacheSizeOptions.length) {
                                                SettingsController.changeCacheSize(
                                                            SettingsController.cacheSizeOptions[idx]);
                                            }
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
                                        checked: SettingsController.seedingEnabled
                                        Accessible.name: qsTr("Seeding")
                                        onToggled: SettingsController.setSeedingEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("DHT")
                                    description: qsTr("Distributed Hash Table for trackerless peer discovery.")

                                    AppSwitch {
                                        checked: SettingsController.dhtEnabled
                                        Accessible.name: qsTr("DHT")
                                        onToggled: SettingsController.setDhtEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("PEX")
                                    description: qsTr("Peer Exchange to discover peers from connected peers.")

                                    AppSwitch {
                                        checked: SettingsController.pexEnabled
                                        Accessible.name: qsTr("PEX")
                                        onToggled: SettingsController.setPexEnabled(checked)
                                    }
                                }

                                SettingsRow {
                                    title: qsTr("LSD")
                                    description: qsTr("Local Service Discovery for peers on your local network.")
                                    showDivider: false

                                    AppSwitch {
                                        checked: SettingsController.lsdEnabled
                                        Accessible.name: qsTr("LSD")
                                        onToggled: SettingsController.setLsdEnabled(checked)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
