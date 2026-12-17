pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Stremio

// Eyebrow heading plus a wrapping flow of chips that open a
// DetailsController link of the given kind. Shared by the genres /
// cast / directors sections on the details page and preview pane.
ColumnLayout {
    id: taxonomySectionRoot

    required property string heading
    required property var labels
    property string linkKind: ""
    property string kindName: ""

    spacing: Theme.spaceMd

    AppEyebrow {
        text: taxonomySectionRoot.heading
        font.pixelSize: Theme.fontCaption
        tracking: 1.8
    }

    Flow {
        id: taxonomyFlow

        Layout.fillWidth: true
        spacing: Theme.spaceMd

        Repeater {
            model: taxonomySectionRoot.labels

            delegate: AppChip {
                required property string modelData

                // A single very long name must stay inside the pane
                // instead of widening the flow and getting clipped.
                width: Math.min(implicitWidth, taxonomyFlow.width)
                text: modelData
                labelColor: Theme.textPrimary
                labelPixelSize: Theme.fontBodyLg
                showBorder: false
                leftPadding: Theme.spaceLg
                rightPadding: Theme.spaceLg
                accessibleName: taxonomySectionRoot.kindName.length > 0 ? qsTr("%1 %2").arg(
                                                                              taxonomySectionRoot.kindName).arg(
                                                                              modelData) : modelData
                onClicked: DetailsController.openLink(taxonomySectionRoot.linkKind, modelData)
            }
        }
    }
}
