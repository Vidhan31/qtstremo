pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Renders a rounded-corner, PreserveAspectCrop image in a single GPU pass
// without offscreen FBO layers (layer.enabled) or CurveRenderer shapes.
// Uses Qt's Image directly as the texture provider and applies corner
// rounding + optional hover zoom in the rounded_image fragment shader.
Item {
    id: roundedImageRoot

    property url sourceUrl: ""
    property real radius: 0
    property real zoom: 1.0
    property int sourceMaxWidth: 0
    property int sourceMaxHeight: 0
    property bool asynchronous: true
    property bool cache: true
    property bool retainWhileLoading: false
    property bool mipmap: false
    property bool animateFadeIn: true

    readonly property int status: backingImage.status
    readonly property bool ready: backingImage.status === Image.Ready

    Accessible.ignored: true

    Image {
        id: backingImage

        anchors.fill: parent
        source: roundedImageRoot.sourceUrl
        fillMode: Image.PreserveAspectCrop
        asynchronous: roundedImageRoot.asynchronous
        cache: roundedImageRoot.cache
        retainWhileLoading: roundedImageRoot.retainWhileLoading
        mipmap: roundedImageRoot.mipmap
        sourceSize.width: roundedImageRoot.sourceMaxWidth
        sourceSize.height: roundedImageRoot.sourceMaxHeight
        visible: false
        Accessible.ignored: true
    }

    ShaderEffect {
        id: quad

        readonly property Image source: backingImage
        readonly property real radius: roundedImageRoot.radius
        readonly property real itemWidth: width
        readonly property real itemHeight: height
        readonly property real uvScaleX: {
            if (backingImage.implicitWidth <= 0 || backingImage.implicitHeight <= 0 || width <= 0 || height <= 0) {
                return 1.0;
            }
            const cardAspect = width / height;
            const imgAspect = backingImage.implicitWidth / backingImage.implicitHeight;
            return imgAspect > cardAspect ? cardAspect / imgAspect : 1.0;
        }
        readonly property real uvScaleY: {
            if (backingImage.implicitWidth <= 0 || backingImage.implicitHeight <= 0 || width <= 0 || height <= 0) {
                return 1.0;
            }
            const cardAspect = width / height;
            const imgAspect = backingImage.implicitWidth / backingImage.implicitHeight;
            return imgAspect > cardAspect ? 1.0 : imgAspect / cardAspect;
        }
        readonly property real zoom: roundedImageRoot.zoom
        readonly property real dpr: Screen.devicePixelRatio

        anchors.fill: parent
        fragmentShader: "qrc:/qt/qml/Stremio/shaders/rounded_image.frag.qsb"
        opacity: roundedImageRoot.ready ? 1.0 : 0.0
        visible: opacity > 0.0
        Accessible.ignored: true

        Behavior on opacity {
            enabled: roundedImageRoot.animateFadeIn && roundedImageRoot.ready && !Theme.reducedMotion
            NumberAnimation {
                duration: Theme.animFast
            }
        }
    }
}
