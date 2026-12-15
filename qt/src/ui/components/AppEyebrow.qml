pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Eyebrow/section label: micro size, bold, tracked, muted, announced
// as a heading. One recipe for every taxonomy/section heading.
Text {
    property real tracking: Theme.trackingEyebrow

    color: Theme.textMuted
    font.family: Theme.fontFamily
    font.pixelSize: Theme.fontMicro
    font.weight: Font.Bold
    font.letterSpacing: tracking
    Accessible.role: Accessible.Heading
}
