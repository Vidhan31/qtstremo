pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Shared list-row button fill: selected / hovered / down / focused
// state recipe used by episode, stream, day-item and catalog rows.
Rectangle {
    id: rowButtonBackground

    property bool selected: false
    property bool hovered: false
    property bool down: false
    property bool focused: false
    property color restFill: Theme.surface
    property color restBorder: Theme.borderSubtle
    property int cornerRadius: Theme.radiusMd

    radius: cornerRadius
    color: selected ? Theme.accentSoft : (down ? Theme.surfacePressed : (hovered ? Theme.surfaceHover : restFill))
    border.color: focused ? Theme.focusRingColor : (selected ? Theme.accent : restBorder)
    border.width: focused ? Theme.focusRingWidth : Theme.borderWidth
}
