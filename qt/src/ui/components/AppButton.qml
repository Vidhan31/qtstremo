pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.Button {
    id: appButtonRoot

    property string variant:
        "secondary" // "primary" | "secondary" | "ghost" | "overlay" | "facebook" | "reddit" | "x" | "apple" | "danger"
    property string iconName: ""
    property string trailingIconName: ""
    property bool theatre: false
    property int iconSize: theatre ? Theme.iconXl : Theme.iconMd
    property int fontPixelSize: theatre ? Theme.fontBodyLg : Theme.fontBody
    property bool busy: false
    property int buttonRadius: Theme.radiusMd
    property int horizontalAlignment: Qt.AlignHCenter
    // Optional overrides; default name is `text`, default description
    // is the busy announcement while `busy` is set.
    property string accessibleName: ""
    property string accessibleDescription: ""

    readonly property color resolvedFillColor: {
        if (!enabled) {
            // Dimmer glass tint + muted text reads as unavailable against
            // every enabled fill.
            return variant === "ghost" ? "transparent" : Theme.settingsCardBackground;
        }
        if (variant === "primary") {
            return down ? Theme.accentPressed : (hovered ? Theme.accentFillHover : Theme.accent);
        }
        if (variant === "facebook") {
            return down ? Theme.facebookBlue : (hovered ? Theme.facebookBlueHover : Theme.facebookBlue);
        }
        if (variant === "reddit") {
            return down ? Theme.redditOrange : (hovered ? Theme.redditOrangeHover : Theme.redditOrange);
        }
        if (variant === "apple") {
            return down ? Theme.appleFillPressed : (hovered ? Theme.appleFillHover : Theme.appleFill);
        }
        if (variant === "danger") {
            return down ? Theme.dangerFillPressed : (hovered ? Theme.dangerFillHover : Theme.dangerFill);
        }
        if (variant === "ghost") {
            return down ? Theme.overlayPressed : (hovered ? Theme.overlayHover : "transparent");
        }
        if (variant === "overlay") {
            return down ? Theme.overlayPressed : (hovered ? Theme.overlayHover : Theme.overlay);
        }
        return down ? Theme.overlayPressed : (hovered ? Theme.settingsControlHover : Theme.settingsControlBackground);
    }

    readonly property color resolvedTextColor: {
        if (!enabled) {
            return Theme.textMuted;
        }
        if (variant === "apple") {
            return Theme.textOnLight;
        }
        if (variant === "primary" || variant === "facebook" || variant === "reddit" || variant === "danger") {
            return Theme.textOnAccent;
        }
        return Theme.textPrimary;
    }

    readonly property color resolvedBorderColor: {
        if (visualFocus) {
            // The white focus ring is invisible on the apple variant's
            // white fill; use accent there instead.
            return variant === "apple" ? Theme.accent : Theme.focusRingColor;
        }
        if (variant === "ghost" || variant === "overlay" || variant === "primary" || variant === "facebook" || variant
                === "reddit" || variant === "apple" || variant === "danger") {
            return "transparent";
        }
        if (!Theme.highContrast) {
            return "transparent";
        }
        return hovered ? Theme.borderStrong : Theme.border;
    }

    implicitWidth: Math.max(implicitContentWidth + leftPadding + rightPadding, theatre ? 56 : 46)
    implicitHeight: theatre ? Theme.heroButtonHeight : Theme.controlHeightMin
    leftPadding: theatre ? Theme.spaceXl : Theme.spaceLg
    rightPadding: theatre ? Theme.spaceXl : Theme.spaceLg
    topPadding: Theme.spaceSm
    bottomPadding: Theme.spaceSm
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: accessibleName.length > 0 ? accessibleName : text
    Accessible.description: busy ? qsTr("Busy, please wait") : accessibleDescription

    background: Rectangle {
        radius: appButtonRoot.buttonRadius
        color: appButtonRoot.resolvedFillColor
        border.color: appButtonRoot.resolvedBorderColor
        border.width: appButtonRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth

        Behavior on color {
            enabled: !Theme.reducedMotion
            ColorAnimation {
                duration: Theme.animFast
            }
        }
    }

    contentItem: RowLayout {
        spacing: Theme.spaceSm

        Item {
            Layout.fillWidth: true
            visible: appButtonRoot.horizontalAlignment !== Qt.AlignLeft && (appButtonRoot.text.length > 0 || (
                                                                                appButtonRoot.iconName.length === 0
                                                                                && appButtonRoot.trailingIconName.length
                                                                                === 0))
        }

        AppIcon {
            visible: appButtonRoot.iconName.length > 0 && !appButtonRoot.busy
            iconName: appButtonRoot.iconName
            iconSize: appButtonRoot.iconSize
            tintColor: appButtonRoot.resolvedTextColor
            Layout.alignment: Qt.AlignVCenter
        }

        AppBusyIndicator {
            visible: appButtonRoot.busy
            implicitWidth: Theme.iconMd
            implicitHeight: Theme.iconMd
            Layout.alignment: Qt.AlignVCenter
            indicatorColor: appButtonRoot.resolvedTextColor
            accessibleLabel: ""
        }

        Text {
            visible: appButtonRoot.text.length > 0
            text: appButtonRoot.text
            color: appButtonRoot.resolvedTextColor
            font.family: Theme.fontFamily
            font.pixelSize: appButtonRoot.fontPixelSize
            font.weight: (appButtonRoot.variant === "primary" || appButtonRoot.theatre) ? Font.DemiBold : Font.Medium
            elide: Text.ElideRight
            horizontalAlignment: appButtonRoot.horizontalAlignment === Qt.AlignLeft ? Text.AlignLeft : Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            Layout.fillWidth: appButtonRoot.horizontalAlignment === Qt.AlignLeft
            Layout.alignment: Qt.AlignVCenter
        }

        AppIcon {
            visible: appButtonRoot.trailingIconName.length > 0 && !appButtonRoot.busy
            iconName: appButtonRoot.trailingIconName
            iconSize: appButtonRoot.iconSize
            tintColor: appButtonRoot.resolvedTextColor
            Layout.alignment: Qt.AlignVCenter
        }

        Item {
            Layout.fillWidth: true
            visible: appButtonRoot.horizontalAlignment !== Qt.AlignLeft && (appButtonRoot.text.length > 0 || (
                                                                                appButtonRoot.iconName.length === 0
                                                                                && appButtonRoot.trailingIconName.length
                                                                                === 0))
        }
    }
}
