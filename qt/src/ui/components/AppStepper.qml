pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

// Decrement / value / increment stepper. The value is a real SpinBox:
// focusable with a visible ring, arrow-key operable, and exposed to
// assistive technology with increase/decrease actions. Callers own
// the value and clamp in their step handler.
RowLayout {
    id: appStepperRoot

    property string labelText: ""
    property int value: 0
    property int minimumValue: 0
    property int maximumValue: 2147483647
    property int stepSize: 1
    property string accessibleName: ""
    property string decreaseTooltip: qsTr("Decrease")
    property string increaseTooltip: qsTr("Increase")

    signal valueStepped(int step)

    function step(delta: int): void {
        if (delta > 0 && value < maximumValue) {
            valueStepped(stepSize);
        } else if (delta < 0 && value > minimumValue) {
            valueStepped(-stepSize);
        }
    }

    spacing: Theme.spaceXxs

    Text {
        visible: appStepperRoot.labelText.length > 0
        text: appStepperRoot.labelText
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        font.weight: Font.Bold
        Accessible.ignored: true
    }

    AppIconButton {
        iconName: "chevron-back"
        iconSize: Theme.iconXs
        buttonSize: Theme.touchTargetMin
        fillColor: Theme.controlBackground
        enabled: appStepperRoot.value > appStepperRoot.minimumValue
        tooltipText: appStepperRoot.decreaseTooltip
        accessibleName: appStepperRoot.decreaseTooltip
        onClicked: appStepperRoot.step(-1)
    }

    Item {
        id: valueItem

        // Numeric state is read by assistive technology for the SpinBox
        // role (Accessible docs: Slider/SpinBox require these properties).
        property int value: appStepperRoot.value
        property int minimumValue: appStepperRoot.minimumValue
        property int maximumValue: appStepperRoot.maximumValue
        property int stepSize: appStepperRoot.stepSize

        Layout.minimumWidth: Theme.spaceXl
        implicitWidth: Math.max(Theme.spaceXl, valueLabel.implicitWidth)
        implicitHeight: valueLabel.implicitHeight
        focus: true
        activeFocusOnTab: true
        Accessible.role: Accessible.SpinBox
        Accessible.name: appStepperRoot.accessibleName
        Accessible.onIncreaseAction: appStepperRoot.step(1)
        Accessible.onDecreaseAction: appStepperRoot.step(-1)

        Rectangle {
            anchors.fill: parent
            anchors.margins: -Theme.spaceXxs
            radius: Theme.radiusSm
            color: "transparent"
            border.color: valueItem.activeFocus ? Theme.focusRingColor : "transparent"
            border.width: valueItem.activeFocus ? Theme.focusRingWidth : Theme.borderWidth
            Accessible.ignored: true
        }

        Text {
            id: valueLabel

            anchors.centerIn: parent
            horizontalAlignment: Text.AlignHCenter
            text: qsTr("%1").arg(appStepperRoot.value)
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBody
            font.weight: Font.DemiBold
            Accessible.ignored: true
        }

        Keys.onUpPressed: event => {
            appStepperRoot.step(1);
            event.accepted = true;
        }
        Keys.onDownPressed: event => {
            appStepperRoot.step(-1);
            event.accepted = true;
        }
        Keys.onLeftPressed: event => {
            appStepperRoot.step(-1);
            event.accepted = true;
        }
        Keys.onRightPressed: event => {
            appStepperRoot.step(1);
            event.accepted = true;
        }
    }

    AppIconButton {
        iconName: "chevron-forward"
        iconSize: Theme.iconXs
        buttonSize: Theme.touchTargetMin
        fillColor: Theme.controlBackground
        enabled: appStepperRoot.value < appStepperRoot.maximumValue
        tooltipText: appStepperRoot.increaseTooltip
        accessibleName: appStepperRoot.increaseTooltip
        onClicked: appStepperRoot.step(1)
    }
}
