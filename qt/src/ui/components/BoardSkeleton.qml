pragma ComponentBehavior: Bound

import QtQuick
import Stremio

Item {
    id: boardSkeletonRoot

    property int horizontalInset: Theme.spaceXl
    property int rightInset: Theme.spaceXl
    property bool showHero: true
    property int heroHeight: 420
    property int shelfCount: 2

    clip: true
    Accessible.role: Accessible.ProgressBar
    Accessible.name: qsTr("Loading your catalogs")

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        spacing: Theme.space2xl

        Item {
            width: parent.width
            height: boardSkeletonRoot.showHero ? boardSkeletonRoot.heroHeight : 0
            visible: boardSkeletonRoot.showHero

            SkeletonBlock {
                anchors.fill: parent
                radius: 0
            }

            Rectangle {
                anchors.fill: parent
                Accessible.ignored: true
                gradient: Gradient {
                    GradientStop {
                        position: 0.0
                        color: "transparent"
                    }

                    GradientStop {
                        position: 0.55
                        color: Theme.imageScrimWeak
                    }

                    GradientStop {
                        position: 1.0
                        color: Theme.background
                    }
                }
            }

            Column {
                anchors.left: parent.left
                anchors.leftMargin: boardSkeletonRoot.horizontalInset
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.space2xl
                width: Math.min(parent.width - boardSkeletonRoot.horizontalInset - boardSkeletonRoot.rightInset, 520)
                spacing: Theme.spaceMd

                SkeletonBlock {
                    width: Math.round(parent.width * 0.62)
                    height: 36
                    radius: Theme.radiusSm
                }

                Row {
                    spacing: Theme.spaceSm

                    SkeletonBlock {
                        width: 64
                        height: 22
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        width: 82
                        height: 22
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        width: 54
                        height: 22
                        radius: Theme.radiusPill
                    }
                }

                Column {
                    width: parent.width
                    spacing: Theme.spaceXs

                    SkeletonBlock {
                        width: parent.width
                        height: 14
                        radius: Theme.radiusXs
                    }

                    SkeletonBlock {
                        width: Math.round(parent.width * 0.78)
                        height: 14
                        radius: Theme.radiusXs
                    }
                }

                Row {
                    spacing: Theme.spaceMd

                    SkeletonBlock {
                        width: 132
                        height: Theme.heroButtonHeight
                        radius: Theme.radiusMd
                    }

                    SkeletonBlock {
                        width: 112
                        height: Theme.heroButtonHeight
                        radius: Theme.radiusMd
                    }
                }
            }
        }

        Repeater {
            model: boardSkeletonRoot.shelfCount

            delegate: Column {
                id: shelfSkeleton

                required property int index

                readonly property int cardCount: Math.max(2, Math.ceil((width - boardSkeletonRoot.horizontalInset
                                                                        - boardSkeletonRoot.rightInset + Theme.spaceLg)
                                                                       / (Theme.cardWidth + Theme.spaceLg)))

                width: boardSkeletonRoot.width
                spacing: Theme.spaceMd

                Item {
                    width: parent.width
                    height: 24

                    SkeletonBlock {
                        anchors.left: parent.left
                        anchors.leftMargin: boardSkeletonRoot.horizontalInset
                        anchors.verticalCenter: parent.verticalCenter
                        width: shelfSkeleton.index === 0 ? 200 : 164
                        height: 20
                        radius: Theme.radiusXs
                    }
                }

                Row {
                    anchors.left: parent.left
                    anchors.leftMargin: boardSkeletonRoot.horizontalInset
                    spacing: Theme.spaceLg

                    Repeater {
                        model: shelfSkeleton.cardCount

                        delegate: Column {
                            required property int index

                            width: Theme.cardWidth
                            spacing: Theme.spaceXs

                            SkeletonBlock {
                                width: Theme.cardWidth
                                height: Theme.cardPosterHeight
                                radius: Theme.radiusMd
                            }

                            SkeletonBlock {
                                width: Math.round(Theme.cardWidth * 0.72)
                                height: 14
                                radius: Theme.radiusXs
                            }
                        }
                    }
                }
            }
        }
    }
}
