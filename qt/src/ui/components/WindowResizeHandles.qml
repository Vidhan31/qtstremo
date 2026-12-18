pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: resizeHandlesRoot

    required property Window targetWindow
    readonly property int edgeSize: 5
    readonly property int cornerSize: 10

    // Left edge
    MouseArea {
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.bottomMargin: resizeHandlesRoot.cornerSize
        width: resizeHandlesRoot.edgeSize
        cursorShape: Qt.SizeHorCursor
        onPressed: {
            if (resizeHandlesRoot.targetWindow !== null) {
                resizeHandlesRoot.targetWindow.startSystemResize(Qt.LeftEdge);
            }
        }
    }

    // Right edge
    MouseArea {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.bottomMargin: resizeHandlesRoot.cornerSize
        width: resizeHandlesRoot.edgeSize
        cursorShape: Qt.SizeHorCursor
        onPressed: {
            if (resizeHandlesRoot.targetWindow !== null) {
                resizeHandlesRoot.targetWindow.startSystemResize(Qt.RightEdge);
            }
        }
    }

    // Bottom edge
    MouseArea {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.leftMargin: resizeHandlesRoot.cornerSize
        anchors.rightMargin: resizeHandlesRoot.cornerSize
        height: resizeHandlesRoot.edgeSize
        cursorShape: Qt.SizeVerCursor
        onPressed: {
            if (resizeHandlesRoot.targetWindow !== null) {
                resizeHandlesRoot.targetWindow.startSystemResize(Qt.BottomEdge);
            }
        }
    }

    // Bottom-left corner
    MouseArea {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        width: resizeHandlesRoot.cornerSize
        height: resizeHandlesRoot.cornerSize
        cursorShape: Qt.SizeBDiagCursor
        onPressed: {
            if (resizeHandlesRoot.targetWindow !== null) {
                resizeHandlesRoot.targetWindow.startSystemResize(Qt.BottomEdge | Qt.LeftEdge);
            }
        }
    }

    // Bottom-right corner
    MouseArea {
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        width: resizeHandlesRoot.cornerSize
        height: resizeHandlesRoot.cornerSize
        cursorShape: Qt.SizeFDiagCursor
        onPressed: {
            if (resizeHandlesRoot.targetWindow !== null) {
                resizeHandlesRoot.targetWindow.startSystemResize(Qt.BottomEdge | Qt.RightEdge);
            }
        }
    }
}
