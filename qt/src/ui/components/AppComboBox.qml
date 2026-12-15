pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

T.ComboBox {
    id: appComboBoxRoot

    property string prefixText: ""
    property string accessibleDescription: ""

    implicitWidth: Math.max(150, implicitContentWidth + leftPadding + rightPadding)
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
        color: !appComboBoxRoot.enabled ? Theme.overlay : (appComboBoxRoot.down ? Theme.surfacePressed : (
                                                                                      appComboBoxRoot.hovered
                                                                                      ? Theme.controlHover :
                                                                                        Theme.controlBackground))

        border.color: appComboBoxRoot.visualFocus ? Theme.focusRingColor : (!appComboBoxRoot.enabled
                                                                            ? Theme.borderSubtle : (
                                                                                  appComboBoxRoot.hovered
                                                                                  ? Theme.borderStrong : Theme.border))

        border.width: appComboBoxRoot.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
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
            font.weight: Font.Medium
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }

        AppIcon {
            iconName: appComboBoxRoot.popup.visible ? "chevron-up" : "chevron-down"
            iconSize: Theme.iconSm
            tintColor: appComboBoxRoot.enabled ? Theme.textSecondary : Theme.textMuted
            Layout.alignment: Qt.AlignVCenter
        }
    }

    delegate: T.ItemDelegate {
        id: comboDelegate

        required property string modelData
        required property int index

        width: ListView.view ? ListView.view.width : 0
        implicitHeight: Math.max(Theme.touchTargetMin, Math.round(36 * Theme.uiScale))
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
            radius: Theme.radiusSm
            color: comboDelegate.highlighted || comboDelegate.hovered ? Theme.surfaceHover : "transparent"
            // The keyboard cursor needs more than a fill change.
            border.color: comboDelegate.highlighted ? Theme.accent : "transparent"
            border.width: comboDelegate.highlighted ? Theme.borderWidth : 0
        }

        contentItem: RowLayout {
            spacing: Theme.spaceSm

            Text {
                Layout.fillWidth: true
                text: comboDelegate.modelData
                textFormat: Text.PlainText
                color: appComboBoxRoot.currentIndex === comboDelegate.index ? Theme.textPrimary : Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontBody
                font.weight: appComboBoxRoot.currentIndex === comboDelegate.index ? Font.DemiBold : Font.Normal
                elide: Text.ElideRight
                verticalAlignment: Text.AlignVCenter
            }

            AppIcon {
                visible: appComboBoxRoot.currentIndex === comboDelegate.index
                iconName: "checkmark"
                iconSize: Theme.iconSm
                tintColor: Theme.accent
            }
        }
    }

    popup: T.Popup {
        y: appComboBoxRoot.height + 6
        width: Math.max(appComboBoxRoot.width, Math.round(260 * Theme.uiScale))
        // Stays an item popup like Qt's own combo style (a window
        // popup breaks click-to-open: the opening click lands
        // outside the popup window and closes it). margins keep it
        // fully inside the window instead of clipped at the edge,
        // and height is clamped to the window like the Basic style.
        height: Math.max(2, Math.min(contentItem.implicitHeight + 12, 340, contentItem.Window.height - 12))
        padding: 6
        margins: 4

        background: PopupPanel {}

        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: appComboBoxRoot.delegateModel
            currentIndex: appComboBoxRoot.highlightedIndex
            boundsBehavior: Flickable.StopAtBounds

            T.ScrollBar.vertical: AppScrollBar {}
        }
    }
}
