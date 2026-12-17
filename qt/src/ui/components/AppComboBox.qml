pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.ComboBox {
    id: appComboBoxRoot

    property string prefixText: ""
    property string accessibleDescription: ""

    readonly property int popupPadding: Theme.spaceSm
    readonly property int popupOuterMargin: Theme.spaceXs
    readonly property int itemHorizontalPadding: Theme.spaceSm
    readonly property int popupMinWidth: Math.round(160 * Theme.uiScale)

    implicitWidth: Math.max(popupMinWidth, implicitContentWidth + leftPadding + rightPadding)
    implicitHeight: Theme.controlHeightMin
    leftPadding: Theme.spaceLg
    rightPadding: Theme.spaceMd
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.ComboBox
    Accessible.name: prefixText.length > 0 ? qsTr("%1: %2").arg(prefixText).arg(currentText) : currentText
    Accessible.description: accessibleDescription
    Accessible.expandable: true
    Accessible.expanded: popup.visible
    // AT-SPI exposes no keyboard for the popup, so without a press
    // action assistive-tech users (and automation) cannot open the
    // list at all; toggling the popup is the combo's press semantics.
    Accessible.onPressAction: appComboBoxRoot.popup.visible ? appComboBoxRoot.popup.close() : appComboBoxRoot.popup.open(
                                                                  )

    background: Rectangle {
        radius: Theme.radiusPill
        color: {
            if (!appComboBoxRoot.enabled) {
                return Theme.overlay;
            }
            if (appComboBoxRoot.down || appComboBoxRoot.popup.visible || appComboBoxRoot.hovered) {
                return Theme.settingsControlHover;
            }
            return Theme.settingsControlBackground;
        }

        border.color: {
            if (appComboBoxRoot.visualFocus) {
                return Theme.focusRingColor;
            }
            if (!Theme.highContrast) {
                return "transparent";
            }
            if (!appComboBoxRoot.enabled) {
                return Theme.borderSubtle;
            }
            return appComboBoxRoot.hovered || appComboBoxRoot.popup.visible ? Theme.borderStrong : Theme.border;
        }

        border.width: appComboBoxRoot.visualFocus ? Theme.focusRingWidth : (!Theme.highContrast ? 0 : Theme.borderWidth)
    }

    contentItem: RowLayout {
        id: triggerRow

        spacing: Theme.spaceSm

        Text {
            Layout.fillWidth: true
            text: appComboBoxRoot.prefixText.length > 0 ? qsTr("%1: %2").arg(appComboBoxRoot.prefixText).arg(
                                                              appComboBoxRoot.displayText) : appComboBoxRoot.displayText
            color: appComboBoxRoot.enabled ? Theme.textPrimary : Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            font.weight: Font.Normal
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }

        AppIcon {
            iconName: appComboBoxRoot.popup.visible ? "chevron-up" : "chevron-down"
            iconSize: Theme.iconSm
            tintColor: !appComboBoxRoot.enabled ? Theme.textMuted : (appComboBoxRoot.popup.visible ? Theme.textPrimary :
                                                                                                     Theme.textSecondary)
            Layout.alignment: Qt.AlignVCenter
        }
    }

    delegate: T.ItemDelegate {
        id: comboDelegate

        required property string modelData
        required property int index
        readonly property bool selected: appComboBoxRoot.currentIndex === comboDelegate.index

        width: ListView.view ? ListView.view.width : 0
        implicitHeight: Theme.controlHeightMin
        leftPadding: appComboBoxRoot.itemHorizontalPadding
        rightPadding: appComboBoxRoot.itemHorizontalPadding
        topPadding: 0
        bottomPadding: 0
        highlighted: appComboBoxRoot.highlightedIndex === index
        hoverEnabled: true
        Accessible.role: Accessible.ListItem
        Accessible.name: modelData
        Accessible.selected: appComboBoxRoot.currentIndex === index
        Accessible.description: appComboBoxRoot.currentIndex === index ? qsTr("Selected") : ""
        // List items expose no actions by default, so activating via
        // assistive tech must go through the delegate's own click,
        // which lets the combo set currentIndex and emit `activated`
        // itself. Assigning currentIndex here in JS would destroy
        // the caller's binding (e.g. AddonsPage's to the active
        // source), leaving the combo stuck after a profile switch.
        Accessible.onPressAction: comboDelegate.click()

        background: Rectangle {
            radius: Theme.radiusMd
            color: {
                if (comboDelegate.down) {
                    return Theme.overlayPressed;
                }
                if (comboDelegate.selected) {
                    return Theme.accentSoft;
                }
                if (comboDelegate.highlighted || comboDelegate.hovered) {
                    return Theme.overlayHover;
                }
                return "transparent";
            }
            // Keep the keyboard cursor visible without drawing a hover
            // border around mouse-hovered rows.
            border.color: !comboDelegate.selected && comboDelegate.highlighted && (appComboBoxRoot.visualFocus
                                                                                   || Theme.highContrast)
                          ? Theme.popupBorder : "transparent"
            border.width: !comboDelegate.selected && comboDelegate.highlighted && (appComboBoxRoot.visualFocus
                                                                                   || Theme.highContrast)
                          ? Theme.borderWidth : 0
        }

        contentItem: RowLayout {
            spacing: Theme.spaceSm

            Text {
                Layout.fillWidth: true
                text: comboDelegate.modelData
                textFormat: Text.PlainText
                color: !appComboBoxRoot.enabled ? Theme.textMuted : (comboDelegate.selected || comboDelegate.highlighted
                                                                     || comboDelegate.hovered ? Theme.textPrimary :
                                                                                                Theme.textSecondary)
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: comboDelegate.selected ? Font.DemiBold : Font.Normal
                elide: Text.ElideRight
                verticalAlignment: Text.AlignVCenter
            }

            AppIcon {
                visible: comboDelegate.selected
                iconName: "checkmark"
                iconSize: Theme.iconSm
                tintColor: Theme.accentBright
                Layout.alignment: Qt.AlignVCenter
            }
        }
    }

    popup: T.Popup {
        id: comboPopup

        readonly property int windowWidth: contentItem.Window.width
        readonly property int windowHeight: contentItem.Window.height
        readonly property int outerMargin: appComboBoxRoot.popupOuterMargin
        readonly property int verticalGap: Theme.spaceXs
        readonly property int contentPreferredHeight: contentItem.implicitHeight + appComboBoxRoot.popupPadding * 2
        // mapToItem() is not reactive, so these read visible/window geometry
        // explicitly and recompute whenever the popup opens or resizes.
        readonly property real availableBelow: {
            if (!comboPopup.visible) {
                return comboPopup.windowHeight;
            }
            const point = appComboBoxRoot.mapToItem(null, 0, 0);
            return Math.max(0, comboPopup.windowHeight - comboPopup.outerMargin - (point.y + appComboBoxRoot.height
                                                                                   + comboPopup.verticalGap));
        }
        readonly property real availableAbove: {
            if (!comboPopup.visible) {
                return comboPopup.windowHeight;
            }
            const point = appComboBoxRoot.mapToItem(null, 0, 0);
            return Math.max(0, point.y - comboPopup.outerMargin - comboPopup.verticalGap);
        }
        readonly property bool openAbove: contentPreferredHeight > availableBelow && (contentPreferredHeight
                                                                                      <= availableAbove
                                                                                      || availableAbove
                                                                                      > availableBelow)
        readonly property real usableHeight: openAbove ? availableAbove : availableBelow
        readonly property int maxPopupHeight: Math.round(360 * Theme.uiScale)

        // Stays an item popup like Qt's own combo style (a window
        // popup breaks click-to-open: the opening click lands
        // outside the popup window and closes it). margins keep it
        // fully inside the window instead of clipped at the edge,
        // and height/width are clamped to the window.
        width: Math.max(0, Math.min(Math.max(appComboBoxRoot.width, appComboBoxRoot.popupMinWidth), Math.max(0,
                                                                                                             windowWidth
                                                                                                             - outerMargin
                                                                                                             * 2)))
        height: Math.max(0, Math.min(contentPreferredHeight, maxPopupHeight, usableHeight))
        x: {
            if (!comboPopup.visible) {
                return 0;
            }
            const win = comboPopup.windowWidth;
            if (win <= 0) {
                return 0;
            }
            const point = appComboBoxRoot.mapToItem(null, 0, 0);
            let offset = ThemeHelper.systemRightToLeft ? appComboBoxRoot.width - comboPopup.width : 0;
            let left = point.x + offset;
            const maxLeft = win - comboPopup.outerMargin - comboPopup.width;
            if (left > maxLeft) {
                offset -= left - maxLeft;
            }
            left = point.x + offset;
            if (left < comboPopup.outerMargin) {
                offset += comboPopup.outerMargin - left;
            }
            return offset;
        }
        y: openAbove ? -height - verticalGap : appComboBoxRoot.height + verticalGap
        padding: appComboBoxRoot.popupPadding
        margins: outerMargin

        background: Rectangle {
            radius: Theme.radiusLg
            color: Theme.surface
            border.color: Theme.popupBorder
            border.width: Theme.borderWidth
        }

        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: appComboBoxRoot.delegateModel
            currentIndex: appComboBoxRoot.highlightedIndex
            spacing: Theme.spaceXxs
            boundsBehavior: Flickable.StopAtBounds

            T.ScrollBar.vertical: AppScrollBar {}
        }
    }
}
