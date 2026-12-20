pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

RowLayout {
    id: detailsSkeletonRoot

    spacing: Theme.space2xl
    Accessible.role: Accessible.ProgressBar
    Accessible.name: qsTr("Loading details...")

    // Left metadata & actions column
    Item {
        Layout.fillWidth: true
        Layout.fillHeight: true

        ColumnLayout {
            anchors.left: parent.left
            anchors.top: parent.top
            width: Math.min(parent.width, 540)
            spacing: Theme.spaceXl

            SkeletonBlock {
                glassy: true
                Layout.preferredWidth: Math.min(parent.width, 340)
                Layout.preferredHeight: 96
                radius: Theme.radiusSm
            }

            RowLayout {
                spacing: Theme.spaceMd

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 64
                    Layout.preferredHeight: 24
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 82
                    Layout.preferredHeight: 24
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 74
                    Layout.preferredHeight: 24
                    radius: Theme.radiusPill
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                SkeletonBlock {
                    glassy: true
                    Layout.fillWidth: true
                    Layout.preferredHeight: 16
                    radius: Theme.radiusXs
                }

                SkeletonBlock {
                    glassy: true
                    Layout.fillWidth: true
                    Layout.preferredHeight: 16
                    radius: Theme.radiusXs
                }

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: Math.round(parent.width * 0.72)
                    Layout.preferredHeight: 16
                    radius: Theme.radiusXs
                }
            }

            RowLayout {
                spacing: Theme.spaceMd

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 148
                    Layout.preferredHeight: Theme.heroButtonHeight
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 118
                    Layout.preferredHeight: Theme.heroButtonHeight
                    radius: Theme.radiusPill
                }

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 118
                    Layout.preferredHeight: Theme.heroButtonHeight
                    radius: Theme.radiusPill
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 76
                    Layout.preferredHeight: 14
                    radius: Theme.radiusXs
                }

                Row {
                    spacing: Theme.spaceSm

                    SkeletonBlock {
                        glassy: true
                        width: 78
                        height: 30
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        glassy: true
                        width: 96
                        height: 30
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        glassy: true
                        width: 68
                        height: 30
                        radius: Theme.radiusPill
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 58
                    Layout.preferredHeight: 14
                    radius: Theme.radiusXs
                }

                Row {
                    spacing: Theme.spaceSm

                    SkeletonBlock {
                        glassy: true
                        width: 118
                        height: 30
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        glassy: true
                        width: 102
                        height: 30
                        radius: Theme.radiusPill
                    }

                    SkeletonBlock {
                        glassy: true
                        width: 112
                        height: 30
                        radius: Theme.radiusPill
                    }
                }
            }
        }
    }

    // Right streams / episodes drawer
    Rectangle {
        Layout.fillHeight: true
        Layout.preferredWidth: Theme.previewDrawerWidth
        radius: Theme.radiusLg
        color: Theme.highContrast ? Theme.surface : "transparent"
        border.color: Theme.highContrast ? Theme.border : Theme.skeletonGlassBorder
        border.width: Theme.borderWidth
        clip: true

        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusLg
            Accessible.ignored: true
            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: Theme.previewScrimTop
                }

                GradientStop {
                    position: 0.45
                    color: Theme.previewScrimMiddle
                }

                GradientStop {
                    position: 1.0
                    color: Theme.previewScrimBottom
                }
            }
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: Theme.spaceLg
            spacing: Theme.spaceMd

            SkeletonBlock {
                glassy: true
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.controlHeightMin + Theme.spaceXxs * 2
                radius: Theme.radiusPill
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                SkeletonBlock {
                    glassy: true
                    Layout.preferredWidth: 120
                    Layout.preferredHeight: Theme.controlHeightMin
                    radius: Theme.radiusMd
                }

                SkeletonBlock {
                    glassy: true
                    Layout.fillWidth: true
                    Layout.preferredHeight: Theme.controlHeightMin
                    radius: Theme.radiusMd
                }
            }

            Repeater {
                model: 5

                delegate: SkeletonBlock {
                    required property int index

                    glassy: true
                    Layout.fillWidth: true
                    Layout.preferredHeight: 92
                    radius: Theme.radiusMd
                }
            }

            Item {
                Layout.fillHeight: true
            }
        }
    }
}
