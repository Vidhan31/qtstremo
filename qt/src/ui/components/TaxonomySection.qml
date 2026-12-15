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

    spacing: Theme.spaceSm

    AppEyebrow {
        text: taxonomySectionRoot.heading
    }

    Flow {
        Layout.fillWidth: true
        spacing: Theme.spaceSm

        Repeater {
            model: taxonomySectionRoot.labels

            delegate: AppChip {
                required property string modelData

                text: modelData
                accessibleName: taxonomySectionRoot.kindName.length > 0 ? qsTr("%1 %2").arg(
                                                                              taxonomySectionRoot.kindName).arg(
                                                                              modelData) : modelData
                onClicked: DetailsController.openLink(taxonomySectionRoot.linkKind, modelData)
            }
        }
    }
}
