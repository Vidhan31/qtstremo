pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: navRailRoot

    implicitWidth: Theme.railWidth
    color: Theme.highContrast ? Theme.railBackground : "transparent"
    border.color: Theme.borderSubtle
    border.width: Theme.highContrast ? Theme.borderWidth : 0
    Accessible.role: Accessible.PageTabList

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: Theme.spaceMd
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceXl

        T.Button {
            id: logoButton

            implicitWidth: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
            implicitHeight: Math.max(Theme.touchTargetMin, Math.round(54 * Theme.uiScale))
            Layout.alignment: Qt.AlignHCenter
            Layout.bottomMargin: Theme.spaceSm
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.Button
            Accessible.name: qsTr("Home")
            KeyNavigation.down: boardButton
            KeyNavigation.up: settingsButton
            onClicked: NavigationState.selectTab(NavigationState.BoardTab)

            background: Rectangle {
                radius: Theme.radiusMd
                color: logoButton.hovered ? Theme.overlayHover : "transparent"
                border.color: logoButton.visualFocus ? Theme.focusRingColor : "transparent"
                border.width: logoButton.visualFocus ? Theme.focusRingWidth : 0
            }

            contentItem: Item {
                Image {
                    anchors.centerIn: parent
                    width: Math.round(33 * Theme.uiScale)
                    height: Math.round(33 * Theme.uiScale)
                    sourceSize.width: 64
                    sourceSize.height: 64
                    fillMode: Image.PreserveAspectFit
                    source: "qrc:/qt/qml/Stremio/assets/images/stremio-logo.svg"
                    Accessible.ignored: true
                }
            }
        }

        NavRailButton {
            id: boardButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.BoardTab
            activeIcon: "home"
            inactiveIcon: "home-outline"
            label: qsTr("Board")
            KeyNavigation.up: logoButton
            KeyNavigation.down: discoverButton
        }

        NavRailButton {
            id: discoverButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.DiscoverTab
            activeIcon: "discover"
            inactiveIcon: "discover-outline"
            label: qsTr("Discover")
            KeyNavigation.up: boardButton
            KeyNavigation.down: libraryButton
        }

        NavRailButton {
            id: libraryButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.LibraryTab
            activeIcon: "library"
            inactiveIcon: "library-outline"
            label: qsTr("Library")
            KeyNavigation.up: discoverButton
            KeyNavigation.down: calendarButton
        }

        NavRailButton {
            id: calendarButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.CalendarTab
            activeIcon: "calendar"
            inactiveIcon: "calendar-outline"
            label: qsTr("Calendar")
            KeyNavigation.up: libraryButton
            KeyNavigation.down: addonsButton
        }

        NavRailButton {
            id: addonsButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.AddonsTab
            activeIcon: "addons"
            inactiveIcon: "addons-outline"
            label: qsTr("Addons")
            KeyNavigation.up: calendarButton
            KeyNavigation.down: downloadsButton
        }

        NavRailButton {
            id: downloadsButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.DownloadsTab
            activeIcon: "download"
            inactiveIcon: "download"
            label: qsTr("Downloads")
            badgeCount: DownloadsController.activeCount
            KeyNavigation.up: addonsButton
            KeyNavigation.down: settingsButton
        }

        NavRailButton {
            id: settingsButton

            Layout.alignment: Qt.AlignHCenter
            tabIndex: NavigationState.SettingsTab
            activeIcon: "settings"
            inactiveIcon: "settings-outline"
            label: qsTr("Settings")
            KeyNavigation.up: downloadsButton
            KeyNavigation.down: logoButton
        }

        Item {
            Layout.fillHeight: true
        }
    }
}
