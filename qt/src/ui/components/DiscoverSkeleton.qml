pragma ComponentBehavior: Bound

import QtQuick
import Stremio

Item {
    id: discoverSkeletonRoot

    property bool landscape: false
    property bool square: false
    readonly property int cardTargetWidth: landscape ? Theme.cardLandscapeWidth : Theme.cardWidth
    readonly property int cardTargetHeight: landscape ? Theme.cardLandscapeHeight : (square ? Theme.cardSquareHeight :
                                                                                              Theme.cardPosterHeight)
    readonly property int cols: Math.max(1, Math.floor((width + Theme.spaceMd) / (cardTargetWidth + Theme.spaceMd)))
    readonly property int cellWidth: Math.floor(width / cols)
    readonly property int cellHeight: cardTargetHeight + 56
    readonly property int rows: Math.max(2, Math.ceil(height / Math.max(1, cellHeight)))
    readonly property int itemCount: Math.min(48, cols * rows)

    clip: true
    Accessible.role: Accessible.ProgressBar
    Accessible.name: qsTr("Loading catalog")

    Grid {
        id: skeletonGrid

        anchors.left: parent.left
        anchors.top: parent.top
        columns: discoverSkeletonRoot.cols

        Repeater {
            model: discoverSkeletonRoot.itemCount

            delegate: Item {
                required property int index

                width: discoverSkeletonRoot.cellWidth
                height: discoverSkeletonRoot.cellHeight

                Column {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.top: parent.top
                    width: discoverSkeletonRoot.cardTargetWidth
                    spacing: Theme.spaceXs

                    SkeletonBlock {
                        width: discoverSkeletonRoot.cardTargetWidth
                        height: discoverSkeletonRoot.cardTargetHeight
                        radius: Theme.radiusMd
                    }

                    SkeletonBlock {
                        width: Math.round(discoverSkeletonRoot.cardTargetWidth * 0.72)
                        height: 14
                        radius: Theme.radiusXs
                    }
                }
            }
        }
    }
}
