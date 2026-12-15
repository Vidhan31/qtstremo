pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

// QtQuick.Templates BusyIndicator has no default visual content, so
// every usage needs this ring contentItem; centralize it here.
T.BusyIndicator {
    id: appBusyIndicatorRoot

    property color indicatorColor: Theme.accent
    property string accessibleLabel: qsTr("Loading")

    implicitWidth: 32
    implicitHeight: 32
    running: visible && !Theme.reducedMotion
    Accessible.role: Accessible.ProgressBar
    Accessible.name: accessibleLabel

    contentItem: Item {
        // Faint full track under a single orbiting marker dot.
        // Rotating a uniformly colored ring alone looks identical
        // at every angle, so the dot is what makes motion visible.
        Rectangle {
            anchors.fill: parent
            radius: width / 2
            color: "transparent"
            opacity: 0.25
            border.color: appBusyIndicatorRoot.indicatorColor
            border.width: 3
        }

        Item {
            anchors.fill: parent

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                y: 0
                width: 7
                height: 7
                radius: 3.5
                color: appBusyIndicatorRoot.indicatorColor
            }

            RotationAnimator on rotation {
                from: 0
                to: 360
                duration: Theme.animBusy
                loops: Animation.Infinite
                running: appBusyIndicatorRoot.running
            }
        }

        // With reduced motion the ring is frozen and looks finished;
        // the word keeps the state readable.
        Text {
            anchors.centerIn: parent
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            elide: Text.ElideRight
            visible: Theme.reducedMotion && appBusyIndicatorRoot.visible && appBusyIndicatorRoot.accessibleLabel.length
                     > 0
            text: appBusyIndicatorRoot.accessibleLabel
            color: appBusyIndicatorRoot.indicatorColor
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            Accessible.ignored: true
        }
    }
}
