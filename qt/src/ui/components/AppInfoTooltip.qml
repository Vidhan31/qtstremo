pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

// Small accessible info icon button displaying a plain-English explanation
// tooltip on hover or keyboard focus. Uses TextMetrics for explicit non-zero
// window popup bounds so Wayland never aborts on a 0x0 tooltip surface.
T.AbstractButton {
    id: infoRoot

    property string tooltipText: ""
    property string labelName: qsTr("More information")
    property int iconSize: Theme.iconSm
    readonly property int maxTooltipTextWidth: Math.round(280 * Theme.uiScale)

    implicitWidth: Math.max(iconSize + Theme.spaceXs * 2, Math.round(24 * Theme.uiScale))
    implicitHeight: Math.max(iconSize + Theme.spaceXs * 2, Math.round(24 * Theme.uiScale))
    visible: tooltipText.length > 0
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: labelName
    Accessible.description: tooltipText

    TextMetrics {
        id: tipMetrics

        text: infoRoot.tooltipText
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
    }

    T.ToolTip {
        id: infoTip

        readonly property real contentWidthEstimate: Math.max(120, Math.min(infoRoot.maxTooltipTextWidth, tipMetrics.advanceWidth
                                                                            + 6))

        text: infoRoot.tooltipText
        visible: infoRoot.tooltipText.length > 0 && infoRoot.enabled && (infoRoot.hovered || infoRoot.visualFocus)
        delay: 250
        timeout: 15000
        popupType: T.Popup.Window
        margins: 6
        leftPadding: Theme.spaceMd
        rightPadding: Theme.spaceMd
        topPadding: Theme.spaceSm
        bottomPadding: Theme.spaceSm
        width: Math.max(140, contentWidthEstimate + leftPadding + rightPadding)
        height: Math.max(32, tipContent.implicitHeight + topPadding + bottomPadding)
        x: Math.round((infoRoot.width - width) / 2)
        y: infoRoot.height + 6

        background: PopupPanel {}

        contentItem: Text {
            id: tipContent

            width: infoTip.contentWidthEstimate
            text: infoTip.text
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            lineHeight: Theme.lineHeightBody
            wrapMode: Text.WordWrap
        }
    }

    background: Rectangle {
        radius: Theme.radiusPill
        color: infoRoot.hovered || infoRoot.visualFocus ? Theme.overlayHover : "transparent"
        border.color: infoRoot.visualFocus ? Theme.focusRingColor : "transparent"
        border.width: infoRoot.visualFocus ? Theme.focusRingWidth : 0
    }

    contentItem: Item {
        AppIcon {
            anchors.centerIn: parent
            iconName: "info"
            iconSize: infoRoot.iconSize
            tintColor: infoRoot.hovered || infoRoot.visualFocus ? Theme.accentBright : Theme.textMuted
        }
    }
}
