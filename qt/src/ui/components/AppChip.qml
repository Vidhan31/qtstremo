pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.Button {
    id: appChipRoot

    property bool selected: false
    // Only selection controls (sort, season, filter-option chips) expose
    // checkable state as mutually exclusive radio buttons; link-action
    // chips stay plain buttons.
    property bool selectionControl: false
    property string accessibleName: ""
    property string accessibleDescription: ""
    property color labelColor: Theme.textSecondary
    property int labelPixelSize: Theme.fontCaption
    property bool showBorder: true

    implicitWidth: implicitContentWidth + leftPadding + rightPadding
    implicitHeight: Math.max(Theme.touchTargetMin, implicitContentHeight + topPadding + bottomPadding, Math.round(Theme.controlHeight
                                                                                                                  * 0.9))
    leftPadding: Theme.spaceMd
    rightPadding: Theme.spaceMd
    focusPolicy: Qt.StrongFocus
    Accessible.role: selectionControl ? Accessible.RadioButton : Accessible.Button
    Accessible.name: accessibleName.length > 0 ? accessibleName : text
    Accessible.description: accessibleDescription
    Accessible.checkable: selectionControl
    Accessible.checked: selectionControl && selected

    background: Rectangle {
        radius: Theme.radiusPill
        color: {
            if (!appChipRoot.enabled) {
                return Theme.overlay;
            }
            if (appChipRoot.selected) {
                return appChipRoot.hovered ? Theme.accentFillHover : Theme.accent;
            }
            return appChipRoot.down ? Theme.overlayPressed : (appChipRoot.hovered ? Theme.overlayHover : Theme.overlay);
        }
        // Selected state is also conveyed by font weight (below) and, in
        // high contrast, by a bright border — never by fill color alone.
        border.color: appChipRoot.visualFocus ? Theme.focusRingColor : (!appChipRoot.showBorder ? (Theme.highContrast
                                                                                                   && appChipRoot.enabled
                                                                                                   ? Theme.border :
                                                                                                     "transparent") : (
                                                                                                      !appChipRoot.enabled
                                                                                                      ? Theme.borderSubtle :
                                                                                                        (appChipRoot.selected
                                                                                                         ? (Theme.highContrast
                                                                                                            ? Theme.textPrimary :
                                                                                                              "transparent") :
                                                                                                           Theme.borderSubtle)))

        border.width: appChipRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
    }

    contentItem: Text {
        id: labelItem

        text: appChipRoot.text
        textFormat: Text.PlainText
        color: !appChipRoot.enabled ? Theme.textMuted : (appChipRoot.selected ? Theme.textOnAccent :
                                                                                appChipRoot.labelColor)

        font.family: Theme.fontFamily
        font.pixelSize: appChipRoot.labelPixelSize
        font.weight: appChipRoot.selected ? Font.DemiBold : Font.Medium
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
}
