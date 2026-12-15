pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

Item {
    id: placeholderTabPageRoot

    required property string sectionTitle
    required property string iconName
    readonly property Item pageHeading: sectionTitleText

    onVisibleChanged: {
        if (visible) {
            A11y.say(placeholderTabPageRoot, qsTr("%1 page").arg(placeholderTabPageRoot.sectionTitle), false);
            sectionTitleText.forceActiveFocus();
        }
    }

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(placeholderTabPageRoot.width - Theme.spaceXl * 2, Math.round(420 * Theme.uiScale))
        spacing: Theme.spaceLg

        Rectangle {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 68
            Layout.preferredHeight: 68
            radius: width / 2
            color: Theme.surface
            border.color: Theme.border
            border.width: Theme.borderWidth

            AppIcon {
                anchors.centerIn: parent
                iconName: placeholderTabPageRoot.iconName
                iconSize: Theme.icon3xl
                tintColor: Theme.accentHover
            }
        }

        Text {
            id: sectionTitleText

            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: placeholderTabPageRoot.sectionTitle
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontH1
            font.weight: Font.DemiBold
            font.underline: sectionTitleText.activeFocus
            Accessible.role: Accessible.Heading
            focus: true
        }

        Text {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: qsTr(
                      "This section is scheduled for an upcoming Qt QML iteration. Board, Discover, Search, Details, and Authentication are live.")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            wrapMode: Text.WordWrap
        }

        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: Theme.spaceMd

            AppButton {
                variant: "primary"
                text: qsTr("Go to Board")
                onClicked: NavigationState.selectTab(NavigationState.BoardTab)
            }

            AppButton {
                variant: "secondary"
                text: qsTr("Discover")
                onClicked: NavigationState.selectTab(NavigationState.DiscoverTab)
            }

            AppButton {
                visible: NavigationState.activeTab === NavigationState.SettingsTab
                variant: "ghost"
                text: AuthController.authenticated ? qsTr("Sign out") : qsTr("Sign in")
                onClicked: AuthController.logout()
            }
        }
    }
}
