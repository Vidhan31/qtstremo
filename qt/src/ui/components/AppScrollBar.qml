pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

T.ScrollBar {
    id: appScrollBarRoot

    property string accessibleLabel: qsTr("Scroll bar")
    readonly property bool needed: appScrollBarRoot.policy === T.ScrollBar.AlwaysOn || (appScrollBarRoot.policy
                                                                                        !== T.ScrollBar.AlwaysOff
                                                                                        && appScrollBarRoot.size < 1.0)

    visible: appScrollBarRoot.needed
    implicitWidth: 8
    implicitHeight: 8
    padding: 1
    Accessible.name: accessibleLabel

    contentItem: Rectangle {
        implicitWidth: 6
        implicitHeight: 6
        radius: 3
        color: appScrollBarRoot.visualFocus ? Theme.focusRingColor : (appScrollBarRoot.pressed ? Theme.accent : (
                                                                                                     appScrollBarRoot.hovered
                                                                                                     ? Theme.textMuted :
                                                                                                       Theme.overlayHover))
        opacity: appScrollBarRoot.policy === T.ScrollBar.AlwaysOn || appScrollBarRoot.active
                 || appScrollBarRoot.visualFocus ? 0.85 : 0.0

        Behavior on opacity {
            enabled: !Theme.reducedMotion
            NumberAnimation {
                duration: Theme.animFast
            }
        }
    }
}
