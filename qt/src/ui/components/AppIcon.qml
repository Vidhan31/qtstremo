pragma ComponentBehavior: Bound

import QtQuick
import Stremio

Item {
    id: appIconRoot

    required property string iconName
    property color tintColor: Theme.textPrimary
    property int iconSize: Theme.iconLg
    // Force horizontal mirroring (e.g. for directional glyphs LayoutMirroring
    // cannot flip). Directional names mirror automatically under RTL.
    property bool mirror: false
    readonly property bool directional: iconName === "chevron-back" || iconName === "chevron-forward"

    implicitWidth: iconSize
    implicitHeight: iconSize
    Accessible.ignored: true

    Image {
        anchors.fill: parent
        sourceSize.width: ThemeHelper.cappedLogicalSize(appIconRoot.iconSize, Screen.devicePixelRatio, 128)
        sourceSize.height: ThemeHelper.cappedLogicalSize(appIconRoot.iconSize, Screen.devicePixelRatio, 128)
        fillMode: Image.PreserveAspectFit
        mirror: appIconRoot.mirror || (appIconRoot.directional && ThemeHelper.systemRightToLeft)
        asynchronous: false
        cache: true
        mipmap: false
        smooth: true
        source: appIconRoot.iconName.length > 0 ? ThemeHelper.iconUrl(appIconRoot.iconName, appIconRoot.tintColor) : ""
        Accessible.ignored: true
    }
}
