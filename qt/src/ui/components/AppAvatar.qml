pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Shapes
import Stremio

Rectangle {
    id: appAvatarRoot

    property string avatarSource: ""
    property string avatarLetter: ""
    property bool guest: false
    property int avatarSize: 34

    implicitWidth: avatarSize
    implicitHeight: avatarSize
    width: avatarSize
    height: avatarSize
    radius: avatarSize / 2
    color: guest ? Theme.surface : Theme.accent
    border.color: Theme.avatarBorder
    border.width: Theme.highContrast ? Theme.borderWidth : 1
    Accessible.ignored: true

    Image {
        id: avatarImage

        anchors.fill: parent
        anchors.margins: appAvatarRoot.border.width
        visible: false
        layer.enabled: avatarShape.visible
        layer.smooth: true
        source: appAvatarRoot.avatarSource.length > 0 ? appAvatarRoot.avatarSource : (appAvatarRoot.guest
                                                                                      ? "qrc:/qt/qml/Stremio/assets/images/anonymous.png" :
                                                                                        "")
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        cache: true
        mipmap: false
        sourceSize.width: ThemeHelper.cappedLogicalSize(appAvatarRoot.avatarSize, Screen.devicePixelRatio, 256)
        sourceSize.height: ThemeHelper.cappedLogicalSize(appAvatarRoot.avatarSize, Screen.devicePixelRatio, 256)
        Accessible.ignored: true
    }

    Shape {
        id: avatarShape

        anchors.fill: avatarImage
        preferredRendererType: Shape.CurveRenderer
        visible: avatarImage.status === Image.Ready && (appAvatarRoot.avatarSource.length > 0 || appAvatarRoot.guest)
        Accessible.ignored: true

        ShapePath {
            strokeWidth: -1
            strokeColor: "transparent"
            fillItem: avatarImage

            PathRectangle {
                x: 0
                y: 0
                width: avatarShape.width
                height: avatarShape.height
                radius: avatarShape.width / 2
            }
        }
    }

    Text {
        anchors.centerIn: parent
        visible: !avatarShape.visible
        text: appAvatarRoot.avatarLetter.length > 0 ? appAvatarRoot.avatarLetter : "S"
        color: Theme.textOnAccent
        font.family: Theme.fontFamily
        font.pixelSize: Math.max(12, Math.round(appAvatarRoot.avatarSize * 0.44))
        font.weight: Font.Bold
        Accessible.ignored: true
    }
}
