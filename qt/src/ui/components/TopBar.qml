pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Rectangle {
    id: topBarRoot

    property bool showSearchBar: true
    property bool isFullscreen: false
    property bool scrimActive: false
    property int leftInset: 0
    property string highlightedSuggestionMediaId: ""
    property string highlightedSuggestionMediaType: ""

    readonly property bool showRecentSearches: searchField.activeFocus && searchField.text.length === 0
                                               && SearchController.hasRecentSearches && !SearchController.hasSuggestions

    signal fullscreenToggleRequested
    signal quitRequested

    Connections {
        target: ProfilePickerController

        function onStateChanged(): void {
            if (ProfilePickerController.locked) {
                accountMenu.close();
                suggestionPopup.close();
            }
        }
    }

    function focusSearch(): void {
        if (topBarRoot.showSearchBar) {
            searchField.forceActiveFocus();
            searchField.selectAll();
        }
    }

    function submitSearchOrOpenSuggestion(): void {
        if (suggestionPopup.visible && suggestionList.currentIndex >= 0
                && topBarRoot.highlightedSuggestionMediaId.length > 0) {
            const mediaId = topBarRoot.highlightedSuggestionMediaId;
            const mediaType = topBarRoot.highlightedSuggestionMediaType;
            suggestionPopup.close();
            SearchController.openItem(mediaId, mediaType, "");
        } else if (topBarRoot.showRecentSearches && recentList.currentIndex >= 0) {
            const recentQuery = SearchController.recentSearches[recentList.currentIndex];
            suggestionPopup.close();
            SearchController.submitSearch(recentQuery);
        } else {
            const query = searchField.text;
            if (query.length === 0) {
                return;
            }
            suggestionPopup.close();
            SearchController.submitSearch(query);
        }
    }

    implicitHeight: Theme.topBarHeight
    color: topBarRoot.scrimActive ? (Theme.highContrast ? Theme.background : Theme.backgroundGlow) : "transparent"

    Behavior on color {
        enabled: !Theme.reducedMotion
        ColorAnimation {
            duration: Theme.animFast
        }
    }

    Item {
        anchors.fill: parent

        RowLayout {
            id: navButtons

            anchors.left: parent.left
            anchors.leftMargin: topBarRoot.leftInset + Theme.spaceXl
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceXs
            visible: NavigationState.canGoBack || NavigationState.canGoForward

            AppIconButton {
                iconName: "chevron-back"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                enabled: NavigationState.canGoBack
                tooltipText: qsTr("Back")
                accessibleName: qsTr("Back")
                onClicked: NavigationState.back()
            }

            AppIconButton {
                iconName: "chevron-forward"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                enabled: NavigationState.canGoForward
                tooltipText: qsTr("Forward")
                accessibleName: qsTr("Forward")
                onClicked: NavigationState.forward()
            }
        }

        // Centered on the window, independent of the side action groups, so
        // the search pill never shifts when back/forward appear or the
        // account button changes width. Shrinks before it can overlap them.
        Rectangle {
            id: searchPill

            readonly property bool keepFocusOnClick: true
            readonly property real sideReserve: Math.max(navButtons.visible ? topBarRoot.leftInset + navButtons.width : 0,
                                                         trailingActions.width) + Theme.spaceXl * 2

            visible: topBarRoot.showSearchBar
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(Math.round(220 * Theme.uiScale), Math.min(Theme.searchBarWidth, parent.width - sideReserve
                                                                      * 2))
            height: Theme.searchBarHeight
            radius: Theme.radiusPill
            color: searchField.activeFocus ? Theme.searchBarFocused : (searchPillHover.hovered ? Theme.overlayHover :
                                                                                                 Theme.searchBarBackground)

            border.color: searchField.activeFocus ? Theme.focusRing : (Theme.highContrast ? Theme.borderSubtle :
                                                                                            "transparent")
            border.width: searchField.activeFocus ? Theme.focusRingWidth : (Theme.highContrast ? Theme.borderWidth : 0)

            Behavior on color {
                enabled: !Theme.reducedMotion
                ColorAnimation {
                    duration: Theme.animFast
                }
            }

            HoverHandler {
                id: searchPillHover
            }

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.IBeamCursor
                onClicked: searchField.forceActiveFocus()
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceLg
                anchors.rightMargin: Theme.spaceXxs
                spacing: Theme.spaceSm

                // Plain TextInput (not T.TextField) so the field exposes
                // an editable-text interface to AT-SPI; see AppTextField.
                TextInput {
                    id: searchField

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    text: SearchController.query
                    color: Theme.textPrimary
                    selectionColor: Theme.accentSoft
                    selectedTextColor: Theme.textPrimary
                    verticalAlignment: TextInput.AlignVCenter
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    selectByMouse: true
                    activeFocusOnTab: true
                    Accessible.role: Accessible.EditableText
                    Accessible.focusable: true
                    Accessible.editable: !readOnly
                    Accessible.name: qsTr("Search or paste link")
                    Accessible.searchEdit: true

                    Text {
                        anchors.fill: parent
                        visible: searchField.text.length === 0 && searchField.preeditText.length === 0
                        enabled: false
                        text: qsTr("Search or paste link")
                        color: Theme.textSecondary
                        font: searchField.font
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        Accessible.ignored: true
                    }
                    Accessible.expandable: true
                    Accessible.expanded: suggestionPopup.visible
                    onTextEdited: {
                        suggestionList.currentIndex = -1;
                        recentList.currentIndex = -1;
                        SearchController.editQuery(searchField.text);
                    }
                    onAccepted: topBarRoot.submitSearchOrOpenSuggestion()
                    Keys.priority: Keys.BeforeItem
                    Keys.onDownPressed: event => {
                        if (SearchController.suggestionsModel.count > 0) {
                            suggestionList.currentIndex = Math.min(suggestionList.currentIndex + 1,
                                                                   SearchController.suggestionsModel.count - 1);
                            suggestionList.positionViewAtIndex(suggestionList.currentIndex, ListView.Contain);
                            event.accepted = true;
                        } else if (topBarRoot.showRecentSearches) {
                            recentList.currentIndex = Math.min(recentList.currentIndex + 1,
                                                               SearchController.recentSearches.length - 1);
                            recentList.positionViewAtIndex(recentList.currentIndex, ListView.Contain);
                            event.accepted = true;
                        }
                    }
                    Keys.onUpPressed: event => {
                        if (SearchController.suggestionsModel.count > 0) {
                            suggestionList.currentIndex = Math.max(suggestionList.currentIndex - 1, -1);
                            if (suggestionList.currentIndex >= 0) {
                                suggestionList.positionViewAtIndex(suggestionList.currentIndex, ListView.Contain);
                            }
                            event.accepted = true;
                        } else if (topBarRoot.showRecentSearches) {
                            recentList.currentIndex = Math.max(recentList.currentIndex - 1, -1);
                            if (recentList.currentIndex >= 0) {
                                recentList.positionViewAtIndex(recentList.currentIndex, ListView.Contain);
                            }
                            event.accepted = true;
                        }
                    }
                    Keys.onReturnPressed: event => {
                        topBarRoot.submitSearchOrOpenSuggestion();
                        event.accepted = true;
                    }
                    Keys.onEscapePressed: event => {
                        if (suggestionPopup.visible) {
                            suggestionPopup.close();
                        } else if (searchField.text.length > 0) {
                            searchField.clear();
                            suggestionList.currentIndex = -1;
                            recentList.currentIndex = -1;
                            SearchController.editQuery("");
                            SearchController.clearSuggestions();
                        } else {
                            searchField.focus = false;
                        }
                        event.accepted = true;
                    }
                }

                AppIconButton {
                    visible: searchField.text.length > 0
                    iconName: "close"
                    iconSize: Theme.iconSm
                    buttonSize: Theme.touchTargetMin
                    iconColor: Theme.textMuted
                    tooltipText: qsTr("Clear search")
                    onClicked: {
                        searchField.clear();
                        suggestionList.currentIndex = -1;
                        recentList.currentIndex = -1;
                        SearchController.editQuery("");
                        SearchController.clearSuggestions();
                        // The button hides itself once empty; keep typing
                        // focus in the field instead of dropping it.
                        searchField.forceActiveFocus();
                    }
                }

                AppIconButton {
                    iconName: "search"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    iconColor: searchField.text.length > 0 ? Theme.textSecondary : Theme.textMuted
                    tooltipText: searchField.text.length > 0 ? qsTr("Submit search") : qsTr("Focus search")
                    onClicked: {
                        if (searchField.text.length === 0) {
                            searchField.forceActiveFocus();
                        } else {
                            suggestionPopup.close();
                            SearchController.submitSearch(searchField.text);
                            searchField.forceActiveFocus();
                        }
                    }
                }
            }

            T.Popup {
                id: suggestionPopup

                parent: searchPill
                x: 0
                y: searchPill.height + Theme.spaceXs
                width: searchPill.width
                height: SearchController.hasSuggestions ? Math.min(Math.round(260 * Theme.uiScale),
                                                                   SearchController.suggestionsModel.count * 58
                                                                   + Theme.spaceSm * 2) : Math.min(Math.round(260
                                                                                                              * Theme.uiScale),
                                                                                                   SearchController.recentSearches.length
                                                                                                   * 42 + Theme.spaceLg
                                                                                                   * 2 + Theme.spaceMd)
                padding: Theme.spaceSm
                visible: topBarRoot.showSearchBar && searchField.activeFocus && (SearchController.hasSuggestions
                                                                                 || topBarRoot.showRecentSearches)
                closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutsideParent
                onVisibleChanged: {
                    if (!visible) {
                        suggestionList.currentIndex = -1;
                        recentList.currentIndex = -1;
                        topBarRoot.highlightedSuggestionMediaId = "";
                        topBarRoot.highlightedSuggestionMediaType = "";
                    }
                }

                background: PopupPanel {}

                contentItem: ColumnLayout {
                    spacing: Theme.spaceXxs

                    Text {
                        visible: topBarRoot.showRecentSearches
                        Layout.fillWidth: true
                        Layout.leftMargin: Theme.spaceSm
                        Layout.rightMargin: Theme.spaceSm
                        Layout.topMargin: Theme.spaceXs
                        Layout.bottomMargin: Theme.spaceXxs
                        text: qsTr("RECENT SEARCHES")
                        textFormat: Text.PlainText
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        font.weight: Font.DemiBold
                        font.letterSpacing: Theme.trackingEyebrow
                    }

                    ListView {
                        id: suggestionList

                        visible: SearchController.hasSuggestions
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        spacing: Theme.spaceXxs
                        currentIndex: -1
                        highlightFollowsCurrentItem: true
                        model: SearchController.suggestionsModel
                        boundsBehavior: Flickable.StopAtBounds

                        delegate: T.ItemDelegate {
                            id: suggestionItem

                            required property int index
                            required property string mediaId
                            required property string mediaType
                            required property string title
                            required property string releaseInfo
                            required property string posterSource

                            readonly property bool isHighlighted: suggestionList.currentIndex === suggestionItem.index

                            width: ListView.view.width
                            implicitHeight: 54
                            hoverEnabled: true
                            Accessible.role: Accessible.Button
                            Accessible.name: suggestionItem.releaseInfo.length > 0 ? qsTr("%1, %2").arg(
                                                                                         suggestionItem.title).arg(
                                                                                         suggestionItem.releaseInfo) :
                                                                                     suggestionItem.title
                            Accessible.selected: suggestionItem.isHighlighted
                            onHoveredChanged: {
                                if (suggestionItem.hovered) {
                                    suggestionList.currentIndex = suggestionItem.index;
                                }
                            }
                            onIsHighlightedChanged: {
                                if (suggestionItem.isHighlighted) {
                                    topBarRoot.highlightedSuggestionMediaId = suggestionItem.mediaId;
                                    topBarRoot.highlightedSuggestionMediaType = suggestionItem.mediaType;
                                }
                            }
                            onClicked: {
                                suggestionList.currentIndex = suggestionItem.index;
                                suggestionPopup.close();
                                SearchController.openItem(mediaId, mediaType, "");
                            }

                            background: Rectangle {
                                radius: Theme.radiusMd
                                color: suggestionItem.down ? Theme.overlayPressed : (suggestionItem.hovered
                                                                                     || suggestionItem.visualFocus
                                                                                     || suggestionItem.isHighlighted
                                                                                     ? Theme.overlayHover :
                                                                                       "transparent")
                                border.color: suggestionItem.visualFocus ? Theme.focusRingColor : (Theme.highContrast
                                                                                                   && suggestionItem.isHighlighted
                                                                                                   ? Theme.popupBorder :
                                                                                                     "transparent")
                                border.width: suggestionItem.visualFocus ? Theme.focusRingWidth : (Theme.highContrast
                                                                                                   && suggestionItem.isHighlighted
                                                                                                   ? Theme.borderWidth :
                                                                                                     0)
                            }

                            contentItem: RowLayout {
                                spacing: Theme.spaceMd

                                Rectangle {
                                    Layout.preferredWidth: 32
                                    Layout.preferredHeight: 44
                                    radius: Theme.radiusSm
                                    color: Theme.overlay
                                    clip: true

                                    Image {
                                        id: suggestionPosterImage

                                        anchors.fill: parent
                                        source: suggestionItem.posterSource
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                        cache: true
                                        mipmap: false
                                        sourceSize.width: ThemeHelper.cappedLogicalSize(32, Screen.devicePixelRatio,
                                                                                        128)
                                        sourceSize.height: ThemeHelper.cappedLogicalSize(44, Screen.devicePixelRatio,
                                                                                         128)
                                        visible: status === Image.Ready
                                        Accessible.ignored: true
                                    }

                                    AppIcon {
                                        anchors.centerIn: parent
                                        iconName: "movies"
                                        iconSize: Theme.iconSm
                                        tintColor: Theme.textMuted
                                        visible: suggestionPosterImage.status !== Image.Ready
                                    }
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: Theme.spaceXxs

                                    Text {
                                        Layout.fillWidth: true
                                        text: suggestionItem.title
                                        textFormat: Text.PlainText
                                        Accessible.ignored: true
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontBody
                                        font.weight: Font.Medium
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        Layout.fillWidth: true
                                        visible: suggestionItem.releaseInfo.length > 0
                                                 || suggestionItem.mediaType.length > 0
                                        text: suggestionItem.releaseInfo.length > 0 && suggestionItem.mediaType.length
                                              > 0 ? qsTr("%1, %2").arg(suggestionItem.mediaType).arg(
                                                        suggestionItem.releaseInfo) : (
                                                        suggestionItem.releaseInfo.length > 0
                                                        ? suggestionItem.releaseInfo : suggestionItem.mediaType)
                                        textFormat: Text.PlainText
                                        Accessible.ignored: true
                                        color: Theme.textMuted
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        elide: Text.ElideRight
                                    }
                                }
                            }
                        }
                    }

                    ListView {
                        id: recentList

                        visible: topBarRoot.showRecentSearches
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        spacing: Theme.spaceXxs
                        currentIndex: -1
                        highlightFollowsCurrentItem: true
                        model: SearchController.recentSearches
                        boundsBehavior: Flickable.StopAtBounds

                        delegate: T.ItemDelegate {
                            id: recentItem

                            required property int index
                            required property string modelData

                            width: ListView.view.width
                            implicitHeight: 38
                            hoverEnabled: true
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Recent search: %1").arg(recentItem.modelData)
                            Accessible.selected: recentList.currentIndex === recentItem.index
                            onHoveredChanged: {
                                if (recentItem.hovered) {
                                    recentList.currentIndex = recentItem.index;
                                }
                            }
                            onClicked: {
                                recentList.currentIndex = recentItem.index;
                                suggestionPopup.close();
                                SearchController.submitSearch(recentItem.modelData);
                            }

                            background: Rectangle {
                                radius: Theme.radiusMd
                                color: recentItem.down ? Theme.overlayPressed : (recentItem.hovered
                                                                                 || recentItem.visualFocus
                                                                                 || recentList.currentIndex
                                                                                 === recentItem.index
                                                                                 ? Theme.overlayHover : "transparent")
                                border.color: recentItem.visualFocus ? Theme.focusRingColor : (Theme.highContrast
                                                                                               && recentList.currentIndex
                                                                                               === recentItem.index
                                                                                               ? Theme.popupBorder :
                                                                                                 "transparent")
                                border.width: recentItem.visualFocus ? Theme.focusRingWidth : (Theme.highContrast
                                                                                               && recentList.currentIndex
                                                                                               === recentItem.index
                                                                                               ? Theme.borderWidth : 0)
                            }

                            contentItem: RowLayout {
                                spacing: Theme.spaceMd

                                AppIcon {
                                    iconName: "search"
                                    iconSize: Theme.iconMd
                                    tintColor: Theme.textMuted
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: recentItem.modelData
                                    textFormat: Text.PlainText
                                    Accessible.ignored: true
                                    color: Theme.textPrimary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontBody
                                    elide: Text.ElideRight
                                }
                            }
                        }
                    }
                }
            }
        }

        RowLayout {
            id: trailingActions

            anchors.right: parent.right
            anchors.rightMargin: Theme.spaceXl
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceSm

            AppIconButton {
                iconName: "link"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                iconColor: Theme.textSecondary
                tooltipText: qsTr("Play stream URL or magnet from clipboard")
                accessibleName: qsTr("Play from clipboard")
                onClicked: BridgeClient.playClipboardUrl()
            }

            AppIconButton {
                iconName: topBarRoot.isFullscreen ? "minimize" : "maximize"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                iconColor: Theme.textSecondary
                tooltipText: topBarRoot.isFullscreen ? qsTr("Exit Fullscreen") : qsTr("Fullscreen")
                accessibleName: topBarRoot.isFullscreen ? qsTr("Exit Fullscreen") : qsTr("Fullscreen")
                onClicked: topBarRoot.fullscreenToggleRequested()
            }

            T.Button {
                id: accountButton

                implicitWidth: implicitContentWidth + leftPadding + rightPadding
                implicitHeight: Theme.controlHeightMin
                topPadding: Theme.spaceXxs
                bottomPadding: Theme.spaceXxs
                leftPadding: Theme.spaceXxs
                rightPadding: Theme.spaceSm
                hoverEnabled: true
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: AuthController.authenticated ? qsTr("Account menu for %1").arg(AuthController.email) :
                                                                qsTr("Account menu")
                Accessible.expandable: true
                Accessible.expanded: accountMenu.opened
                onClicked: accountMenu.opened ? accountMenu.close() : accountMenu.open()

                background: Rectangle {
                    radius: Theme.radiusPill
                    color: accountButton.down || accountMenu.opened ? Theme.overlayPressed : (accountButton.hovered ? Theme.overlayHover :
                                                                                                                      "transparent")
                    border.color: accountButton.visualFocus ? Theme.focusRingColor : "transparent"
                    border.width: accountButton.visualFocus ? Theme.focusRingWidth : 0
                }

                contentItem: RowLayout {
                    id: accountRow

                    spacing: Theme.spaceXs

                    AppAvatar {
                        avatarSource: ProfilePickerController.activeProfileAvatarSource.length > 0
                                      ? ProfilePickerController.activeProfileAvatarSource : AuthController.avatarSource
                        avatarLetter: ProfilePickerController.activeProfileAvatarLetter.length > 0
                                      ? ProfilePickerController.activeProfileAvatarLetter : AuthController.avatarLetter
                        guest: AuthController.guest
                        avatarSize: 34
                    }

                    AppIcon {
                        iconName: accountMenu.opened ? "chevron-up" : "chevron-down"
                        iconSize: Theme.iconXs
                        tintColor: accountMenu.opened || accountButton.hovered ? Theme.textPrimary : Theme.textSecondary
                    }
                }

                T.Popup {
                    id: accountMenu

                    readonly property int outerMargin: Theme.spaceXs
                    readonly property real appWindowWidth: contentItem.Window.width
                    readonly property real appWindowHeight: contentItem.Window.height
                    // Right edge of the popup tracks the account button, which
                    // sits Theme.spaceXl from the window's right edge; top edge
                    // starts at or below the top bar.
                    readonly property real menuMaxWidth: Math.max(0, appWindowWidth - Theme.spaceXl - outerMargin)
                    readonly property real menuMaxHeight: Math.max(0, appWindowHeight - Theme.topBarHeight
                                                                   - Theme.spaceSm - outerMargin)

                    parent: accountButton
                    x: accountButton.width - width
                    y: accountButton.height + Theme.spaceSm
                    width: Math.max(0, Math.min(Math.round(260 * Theme.uiScale), accountMenu.menuMaxWidth))
                    height: Math.max(0, Math.min(accountMenuContent.implicitHeight + topPadding + bottomPadding,
                                                 accountMenu.menuMaxHeight))
                    padding: Theme.spaceSm
                    margins: outerMargin
                    modal: true
                    closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside

                    background: PopupPanel {}

                    contentItem: Flickable {
                        id: accountMenuFlickable

                        contentWidth: width
                        contentHeight: accountMenuContent.implicitHeight
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        T.ScrollBar.vertical: AppScrollBar {}

                        ColumnLayout {
                            id: accountMenuContent

                            width: accountMenuFlickable.width
                            spacing: Theme.spaceXxs

                            RowLayout {
                                Layout.fillWidth: true
                                Layout.margins: Theme.spaceSm
                                spacing: Theme.spaceMd

                                AppAvatar {
                                    avatarSource: ProfilePickerController.activeProfileAvatarSource.length > 0
                                                  ? ProfilePickerController.activeProfileAvatarSource :
                                                    AuthController.avatarSource
                                    avatarLetter: ProfilePickerController.activeProfileAvatarLetter.length > 0
                                                  ? ProfilePickerController.activeProfileAvatarLetter :
                                                    AuthController.avatarLetter
                                    guest: AuthController.guest
                                    avatarSize: 38
                                }

                                ColumnLayout {
                                    Layout.fillWidth: true
                                    spacing: Theme.spaceXxs

                                    Text {
                                        Layout.fillWidth: true
                                        text: AuthController.authenticated ? AuthController.email : qsTr(
                                                                                 "Guest Session")
                                        color: Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontBody
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }

                                    Text {
                                        text: {
                                            const accountText = AuthController.authenticated ? qsTr("Signed in") : qsTr(
                                                                                                   "Limited guest browsing");
                                            if (ProfilePickerController.activeProfileName.length > 0) {
                                                return qsTr("%1, %2").arg(ProfilePickerController.activeProfileName).arg(
                                                            accountText);
                                            }
                                            return accountText;
                                        }
                                        color: Theme.textMuted
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: Theme.borderWidth
                                color: Theme.popupDivider
                            }

                            AccountMenuItem {
                                visible: AuthController.authenticated
                                iconName: "home-outline"
                                text: qsTr("Switch / Manage Profiles")
                                onClicked: {
                                    accountMenu.close();
                                    ProfilePickerController.openPicker();
                                }
                            }

                            AccountMenuItem {
                                visible: AuthController.authenticated && ProfilePickerController.canLockProfile
                                iconName: "lock"
                                text: qsTr("Lock Profile")
                                onClicked: {
                                    accountMenu.close();
                                    ProfilePickerController.lockProfile();
                                }
                            }

                            AccountMenuItem {
                                iconName: "sort-up-down"
                                text: qsTr("Sync Now")
                                onClicked: {
                                    accountMenu.close();
                                    BridgeClient.syncNow();
                                }
                            }

                            AccountMenuItem {
                                visible: AuthController.authenticated
                                iconName: "download"
                                text: AuthController.dataExportLoading ? qsTr("Exporting Data…") : qsTr(
                                                                             "Export Account Data")
                                enabled: !AuthController.dataExportLoading
                                onClicked: {
                                    accountMenu.close();
                                    AuthController.exportAccountData();
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: Theme.borderWidth
                                color: Theme.popupDivider
                            }

                            AccountMenuItem {
                                iconName: "settings-outline"
                                text: qsTr("Settings")
                                onClicked: {
                                    accountMenu.close();
                                    NavigationState.selectTab(NavigationState.SettingsTab);
                                }
                            }

                            Rectangle {
                                Layout.fillWidth: true
                                Layout.preferredHeight: Theme.borderWidth
                                color: Theme.popupDivider
                            }

                            AccountMenuItem {
                                iconName: "exit"
                                text: AuthController.authenticated ? qsTr("Sign out") : qsTr("Sign in")
                                onClicked: {
                                    accountMenu.close();
                                    AuthController.logout();
                                }
                            }

                            AccountMenuItem {
                                iconName: "close"
                                text: qsTr("Quit Stremio")
                                onClicked: {
                                    accountMenu.close();
                                    topBarRoot.quitRequested();
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    component AccountMenuItem: AppButton {
        Layout.fillWidth: true
        variant: "ghost"
        horizontalAlignment: Qt.AlignLeft
        leftPadding: Theme.spaceSm
        rightPadding: Theme.spaceSm
        buttonRadius: Theme.radiusMd
    }
}
