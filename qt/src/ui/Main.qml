pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.ApplicationWindow {
    id: window

    readonly property bool startupPending: !BridgeClient.sessionReady || !AuthController.authReady
    readonly property bool workspaceActive: !startupPending && (AuthController.authenticated || AuthController.guest)
    // The cloud profile picker only ever shows for a signed-in account:
    // never for guests or while unauthenticated on the auth page.
    readonly property bool profilePickerActive: ProfilePickerController.open && AuthController.authenticated
    readonly property bool inPlayerRoute: workspaceActive && NavigationState.showPlayer
    property bool playerHudVisible: true
    property bool playerTitleBarActive: false
    property bool confirmedCloseWithDownloads: false
    readonly property bool overlayPlayerTitleBar: window.inPlayerRoute && SettingsController.customTitlebar
                                                  && window.visibility !== Window.FullScreen
    readonly property bool inDetailsRoute: workspaceActive && !inPlayerRoute && NavigationState.showDetails
    readonly property bool boardSpotlightFullBleed: workspaceActive && !inDetailsRoute && !inPlayerRoute
                                                    && NavigationState.activeTab === NavigationState.BoardTab && (
                                                        BoardController.hasSpotlight || (
                                                            BoardController.spotlightEnabled
                                                            && BoardController.spotlightLoading))

    onInPlayerRouteChanged: {
        window.playerHudVisible = true;
        if (!window.inPlayerRoute) {
            MpvPlayerController.stop();
        }
        MpvPlayerController.setActive(window.inPlayerRoute);
    }

    Connections {
        target: MpvPlayerController

        function onPlaybackStateChanged(): void {
            ProfilePickerController.setPlaybackActive(MpvPlayerController.playing);
        }

        function onCloseRequested(): void {
            if (window.inPlayerRoute) {
                NavigationState.back();
            }
        }
    }

    function routeAnnouncement(): string {
        if (NavigationState.showPlayer) {
            return qsTr("Player page");
        }
        if (NavigationState.showDetails) {
            return qsTr("Details page");
        }
        if (NavigationState.activeTab === NavigationState.BoardTab) {
            return qsTr("Board page");
        }
        if (NavigationState.activeTab === NavigationState.DiscoverTab) {
            return qsTr("Discover page");
        }
        if (NavigationState.activeTab === NavigationState.LibraryTab) {
            return qsTr("Library page");
        }
        if (NavigationState.activeTab === NavigationState.CalendarTab) {
            return qsTr("Calendar page");
        }
        if (NavigationState.activeTab === NavigationState.AddonsTab) {
            return qsTr("Addons page");
        }
        if (NavigationState.activeTab === NavigationState.DownloadsTab) {
            return qsTr("Downloads page");
        }
        if (NavigationState.activeTab === NavigationState.SearchTab) {
            return qsTr("Search page");
        }
        if (NavigationState.activeTab === NavigationState.SettingsTab) {
            return qsTr("Settings page");
        }
        return qsTr("%1 page").arg(window.unportedTabTitle);
    }

    Connections {
        target: NavigationState

        function onStateChanged(): void {
            if (window.workspaceActive) {
                A11y.say(window.contentItem, window.routeAnnouncement(), false);
            }
        }
    }

    Connections {
        target: ProfilePickerController

        function onStateChanged(): void {
            if (ProfilePickerController.locked) {
                addonDetailsDialog.close();
                ContentSettingsController.close();
            }
        }
    }

    readonly property bool inUnportedTab: workspaceActive && !NavigationState.showDetails &&
                                          !NavigationState.showPlayer && NavigationState.activeTab
                                          !== NavigationState.BoardTab && NavigationState.activeTab
                                          !== NavigationState.DiscoverTab && NavigationState.activeTab
                                          !== NavigationState.LibraryTab && NavigationState.activeTab
                                          !== NavigationState.AddonsTab && NavigationState.activeTab
                                          !== NavigationState.DownloadsTab && NavigationState.activeTab
                                          !== NavigationState.CalendarTab && NavigationState.activeTab
                                          !== NavigationState.SearchTab && NavigationState.activeTab
                                          !== NavigationState.SettingsTab

    readonly property string unportedTabTitle: qsTr("Coming Soon")

    readonly property string unportedTabIcon: "discover-outline"

    width: 1280
    height: 800
    minimumWidth: 920
    minimumHeight: 620
    visible: true
    flags: SettingsController.customTitlebar ? (Qt.Window | Qt.FramelessWindowHint | Qt.WindowMinimizeButtonHint
                                                | Qt.WindowMaximizeButtonHint | Qt.WindowSystemMenuHint) : Qt.Window
    color: window.inPlayerRoute ? Theme.playerBackdrop : Theme.background
    title: qsTr("Stremio")

    header: CustomTitleBar {
        objectName: "customTitleBar"
        targetWindow: window
        showBrand: !window.workspaceActive || window.inDetailsRoute || window.inPlayerRoute
        fillColor: window.inPlayerRoute ? Theme.scrim : "transparent"
        visible: SettingsController.customTitlebar && window.visibility !== Window.FullScreen && !window.inPlayerRoute
        height: visible ? Theme.titleBarHeight : 0
    }

    // Subtle deep-indigo gradient backdrop matching official Stremio; lives on
    // ApplicationWindow.background so it flows seamlessly behind the titlebar.
    background: Rectangle {
        visible: !window.inPlayerRoute
        Accessible.ignored: true

        gradient: Gradient {
            GradientStop {
                position: 0.0
                color: Theme.highContrast ? Theme.background : Theme.backgroundGlow
            }
            GradientStop {
                position: 0.45
                color: window.inPlayerRoute ? Theme.playerBackdrop : Theme.background
            }
            GradientStop {
                position: 1.0
                color: window.inPlayerRoute ? Theme.playerBackdrop : Theme.background
            }
        }
    }

    // RTL mirroring for the whole shell (no-op under LTR)
    contentItem.LayoutMirroring.enabled: ThemeHelper.systemRightToLeft
    contentItem.LayoutMirroring.childrenInherit: true

    readonly property bool modalOverlayOpen: A11y.openModalCount > 0 || window.profilePickerActive
                                             || addonDetailsDialog.opened || ContentSettingsController.dialogOpen

    Shortcut {
        sequences: [StandardKey.Find]
        enabled: window.workspaceActive && !window.inDetailsRoute && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: topBar.focusSearch()
    }

    Shortcut {
        sequences: ThemeHelper.systemRightToLeft ? ["Alt+Right"] : ["Alt+Left"]
        enabled: window.workspaceActive && !window.modalOverlayOpen
        onActivated: NavigationState.back()
    }

    Shortcut {
        sequences: ThemeHelper.systemRightToLeft ? ["Alt+Left"] : ["Alt+Right"]
        enabled: window.workspaceActive && !window.modalOverlayOpen
        onActivated: NavigationState.forward()
    }

    Shortcut {
        sequences: ["F1"]
        enabled: window.workspaceActive && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: NavigationState.selectTab(NavigationState.BoardTab)
    }

    Shortcut {
        sequences: ["F2"]
        enabled: window.workspaceActive && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: NavigationState.selectTab(NavigationState.DiscoverTab)
    }

    Shortcut {
        sequences: ["F3"]
        enabled: window.workspaceActive && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: NavigationState.selectTab(NavigationState.LibraryTab)
    }

    Shortcut {
        sequences: ["F4"]
        enabled: window.workspaceActive && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: NavigationState.selectTab(NavigationState.CalendarTab)
    }

    Shortcut {
        sequences: [StandardKey.Preferences]
        enabled: window.workspaceActive && !window.inPlayerRoute && !window.modalOverlayOpen
        onActivated: NavigationState.selectTab(NavigationState.SettingsTab)
    }

    Shortcut {
        sequences: ["F11"]
        onActivated: {
            window.visibility = (window.visibility === Window.FullScreen) ? Window.Windowed : Window.FullScreen;
        }
    }

    Shortcut {
        sequences: ["Escape"]
        enabled: SettingsController.escExitFullscreen && window.visibility === Window.FullScreen &&
                 !window.modalOverlayOpen && !window.inPlayerRoute
        onActivated: window.visibility = Window.Windowed
    }

    Shortcut {
        sequences: [StandardKey.ZoomOut]
        enabled: window.workspaceActive
        onActivated: SettingsController.stepInterfaceScale(-1)
    }

    Shortcut {
        sequences: [StandardKey.ZoomIn, "Ctrl+="]
        enabled: window.workspaceActive
        onActivated: SettingsController.stepInterfaceScale(1)
    }

    Shortcut {
        sequences: ["Ctrl+0"]
        enabled: window.workspaceActive
        onActivated: SettingsController.stepInterfaceScale(0)
    }

    Component.onCompleted: {
        BridgeClient.startSession();
    }

    onClosing: close => {
        if (!window.confirmedCloseWithDownloads && DownloadsController.activeTransferCount() > 0) {
            close.accepted = false;
            closeDownloadsDialog.open();
            return;
        }
        Qt.quit();
    }

    onActiveChanged: {
        if (window.active && BridgeClient.sessionReady) {
            BridgeClient.dispatchFocusSync();
        }
    }

    Connections {
        target: BridgeClient

        function onSessionStateChanged(): void {
            if (BridgeClient.sessionReady && window.active) {
                BridgeClient.dispatchFocusSync();
            }
        }
    }

    // Instantiated only while startup is pending so its bindings and
    // connections cost nothing once the session is up.
    Loader {
        anchors.fill: parent
        active: window.startupPending
        enabled: !window.profilePickerActive

        sourceComponent: Component {
            StartupSplashPage {
                objectName: "startupSplashPage"
                anchors.fill: parent
                enabled: !window.profilePickerActive
            }
        }
    }

    AuthPage {
        objectName: "authPage"
        anchors.fill: parent
        visible: !window.startupPending && !AuthController.authenticated && !AuthController.guest
        enabled: !window.profilePickerActive
        Accessible.ignored: !visible
    }

    // Main authenticated shell (Board, Discover, Search, Details, unported tabs)
    Item {
        objectName: "workspaceRow"
        anchors.fill: parent
        visible: window.workspaceActive && !window.inPlayerRoute
        enabled: !window.profilePickerActive
        Accessible.ignored: !visible

        NavRail {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            z: 3
            visible: !window.inDetailsRoute
        }

        BoardPage {
            id: boardPage

            anchors.fill: parent
            anchors.topMargin: window.boardSpotlightFullBleed ? 0 : Theme.topBarHeight
            railInset: window.inDetailsRoute ? 0 : Theme.railWidth
            hostHeight: window.height
            hostExpanded: window.visibility === Window.FullScreen || window.visibility === Window.Maximized
                          || window.height >= 860
            visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.BoardTab
            Accessible.ignored: !visible
        }

        DetailsPage {
            anchors.fill: parent
            visible: window.inDetailsRoute
            Accessible.ignored: !visible
        }

        Item {
            anchors.fill: parent
            anchors.leftMargin: window.inDetailsRoute ? 0 : Theme.railWidth
            anchors.topMargin: Theme.topBarHeight

            DiscoverPage {
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.DiscoverTab
                Accessible.ignored: !visible
            }

            LibraryPage {
                objectName: "libraryPage"
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.LibraryTab
                Accessible.ignored: !visible
            }

            AddonsPage {
                objectName: "addonsPage"
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.AddonsTab
                Accessible.ignored: !visible
            }

            DownloadsPage {
                objectName: "downloadsPage"
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.DownloadsTab
                Accessible.ignored: !visible
            }

            CalendarPage {
                objectName: "calendarPage"
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.CalendarTab
                Accessible.ignored: !visible
            }

            SearchPage {
                anchors.fill: parent
                visible: !window.inDetailsRoute && NavigationState.activeTab === NavigationState.SearchTab
                Accessible.ignored: !visible
            }

            SettingsPage {
                anchors.fill: parent
                visible: window.workspaceActive && !window.inDetailsRoute && NavigationState.activeTab
                         === NavigationState.SettingsTab
                Accessible.ignored: !visible
            }

            PlaceholderTabPage {
                anchors.fill: parent
                visible: window.inUnportedTab
                Accessible.ignored: !visible
                sectionTitle: window.unportedTabTitle
                iconName: window.unportedTabIcon
            }
        }

        TopBar {
            id: topBar

            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            leftInset: window.inDetailsRoute ? 0 : Theme.railWidth
            z: 2
            showSearchBar: !window.inDetailsRoute
            isFullscreen: window.visibility === Window.FullScreen
            scrimActive: window.boardSpotlightFullBleed && boardPage.scrolledPastHero
            onFullscreenToggleRequested: {
                window.visibility = (window.visibility === Window.FullScreen) ? Window.Windowed : Window.FullScreen;
            }
            onQuitRequested: window.close()
        }
    }

    // Plain transparent Under-QML player route outside scroll/blur/radius containers;
    // the opaque #000000 window backbuffer sits behind libmpv video.
    Loader {
        anchors.fill: parent
        active: window.inPlayerRoute

        sourceComponent: Component {
            PlayerPage {
                anchors.fill: parent
                enabled: !window.profilePickerActive
                isFullscreen: window.visibility === Window.FullScreen
                titleBarInset: window.overlayPlayerTitleBar ? Theme.titleBarHeight : 0
                externalInteractionActive: window.overlayPlayerTitleBar && window.playerTitleBarActive
                onControlsVisibleChanged: window.playerHudVisible = controlsVisible
                onFullscreenToggleRequested: {
                    window.visibility = (window.visibility === Window.FullScreen) ? Window.Windowed : Window.FullScreen;
                }
            }
        }
    }

    // Overlaid custom titlebar in windowed player mode so toggling playerHudVisible
    // never resizes contentItem or shifts the HUD relative to the Under-QML video.
    Loader {
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        z: 50
        active: window.overlayPlayerTitleBar && window.playerHudVisible

        sourceComponent: Component {
            CustomTitleBar {
                objectName: "playerCustomTitleBar"
                targetWindow: window
                showBrand: true
                fillColor: "transparent"
                height: Theme.titleBarHeight
                onInteractionActiveChanged: window.playerTitleBarActive = interactionActive
                Component.onCompleted: window.playerTitleBarActive = interactionActive
                Component.onDestruction: window.playerTitleBarActive = false
            }
        }
    }

    // Post-login / in-session cloud profile switcher (opened from the
    // top bar, or automatically when signed in with multiple profiles)
    ProfilePickerView {
        anchors.fill: parent
        canDismiss: BridgeClient.sessionReady && AuthController.authenticated && !ProfilePickerController.locked
    }

    AddonDetailsDialog {
        id: addonDetailsDialog
    }

    // Catalog customization dialog: instantiated only while open so the
    // closed state costs no scene-graph resources.
    Loader {
        anchors.fill: parent
        active: ContentSettingsController.dialogOpen
        sourceComponent: Component {
            CatalogCustomizationDialog {}
        }
    }

    // Global error / status banner overlay
    Item {
        id: bannerOverlay

        anchors.fill: parent
        z: 100
        enabled: !window.profilePickerActive

        AppBanner {
            x: Theme.spaceXl
            y: Math.max(Theme.spaceXl, bannerOverlay.height - height - Theme.spaceXl)
            width: Math.max(0, bannerOverlay.width - Theme.spaceXl * 2)
            message: BridgeClient.globalError.length > 0 ? BridgeClient.globalError : (
                                                               AuthController.dataExportMessage.length > 0
                                                               ? AuthController.dataExportMessage :
                                                                 DownloadsController.toastMessage)
            severity: BridgeClient.globalError.length > 0 ? "error" : (AuthController.dataExportMessage.length > 0
                                                                       ? "info" : (DownloadsController.toastIsError
                                                                                   ? "error" : "info"))
            primaryActionLabel: BridgeClient.globalError.length === 0 && AuthController.dataExportMessage.length === 0
                                && DownloadsController.toastCanUndo ? qsTr("Undo") : ""
            onPrimaryActionTriggered: {
                if (BridgeClient.globalError.length === 0 && AuthController.dataExportMessage.length === 0) {
                    DownloadsController.undoToast();
                }
            }
            onDismissed: {
                if (BridgeClient.globalError.length > 0) {
                    BridgeClient.clearGlobalError();
                } else if (AuthController.dataExportMessage.length > 0) {
                    AuthController.clearDataExportMessage();
                } else {
                    DownloadsController.dismissToast();
                }
            }
        }
    }

    // Active-downloads close confirmation dialog
    DialogShell {
        id: closeDownloadsDialog

        parent: window.contentItem
        anchors.centerIn: parent
        width: Math.min(window.width - Theme.spaceXl * 2, Theme.dialogWidthMd)
        padding: Theme.spaceLg
        titleText: qsTr("Downloads in progress")
        firstFocusItem: closeCancelButton
        firstTrapItem: closeCancelButton
        lastTrapItem: closeQuitButton

        background: Rectangle {
            radius: Theme.radiusLg
            color: Theme.surface
            border.color: Theme.borderSubtle
            border.width: Theme.borderWidth
        }

        contentItem: ColumnLayout {
            spacing: Theme.spaceMd
            Accessible.role: Accessible.Dialog
            Accessible.name: closeDownloadsDialog.titleText

            Text {
                Layout.fillWidth: true
                text: closeDownloadsDialog.titleText
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }

            Text {
                Layout.fillWidth: true
                text: qsTr(
                          "Active downloads will pause if you quit. You can minimize Stremio to keep downloading in the background.")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                wrapMode: Text.WordWrap
                Accessible.role: Accessible.StaticText
                Accessible.name: text
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    id: closeCancelButton

                    variant: "secondary"
                    text: qsTr("Cancel")
                    KeyNavigation.tab: closeMinimizeButton
                    onClicked: closeDownloadsDialog.close()
                }

                AppButton {
                    id: closeMinimizeButton

                    variant: "secondary"
                    text: qsTr("Minimize")
                    KeyNavigation.backtab: closeCancelButton
                    KeyNavigation.tab: closeQuitButton
                    onClicked: {
                        closeDownloadsDialog.close();
                        window.showMinimized();
                    }
                }

                AppButton {
                    id: closeQuitButton

                    variant: "primary"
                    text: qsTr("Pause and quit")
                    KeyNavigation.backtab: closeMinimizeButton
                    onClicked: {
                        closeDownloadsDialog.close();
                        DownloadsController.pauseAll();
                        window.confirmedCloseWithDownloads = true;
                        window.close();
                    }
                }
            }
        }
    }

    WindowResizeHandles {
        anchors.fill: parent
        targetWindow: window
        visible: SettingsController.customTitlebar && window.visibility === Window.Windowed
        z: 200
    }
}
