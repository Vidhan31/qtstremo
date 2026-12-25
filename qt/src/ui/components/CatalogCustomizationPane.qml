pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

// Self-contained customization surface (group selector, search, sync error,
// reorder / rename / visibility list). Intentionally not tied to a dialog
// so future settings screens can embed it directly.
ColumnLayout {
    id: paneRoot

    property string editingKey: ""
    property string pendingMoveKey: ""
    property string pendingMoveName: ""
    property string draggingKey: ""
    property int dragSourceIndex: -1
    property int dragTargetIndex: -1
    property real dragOffsetY: 0
    property string lastSyncedSearch: ContentSettingsController.searchQuery
    // DialogShell trap ends for hosts embedding this pane in a modal
    // dialog: the search input is the initial focus target; the last
    // tab stop is the current row's visibility checkbox (delegates
    // update it as the current item changes, search is the fallback
    // while the list is empty).
    readonly property Item searchInputItem: searchField.textInputItem
    property Item lastTrapControl: searchField.textInputItem

    Component.onCompleted: {
        // The controller's query survives the pane (it is only cleared on
        // profile reset), and the model is already filtered by it: seed
        // the field from it so the restored text matches the list.
        paneRoot.lastSyncedSearch = ContentSettingsController.searchQuery;
        searchField.text = ContentSettingsController.searchQuery;
    }

    readonly property bool signedOut: !ContentSettingsController.authenticated
    readonly property bool notEntitled: ContentSettingsController.authenticated &&
                                        !ContentSettingsController.canCustomize
    readonly property bool groupEmpty: ContentSettingsController.canCustomize
                                       && ContentSettingsController.itemsModel.count === 0
    readonly property bool showStatePanel: paneRoot.signedOut || paneRoot.notEntitled || paneRoot.groupEmpty

    readonly property string stateTitle: {
        if (paneRoot.signedOut) {
            return qsTr("Sign in required");
        }
        if (paneRoot.notEntitled) {
            return qsTr("Not enabled for this account");
        }
        return ContentSettingsController.searchQuery.length > 0 ? qsTr("No matches") : qsTr("Nothing to customize yet");
    }

    readonly property string stateMessage: {
        if (paneRoot.signedOut) {
            return qsTr("Catalog customization requires a Stremio account so your layout syncs across your devices.");
        }
        if (paneRoot.notEntitled) {
            return qsTr(
                        "Catalog customization is not enabled for this account yet. Your catalogs will keep their default order.");
        }
        if (ContentSettingsController.searchQuery.length > 0) {
            return qsTr("No items match your search.");
        }
        if (ContentSettingsController.activeGroup === "Streams") {
            return qsTr("Install addons that provide streams to customize stream order.");
        }
        if (ContentSettingsController.activeGroup === "Search") {
            return qsTr("Install addons with searchable catalogs to customize search results.");
        }
        return qsTr("Install addons with Board catalogs to customize your home screen.");
    }

    function focusSearchField(): void {
        searchField.forceInputFocus();
    }

    spacing: Theme.spaceLg

    Connections {
        target: ContentSettingsController

        function onSearchQueryChanged(): void {
            if (ContentSettingsController.searchQuery !== paneRoot.lastSyncedSearch) {
                paneRoot.lastSyncedSearch = ContentSettingsController.searchQuery;
                searchField.text = ContentSettingsController.searchQuery;
            }
        }

        function onActiveGroupChanged(): void {
            paneRoot.editingKey = "";
        }

        function onStateChanged(): void {
            // A move that does not land (rejected or already in place)
            // must not leave the follow-focus pending forever.
            pendingMoveClearTimer.restart();
        }
    }

    Timer {
        id: pendingMoveClearTimer

        interval: 1000
        repeat: false
        onTriggered: paneRoot.pendingMoveKey = ""
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Theme.spaceMd

        AppChip {
            text: qsTr("Board %1/%2").arg(ContentSettingsController.boardVisibleCount).arg(
                      ContentSettingsController.boardCount)
            selected: ContentSettingsController.activeGroup === "Board"
            selectionControl: true
            onClicked: ContentSettingsController.setActiveGroup("Board")
        }

        AppChip {
            text: qsTr("Search %1/%2").arg(ContentSettingsController.searchVisibleCount).arg(
                      ContentSettingsController.searchCount)
            selected: ContentSettingsController.activeGroup === "Search"
            selectionControl: true
            onClicked: ContentSettingsController.setActiveGroup("Search")
        }

        AppChip {
            text: qsTr("Streams %1/%2").arg(ContentSettingsController.streamsVisibleCount).arg(
                      ContentSettingsController.streamsCount)
            selected: ContentSettingsController.activeGroup === "Streams"
            selectionControl: true
            onClicked: ContentSettingsController.setActiveGroup("Streams")
        }

        Item {
            Layout.fillWidth: true
        }

        AppTextField {
            id: searchField

            Layout.preferredWidth: 240
            leadingIcon: "search"
            clearable: true
            searchEdit: true
            pill: true
            placeholderText: qsTr("Search catalogs")
            onTextEditedByUser: value => {
                paneRoot.lastSyncedSearch = value;
                ContentSettingsController.setSearchQuery(value);
            }
        }
    }

    AppBanner {
        Layout.fillWidth: true
        message: ContentSettingsController.syncError
        severity: "error"
        primaryActionLabel: qsTr("Retry")
        secondaryActionLabel: qsTr("Dismiss")
        onPrimaryActionTriggered: ContentSettingsController.retrySync()
        onSecondaryActionTriggered: ContentSettingsController.dismissSyncError()
        onDismissed: ContentSettingsController.dismissSyncError()
    }

    Text {
        visible: ContentSettingsController.activeGroup === "Streams" && ContentSettingsController.canCustomize
        Layout.fillWidth: true
        text: qsTr(
                  "Hidden stream addons are excluded everywhere. Stream addon order applies in Addon Order mode; Ranked mode sorts by your ranking rules.")
        textFormat: Text.PlainText
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontCaption
        wrapMode: Text.WordWrap
    }

    PageState {
        visible: paneRoot.showStatePanel
        Layout.fillWidth: true
        Layout.fillHeight: true
        iconName: paneRoot.groupEmpty && !paneRoot.signedOut && !paneRoot.notEntitled ? "addons-outline" : "lock"
        title: paneRoot.stateTitle
        description: paneRoot.stateMessage
    }

    ListView {
        id: customizationList

        visible: !paneRoot.showStatePanel
        Layout.fillWidth: true
        Layout.fillHeight: true
        spacing: Theme.spaceSm
        clip: true
        interactive: paneRoot.draggingKey.length === 0
        boundsBehavior: Flickable.StopAtBounds
        model: ContentSettingsController.itemsModel
        Accessible.name: qsTr("Catalog customization items")

        T.ScrollBar.vertical: AppScrollBar {
            id: customizationScrollBar
        }

        SmoothWheelHandler {
            targetFlickable: customizationList
            verticalScrollBar: customizationScrollBar
        }

        delegate: Rectangle {
            id: itemRow

            required property int index
            required property string key
            required property string group
            required property int position
            required property bool itemVisible
            required property string customTitle
            required property string defaultTitle
            required property string effectiveTitle
            required property string addonName
            required property string catalogType
            required property string catalogId
            required property string transportUrl
            required property bool canMoveUp
            required property bool canMoveDown
            required property bool hasCustomTitle

            readonly property bool editing: paneRoot.editingKey === itemRow.key
            readonly property bool isCurrent: ListView.isCurrentItem
            readonly property bool isDragging: paneRoot.draggingKey === itemRow.key
            readonly property bool showDropBefore: paneRoot.draggingKey.length > 0 && paneRoot.dragTargetIndex
                                                   === itemRow.index && paneRoot.dragTargetIndex
                                                   < paneRoot.dragSourceIndex
            readonly property bool showDropAfter: paneRoot.draggingKey.length > 0 && paneRoot.dragTargetIndex
                                                  === itemRow.index && paneRoot.dragTargetIndex
                                                  > paneRoot.dragSourceIndex

            Component.onCompleted: {
                if (isCurrent) {
                    paneRoot.lastTrapControl = visibilityCheck;
                }
            }
            onIsCurrentChanged: {
                if (isCurrent) {
                    paneRoot.lastTrapControl = visibilityCheck;
                }
            }
            readonly property bool dimmed: !itemRow.itemVisible
            // Effective titles repeat across addons and catalog types
            // (a movie and a series "Popular" row), so per-row controls
            // name the addon and type too or they are indistinguishable
            // by accessible name.
            readonly property string accessibleLabel: itemRow.catalogType.length > 0 ? qsTr("%1 (%2, %3)").arg(
                                                                                           itemRow.effectiveTitle).arg(
                                                                                           itemRow.addonName).arg(
                                                                                           itemRow.catalogType) : qsTr(
                                                                                           "%1 (%2)").arg(
                                                                                           itemRow.effectiveTitle).arg(
                                                                                           itemRow.addonName)

            function moveUp(): void {
                if (!itemRow.canMoveUp) {
                    return;
                }
                paneRoot.pendingMoveKey = itemRow.key;
                paneRoot.pendingMoveName = itemRow.effectiveTitle;
                ContentSettingsController.moveItemUp(itemRow.key);
            }

            function moveDown(): void {
                if (!itemRow.canMoveDown) {
                    return;
                }
                paneRoot.pendingMoveKey = itemRow.key;
                paneRoot.pendingMoveName = itemRow.effectiveTitle;
                ContentSettingsController.moveItemDown(itemRow.key);
            }

            function saveEdit(): void {
                ContentSettingsController.setItemTitle(itemRow.key, renameField.text);
                paneRoot.editingKey = "";
            }

            function cancelEdit(): void {
                paneRoot.editingKey = "";
            }

            width: customizationList.width
            implicitHeight: rowLayout.implicitHeight + Theme.spaceSm * 2
            z: itemRow.isDragging ? 10 : 0
            radius: Theme.radiusMd
            color: itemRow.isDragging ? Theme.surfaceHover : (itemRow.dimmed ? Theme.backgroundElevated :
                                                                               Theme.settingsCardBackground)

            border.color: itemRow.isDragging ? Theme.accent : (itemRow.activeFocus ? Theme.focusRingColor : (
                                                                                         Theme.highContrast
                                                                                         ? Theme.borderSubtle :
                                                                                           Theme.settingsCardBorder))
            border.width: itemRow.isDragging || itemRow.activeFocus ? Theme.focusRingWidth : Theme.borderWidth
            transform: Translate {
                y: itemRow.isDragging ? paneRoot.dragOffsetY : 0
            }
            focusPolicy: ListView.isCurrentItem ? Qt.StrongFocus : Qt.NoFocus
            Accessible.role: Accessible.ListItem
            Accessible.name: itemRow.effectiveTitle
            Accessible.description: itemRow.addonName + (itemRow.catalogType.length > 0 ? ", " + itemRow.catalogType :
                                                                                          "") + (itemRow.dimmed ? ", "
                                                                                                                  + qsTr("Hidden") :
                                                                                                                  "")

            onEditingChanged: {
                if (itemRow.editing) {
                    renameField.text = itemRow.customTitle;
                    renameField.forceInputFocus();
                    renameField.textInputItem.selectAll();
                }
            }

            onIndexChanged: {
                // Follow the moved row so keyboard focus and scroll stay
                // with the item instead of the numeric slot it left.
                if (paneRoot.pendingMoveKey.length > 0 && paneRoot.pendingMoveKey === itemRow.key) {
                    const movedName = paneRoot.pendingMoveName;
                    paneRoot.pendingMoveKey = "";
                    paneRoot.pendingMoveName = "";
                    customizationList.currentIndex = itemRow.index;
                    customizationList.positionViewAtIndex(itemRow.index, ListView.Contain);
                    itemRow.forceActiveFocus();
                    ThemeHelper.announce(itemRow, qsTr("Moved %1 to position %2 of %3").arg(movedName).arg(
                                             itemRow.index + 1).arg(customizationList.count), false);
                }
            }

            Keys.priority: Keys.BeforeItem

            Keys.onEscapePressed: event => {
                if (itemRow.editing) {
                    itemRow.cancelEdit();
                    event.accepted = true;
                }
            }

            Keys.onPressed: event => {
                if ((event.key === Qt.Key_Up || event.key === Qt.Key_Down) && (event.modifiers & Qt.ControlModifier)
                        !== 0) {
                    if (event.key === Qt.Key_Up) {
                        itemRow.moveUp();
                    } else {
                        itemRow.moveDown();
                    }
                    event.accepted = true;
                }
            }

            Rectangle {
                visible: itemRow.showDropBefore
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.topMargin: -Math.round(Theme.spaceSm / 2) - 1
                height: 2
                radius: 1
                color: Theme.accent
            }

            Rectangle {
                visible: itemRow.showDropAfter
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.bottomMargin: -Math.round(Theme.spaceSm / 2) - 1
                height: 2
                radius: 1
                color: Theme.accent
            }

            MouseArea {
                id: rowDragArea

                property real pressStartY: 0
                property bool dragStarted: false

                anchors.fill: parent
                cursorShape: (ContentSettingsController.canCustomize && !itemRow.editing) ? (dragStarted
                                                                                             ? Qt.ClosedHandCursor :
                                                                                               Qt.OpenHandCursor) :
                                                                                            Qt.ArrowCursor
                onPressed: mouse => {
                    rowDragArea.pressStartY = rowDragArea.mapToItem(customizationList, 0, mouse.y).y;
                    rowDragArea.dragStarted = false;
                }
                onPositionChanged: mouse => {
                    if (!pressed || !ContentSettingsController.canCustomize || itemRow.editing) {
                        return;
                    }
                    const currentY = rowDragArea.mapToItem(customizationList, 0, mouse.y).y;
                    const delta = currentY - rowDragArea.pressStartY;
                    if (!rowDragArea.dragStarted && Math.abs(delta) > 6) {
                        rowDragArea.dragStarted = true;
                        paneRoot.draggingKey = itemRow.key;
                        paneRoot.dragSourceIndex = itemRow.index;
                        paneRoot.dragTargetIndex = itemRow.index;
                    }
                    if (rowDragArea.dragStarted) {
                        paneRoot.dragOffsetY = delta;
                        const centerY = itemRow.y + itemRow.height * 0.5 + delta;
                        const clampedY = Math.max(1, Math.min(customizationList.contentHeight - 1, centerY));
                        const hitIndex = customizationList.indexAt(customizationList.width * 0.5, clampedY);
                        if (hitIndex >= 0) {
                            paneRoot.dragTargetIndex = hitIndex;
                        }
                    }
                }
                onReleased: {
                    if (rowDragArea.dragStarted) {
                        const targetIndex = paneRoot.dragTargetIndex;
                        if (targetIndex >= 0 && targetIndex !== itemRow.index) {
                            paneRoot.pendingMoveKey = itemRow.key;
                            paneRoot.pendingMoveName = itemRow.effectiveTitle;
                            ContentSettingsController.moveItemToRow(itemRow.key, targetIndex);
                        }
                        paneRoot.draggingKey = "";
                        paneRoot.dragSourceIndex = -1;
                        paneRoot.dragTargetIndex = -1;
                        paneRoot.dragOffsetY = 0;
                        rowDragArea.dragStarted = false;
                    }
                }
                onCanceled: {
                    if (rowDragArea.dragStarted) {
                        paneRoot.draggingKey = "";
                        paneRoot.dragSourceIndex = -1;
                        paneRoot.dragTargetIndex = -1;
                        paneRoot.dragOffsetY = 0;
                        rowDragArea.dragStarted = false;
                    }
                }
                onClicked: {
                    if (!rowDragArea.dragStarted) {
                        customizationList.currentIndex = itemRow.index;
                        itemRow.forceActiveFocus();
                    }
                }
            }

            RowLayout {
                id: rowLayout

                anchors.fill: parent
                anchors.leftMargin: Theme.spaceMd
                anchors.rightMargin: Theme.spaceMd
                anchors.topMargin: Theme.spaceSm
                anchors.bottomMargin: Theme.spaceSm
                spacing: Theme.spaceMd

                AppIcon {
                    visible: ContentSettingsController.canCustomize && !itemRow.editing
                    iconName: "sort-up-down"
                    iconSize: Theme.iconSm
                    tintColor: itemRow.isDragging ? Theme.accent : Theme.textMuted
                    Layout.alignment: Qt.AlignVCenter
                    Accessible.ignored: true
                }

                RowLayout {
                    spacing: Theme.spaceXxs
                    Layout.alignment: Qt.AlignVCenter

                    AppIconButton {
                        iconName: "chevron-up"
                        iconSize: Theme.iconMd
                        buttonSize: Theme.touchTargetMin
                        enabled: ContentSettingsController.canCustomize && itemRow.canMoveUp
                        tooltipText: qsTr("Move %1 up").arg(itemRow.effectiveTitle)
                        accessibleName: qsTr("Move %1 up").arg(itemRow.accessibleLabel)
                        onClicked: itemRow.moveUp()
                    }

                    AppIconButton {
                        iconName: "chevron-down"
                        iconSize: Theme.iconMd
                        buttonSize: Theme.touchTargetMin
                        enabled: ContentSettingsController.canCustomize && itemRow.canMoveDown
                        tooltipText: qsTr("Move %1 down").arg(itemRow.effectiveTitle)
                        accessibleName: qsTr("Move %1 down").arg(itemRow.accessibleLabel)
                        onClicked: itemRow.moveDown()
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs

                    ColumnLayout {
                        visible: !itemRow.editing
                        Layout.fillWidth: true
                        spacing: Theme.spaceXxs

                        Text {
                            Layout.fillWidth: true
                            text: itemRow.effectiveTitle
                            textFormat: Text.PlainText
                            color: itemRow.dimmed ? Theme.textMuted : Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spaceSm

                            Text {
                                text: itemRow.addonName
                                textFormat: Text.PlainText
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                elide: Text.ElideRight
                            }

                            AppBadge {
                                visible: itemRow.catalogType.length > 0
                                text: itemRow.catalogType
                                fillColor: Theme.controlBackground
                                labelColor: Theme.textSecondary
                                badgeRadius: Theme.radiusSm
                                horizontalPadding: Theme.spaceSm
                                Accessible.ignored: true
                            }

                            Text {
                                visible: itemRow.hasCustomTitle
                                text: qsTr("Default: %1").arg(itemRow.defaultTitle)
                                textFormat: Text.PlainText
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontCaption
                                elide: Text.ElideRight
                            }
                        }
                    }

                    RowLayout {
                        visible: itemRow.editing
                        Layout.fillWidth: true
                        spacing: Theme.spaceSm

                        AppTextField {
                            id: renameField

                            Layout.fillWidth: true
                            placeholderText: itemRow.defaultTitle
                            accessibleName: qsTr("Custom title for %1").arg(itemRow.accessibleLabel)
                            onSubmitted: itemRow.saveEdit()
                        }

                        AppButton {
                            variant: "primary"
                            buttonRadius: Theme.radiusPill
                            text: qsTr("Save")
                            accessibleName: qsTr("Save custom title for %1").arg(itemRow.accessibleLabel)
                            Accessible.defaultButton: true
                            onClicked: itemRow.saveEdit()
                        }

                        AppButton {
                            variant: "ghost"
                            buttonRadius: Theme.radiusPill
                            text: qsTr("Cancel")
                            accessibleName: qsTr("Cancel renaming %1").arg(itemRow.accessibleLabel)
                            onClicked: itemRow.cancelEdit()
                        }

                        AppButton {
                            visible: itemRow.hasCustomTitle
                            variant: "ghost"
                            buttonRadius: Theme.radiusPill
                            text: qsTr("Reset")
                            accessibleName: qsTr("Reset custom title for %1").arg(itemRow.accessibleLabel)
                            onClicked: {
                                ContentSettingsController.resetItemTitle(itemRow.key);
                                paneRoot.editingKey = "";
                            }
                        }
                    }
                }

                AppButton {
                    visible: !itemRow.editing && ContentSettingsController.canCustomize
                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Rename")
                    accessibleName: qsTr("Rename %1").arg(itemRow.accessibleLabel)
                    Layout.alignment: Qt.AlignVCenter
                    onClicked: paneRoot.editingKey = itemRow.key
                }

                AppCheckBox {
                    id: visibilityCheck

                    checked: itemRow.itemVisible
                    enabled: ContentSettingsController.canCustomize
                    Layout.alignment: Qt.AlignVCenter
                    Accessible.name: qsTr("Visible: %1").arg(itemRow.accessibleLabel)
                    onToggled: ContentSettingsController.setItemVisible(itemRow.key, checked)
                }
            }
        }
    }
}
