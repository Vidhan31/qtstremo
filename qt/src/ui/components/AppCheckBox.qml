pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.CheckBox {
    id: appCheckBoxRoot

    property string linkText: ""
    // Complete-sentence name for screen readers when the visible label
    // is split into text + linkText fragments (translation-safe).
    property string fullLabel: ""
    property string accessibleDescription: ""

    signal linkClicked

    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.CheckBox
    Accessible.name: fullLabel.length > 0 ? fullLabel : (linkText.length > 0 ? (text + " " + linkText) : text)
    Accessible.description: accessibleDescription
    Accessible.checkable: true
    Accessible.checked: checked

    implicitHeight: Math.max(Theme.touchTargetMin, implicitIndicatorHeight, implicitContentHeight)
    implicitWidth: implicitIndicatorWidth + spacing + implicitContentWidth
    spacing: Theme.spaceSm
    leftPadding: implicitIndicatorWidth + spacing

    indicator: Rectangle {
        implicitWidth: Math.max(19, Math.round(21 * Theme.uiScale))
        implicitHeight: Math.max(19, Math.round(21 * Theme.uiScale))
        y: appCheckBoxRoot.height / 2 - height / 2
        radius: Theme.radiusSm
        color: !appCheckBoxRoot.enabled ? Theme.surface : (appCheckBoxRoot.checked ? Theme.accent :
                                                                                     Theme.controlBackground)
        border.color: appCheckBoxRoot.visualFocus ? Theme.focusRingColor : (appCheckBoxRoot.checked ? Theme.accent :
                                                                                                      Theme.borderStrong)

        border.width: appCheckBoxRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

        AppIcon {
            anchors.centerIn: parent
            visible: appCheckBoxRoot.checked
            iconName: "checkmark"
            iconSize: Theme.iconXs
            tintColor: Theme.textOnAccent
        }
    }

    contentItem: RowLayout {
        id: contentRow

        spacing: Theme.spaceXxs

        Text {
            text: appCheckBoxRoot.text
            color: appCheckBoxRoot.enabled ? Theme.textSecondary : Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            verticalAlignment: Text.AlignVCenter
            wrapMode: Text.WordWrap
        }

        T.Button {
            id: linkBtn

            visible: appCheckBoxRoot.linkText.length > 0
            text: appCheckBoxRoot.linkText
            focusPolicy: Qt.StrongFocus
            padding: 2
            implicitHeight: Math.max(24, implicitContentHeight + topPadding + bottomPadding)
            Accessible.role: Accessible.Link
            Accessible.name: appCheckBoxRoot.linkText
            onClicked: appCheckBoxRoot.linkClicked()

            background: Rectangle {
                color: "transparent"
                radius: 3
                border.color: linkBtn.visualFocus ? Theme.focusRingColor : "transparent"
                border.width: linkBtn.visualFocus ? Theme.focusRingWidth : 0
            }

            contentItem: RowLayout {
                spacing: Theme.spaceXxs

                Text {
                    text: linkBtn.text
                    color: Theme.accentHover
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
                    font.underline: true
                    verticalAlignment: Text.AlignVCenter
                }

                AppIcon {
                    iconName: "external-link"
                    iconSize: Theme.iconXs
                    tintColor: Theme.accentHover
                    Layout.alignment: Qt.AlignVCenter
                }
            }
        }
    }
}
