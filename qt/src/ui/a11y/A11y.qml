pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Stremio

// Single entry point for screen-reader announcements. Suppresses an
// immediate repeat of the last spoken message (an assertive
// re-announce of the same string is noise) and only marks a message
// as spoken when ThemeHelper actually handed it to an assistive
// technology, so a message shown before a screen reader attaches is
// still announced afterwards.
QtObject {
    id: a11y

    property string lastMessage: ""

    function say(item: Item, message: string, assertive: bool): bool {
        if (item === null || message.length === 0 || message === lastMessage) {
            return false;
        }
        const delivered = ThemeHelper.announce(item, message, assertive);
        if (delivered) {
            lastMessage = message;
        }
        return delivered;
    }

    function reset(message: string): void {
        if (message === lastMessage) {
            lastMessage = "";
        }
    }

    function resetAll(): void {
        lastMessage = "";
    }
}
