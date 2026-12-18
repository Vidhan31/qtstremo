pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Shared popup/menu panel fill: translucent glass gradient with a soft
// hairline border, matching the settings card and pill aesthetic.
Rectangle {
    radius: Theme.radiusLg
    color: "transparent"
    gradient: Gradient {
        GradientStop {
            position: 0.0
            color: Theme.popupBackgroundTop
        }
        GradientStop {
            position: 1.0
            color: Theme.popupBackgroundBottom
        }
    }
    border.color: Theme.popupBorder
    border.width: Theme.borderWidth
}
