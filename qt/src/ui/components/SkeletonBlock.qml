pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Effects
import Stremio

Rectangle {
    id: skeletonBlockRoot

    property bool shimmerEnabled: true
    property bool glassy: false
    readonly property bool animating: skeletonBlockRoot.shimmerEnabled && skeletonBlockRoot.visible
                                      && skeletonBlockRoot.width > 0 && !Theme.reducedMotion

    radius: Theme.radiusMd
    color: skeletonBlockRoot.glassy ? Theme.skeletonGlassBase : Theme.skeletonBase
    border.color: skeletonBlockRoot.glassy ? Theme.skeletonGlassBorder : (Theme.highContrast ? Theme.borderSubtle :
                                                                                               "transparent")
    border.width: (skeletonBlockRoot.glassy || Theme.highContrast) ? Theme.borderWidth : 0
    clip: skeletonBlockRoot.animating && skeletonBlockRoot.radius === 0
    // Item.clip only clips to the bounding rectangle, so a rectangular
    // shimmer band paints into the square corners outside a rounded
    // block. Mask the animated layer to the rounded outline instead.
    layer.enabled: skeletonBlockRoot.animating && skeletonBlockRoot.radius > 0
    layer.effect: MultiEffect {
        maskEnabled: true
        maskSource: shimmerMask
    }
    Accessible.ignored: true

    Rectangle {
        id: shimmerMask

        anchors.fill: parent
        radius: skeletonBlockRoot.radius
        color: "white"
        visible: false
        layer.enabled: skeletonBlockRoot.animating && skeletonBlockRoot.radius > 0
        Accessible.ignored: true
    }

    Rectangle {
        id: shimmerBand

        visible: skeletonBlockRoot.animating
        width: Math.max(80, Math.round(skeletonBlockRoot.width * 0.55))
        height: skeletonBlockRoot.height
        x: -shimmerBand.width
        Accessible.ignored: true

        gradient: Gradient {
            orientation: Gradient.Horizontal

            GradientStop {
                position: 0.0
                color: "transparent"
            }

            GradientStop {
                position: 0.5
                color: skeletonBlockRoot.glassy ? Theme.skeletonGlassHighlight : Theme.skeletonHighlight
            }

            GradientStop {
                position: 1.0
                color: "transparent"
            }
        }

        XAnimator on x {
            from: -shimmerBand.width
            to: skeletonBlockRoot.width
            duration: Theme.animSkeleton
            easing.type: Easing.InOutSine
            loops: Animation.Infinite
            running: skeletonBlockRoot.animating
        }
    }
}
