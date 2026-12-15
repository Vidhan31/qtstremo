pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Shared popup/menu panel fill: modal surface, strong border, medium
// radius. Identical to the DialogShell background except for radius.
Rectangle {
    radius: Theme.radiusMd
    color: Theme.modalBackground
    border.color: Theme.borderStrong
    border.width: Theme.borderWidth
}
