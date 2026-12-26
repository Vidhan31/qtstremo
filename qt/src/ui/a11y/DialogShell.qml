pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

// Shared modal-dialog shell: initial focus, Tab-loop ends, and focus
// capture/restore around the popup. Callers set titleText,
// firstFocusItem (falls back to firstTrapItem), and
// firstTrapItem/lastTrapItem for the loop ends; middle items are
// chained by the caller with KeyNavigation (the existing
// setInputKeyNavigationTab helpers on AppTextField). Content goes in
// contentItem as usual. Popup is not an Item, so Accessible cannot be
// set on this root: each dialog puts role Dialog and name titleText
// on its contentItem root instead.
T.Popup {
    id: dialogShellRoot

    property string titleText: ""
    property Item firstFocusItem: null
    property Item firstTrapItem: null
    property Item lastTrapItem: null
    property Item previouslyFocusedItem: null
    // Endpoints wired by the last wireTrap() call, so changing a trap
    // end clears the stale KeyNavigation links it left behind (e.g. the
    // previous row's checkbox or search field in the customization pane).
    property Item wiredFirstTrapItem: null
    property Item wiredLastTrapItem: null
    property bool modalCounted: false

    modal: true
    focus: true
    closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
    // Templates ships no default dimming visual; provide the shared
    // scrim so modal dialogs sit on a dimmed window (Qt docs:
    // Overlay.modal attached property).
    T.Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    function capturePreviousFocus(): void {
        // Popup is not an Item, so Window.window on this root warns
        // and yields nothing; read it through the content item.
        const win = contentItem !== null ? contentItem.Window.window : null;
        const focused = win !== null ? win.activeFocusItem : null;
        previouslyFocusedItem = (focused !== null && focused !== dialogShellRoot && focused !== contentItem) ? focused :
                                                                                                               null;
    }

    function restorePreviousFocus(): void {
        if (previouslyFocusedItem !== null) {
            previouslyFocusedItem.forceActiveFocus();
            previouslyFocusedItem = null;
        }
    }

    function wireTrap(): void {
        if (wiredFirstTrapItem !== null) {
            wiredFirstTrapItem.KeyNavigation.backtab = null;
        }
        if (wiredLastTrapItem !== null) {
            wiredLastTrapItem.KeyNavigation.tab = null;
        }
        wiredFirstTrapItem = null;
        wiredLastTrapItem = null;
        if (firstTrapItem !== null && lastTrapItem !== null) {
            firstTrapItem.KeyNavigation.backtab = lastTrapItem;
            lastTrapItem.KeyNavigation.tab = firstTrapItem;
            wiredFirstTrapItem = firstTrapItem;
            wiredLastTrapItem = lastTrapItem;
        }
    }

    Component.onCompleted: wireTrap()
    onFirstTrapItemChanged: wireTrap()
    onLastTrapItemChanged: wireTrap()

    onAboutToShow: capturePreviousFocus()
    onOpened: {
        if (!modalCounted) {
            modalCounted = true;
            A11y.modalOpened();
        }
        if (firstFocusItem !== null) {
            firstFocusItem.forceActiveFocus();
            return;
        }
        if (firstTrapItem !== null) {
            firstTrapItem.forceActiveFocus();
        }
    }
    onClosed: {
        if (modalCounted) {
            modalCounted = false;
            A11y.modalClosed();
        }
        restorePreviousFocus();
    }
    Component.onDestruction: {
        if (modalCounted) {
            modalCounted = false;
            A11y.modalClosed();
        }
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0.0
            to: 1.0
            duration: Theme.animFast
            easing.type: Easing.OutCubic
        }
    }

    exit: Transition {
        NumberAnimation {
            property: "opacity"
            from: 1.0
            to: 0.0
            duration: Theme.animFast
            easing.type: Easing.InCubic
        }
    }

    background: Rectangle {
        radius: Theme.radiusLg
        color: Theme.modalBackground
        border.color: Theme.modalBorder
        border.width: Theme.borderWidth
    }
}
