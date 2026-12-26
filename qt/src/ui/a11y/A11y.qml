pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Single entry point for screen-reader announcements. Suppresses an
// immediate repeat of the last spoken message (an assertive
// re-announce of the same string is noise) for a short window, and
// only marks a message as spoken when ThemeHelper actually handed
// it to an assistive technology, so a message shown before a screen
// reader attaches is still announced afterwards. Callers whose
// prompt ends (a banner closes, a confirmation window expires) call
// reset() so the same message can be spoken at its next occurrence
// even inside the window.
QtObject {
    id: a11y

    property string lastMessage: ""
    property int openModalCount: 0

    function modalOpened(): void {
        openModalCount += 1;
    }

    function modalClosed(): void {
        openModalCount = Math.max(0, openModalCount - 1);
    }

    property Timer duplicateWindowTimer: Timer {
        interval: 5000
        repeat: false
        onTriggered: a11y.lastMessage = ""
    }

    function say(item: Item, message: string, assertive: bool): bool {
        if (item === null || message.length === 0 || message === lastMessage) {
            return false;
        }
        const delivered = ThemeHelper.announce(item, message, assertive);
        if (delivered) {
            lastMessage = message;
            duplicateWindowTimer.restart();
        }
        return delivered;
    }

    function reset(message: string): void {
        if (message === lastMessage) {
            lastMessage = "";
            duplicateWindowTimer.stop();
        }
    }

    function resetAll(): void {
        lastMessage = "";
        duplicateWindowTimer.stop();
    }
}
