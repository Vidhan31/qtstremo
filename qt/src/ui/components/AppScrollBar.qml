pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.ScrollBar {
    id: appScrollBarRoot

    property string accessibleLabel: qsTr("Scroll bar")

    implicitWidth: 12
    implicitHeight: 12
    padding: 1
    Accessible.name: accessibleLabel

    contentItem: Rectangle {
        implicitWidth: 10
        implicitHeight: 10
        radius: 5
        color: appScrollBarRoot.visualFocus ? Theme.focusRingColor : (appScrollBarRoot.pressed ? Theme.accent : (
                                                                                                     appScrollBarRoot.hovered
                                                                                                     ? Theme.textMuted :
                                                                                                       Theme.overlayHover))
        opacity: appScrollBarRoot.policy === T.ScrollBar.AlwaysOn || appScrollBarRoot.active ? 1.0 : 0.35

        Behavior on opacity {
            enabled: !Theme.reducedMotion
            NumberAnimation {
                duration: Theme.animFast
            }
        }
    }
}
