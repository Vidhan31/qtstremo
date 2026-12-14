pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Button {
    id: appIconButtonRoot

    required property string iconName
    property int iconSize: 18
    property int buttonSize: 38
    property color iconColor: Theme.textPrimary
    property color fillColor: "transparent"
    property color hoverColor: Theme.overlayHover
    property color pressedColor: Theme.overlayPressed
    property int buttonRadius: Math.max(buttonSize, 36) / 2
    property string tooltipText: ""
    property string accessibleName: ""
    // When true the button is a toggle: it reports the CheckBox role
    // with checkable/checked bound to the Templates `checked` state.
    property bool toggleControl: false

    // Interactive hit area never drops below 36x36 logical pixels.
    implicitWidth: Math.max(buttonSize, 36)
    implicitHeight: Math.max(buttonSize, 36)
    focusPolicy: Qt.StrongFocus
    hoverEnabled: true
    Accessible.role: toggleControl ? Accessible.CheckBox : Accessible.Button
    Accessible.name: accessibleName.length > 0 ? accessibleName : (tooltipText.length > 0 ? tooltipText : iconName)
    Accessible.description: (accessibleName.length > 0 && tooltipText.length > 0 && accessibleName !== tooltipText) ? tooltipText :
                                                                                                                      ""
    Accessible.checkable: toggleControl
    Accessible.checked: toggleControl && checked

    // Templates ships ToolTip unstyled; render it here so every
    // tooltipText call site shows a label on hover *and* keyboard
    // focus, instead of only feeding the accessible name. Window
    // popup type shows the tooltip in its own top-level window, so
    // it is clamped to the screen instead of being cut off at the
    // app window edge (Item popups stay inside the parent window).
    // Size comes from TextMetrics, not implicit size: a window popup
    // is created before its content is laid out, so implicit size
    // reads zero at open and Wayland kills the app over a 0x0 window.
    property TextMetrics toolTipMetrics: TextMetrics {
        text: appToolTip.shownText
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        font.weight: Font.Medium
    }

    T.ToolTip {
        id: appToolTip

        readonly property string shownText: appIconButtonRoot.tooltipText.length > 0 ? appIconButtonRoot.tooltipText :
                                                                                       appIconButtonRoot.accessibleName

        text: shownText
        visible: shownText.length > 0 && appIconButtonRoot.enabled && (appIconButtonRoot.hovered
                                                                       || appIconButtonRoot.visualFocus)
        delay: 400
        timeout: 10000
        popupType: T.Popup.Window
        margins: 4
        width: appIconButtonRoot.toolTipMetrics.advanceWidth + leftPadding + rightPadding
        height: appIconButtonRoot.toolTipMetrics.height + topPadding + bottomPadding
        leftPadding: Theme.spaceMd
        rightPadding: Theme.spaceMd
        topPadding: Theme.spaceSm
        bottomPadding: Theme.spaceSm
        x: Math.round((appIconButtonRoot.width - width) / 2)
        y: appIconButtonRoot.height + 6

        // Same visual treatment as the combo popup and dialogs:
        // modal fill, strong border, medium radius.
        background: Rectangle {
            radius: Theme.radiusMd
            color: Theme.modalBackground
            border.color: Theme.borderStrong
            border.width: Theme.borderWidth
        }

        contentItem: Text {
            text: appToolTip.text
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            font.weight: Font.Medium
        }

        enter: Transition {
            NumberAnimation {
                property: "opacity"
                from: 0.0
                to: 1.0
                duration: Theme.animFast
                easing.type: Easing.OutCubic
            }
        }

        exit: Transition {
            NumberAnimation {
                property: "opacity"
                from: 1.0
                to: 0.0
                duration: Theme.animFast
                easing.type: Easing.OutCubic
            }
        }
    }

    background: Rectangle {
        radius: appIconButtonRoot.buttonRadius
        color: !appIconButtonRoot.enabled ? "transparent" : (appIconButtonRoot.down ? appIconButtonRoot.pressedColor : (
                                                                                          appIconButtonRoot.hovered
                                                                                          ? appIconButtonRoot.hoverColor :
                                                                                            appIconButtonRoot.fillColor))
        border.color: appIconButtonRoot.visualFocus ? Theme.focusRingColor : "transparent"
        border.width: appIconButtonRoot.visualFocus ? Theme.focusRingWidth : 0

        Behavior on color {
            enabled: !Theme.reducedMotion
            ColorAnimation {
                duration: Theme.animFast
            }
        }
    }

    contentItem: Item {
        AppIcon {
            anchors.centerIn: parent
            iconName: appIconButtonRoot.iconName
            iconSize: appIconButtonRoot.iconSize
            tintColor: appIconButtonRoot.enabled ? appIconButtonRoot.iconColor : Theme.textMuted
        }
    }
}
