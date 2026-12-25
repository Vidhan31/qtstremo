pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import Stremio

// Tunes discrete mouse-wheel scrolling independently from touchpad scrolling.
// - Discrete mouse wheels (phase == Qt.NoScrollPhase, including Linux Wayland
//   wheels where Qt can report device.type == TouchPad and non-zero pixelDelta)
//   use a short damped OutCubic ease-out (desktop browser feel, no long
//   touchpad-like coasting).
// - Phased touchpad gestures (pixelDelta != 0 && phase != Qt.NoScrollPhase)
//   scroll 1:1 scaled by touchpadScale and use the Flickable's own physics.
WheelHandler {
    id: smoothWheelRoot

    required property Flickable targetFlickable
    property T.ScrollBar verticalScrollBar: null

    // Separate mouse-wheel tuning knobs
    property int mousePixelsPerLine: 36
    property int mouseScrollDuration: 150

    // Separate touchpad tuning knob (1:1 finger tracking multiplier)
    property real touchpadScale: 1.0

    property real targetY: 0
    property real animStartY: 0

    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    orientation: Qt.Vertical
    blocking: true

    property NumberAnimation mouseScrollAnim: NumberAnimation {
        target: smoothWheelRoot.targetFlickable
        property: "contentY"
        duration: smoothWheelRoot.mouseScrollDuration
        easing.type: Easing.OutCubic
    }

    property Connections flickConnections: Connections {
        target: smoothWheelRoot.targetFlickable

        function onDraggingChanged(): void {
            if (smoothWheelRoot.targetFlickable.dragging && smoothWheelRoot.mouseScrollAnim.running) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onFlickStarted(): void {
            if (smoothWheelRoot.mouseScrollAnim.running) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onInteractiveChanged(): void {
            if (!smoothWheelRoot.targetFlickable.interactive && smoothWheelRoot.mouseScrollAnim.running) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onVisibleChanged(): void {
            if (!smoothWheelRoot.targetFlickable.visible && smoothWheelRoot.mouseScrollAnim.running) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onContentHeightChanged(): void {
            if (!smoothWheelRoot.mouseScrollAnim.running) {
                return;
            }
            const flick = smoothWheelRoot.targetFlickable;
            const maxY = flick.originY + Math.max(0, flick.contentHeight - flick.height);
            if (flick.contentHeight <= flick.height || smoothWheelRoot.targetY > maxY) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onHeightChanged(): void {
            if (!smoothWheelRoot.mouseScrollAnim.running) {
                return;
            }
            const flick = smoothWheelRoot.targetFlickable;
            const maxY = flick.originY + Math.max(0, flick.contentHeight - flick.height);
            if (flick.contentHeight <= flick.height || smoothWheelRoot.targetY > maxY) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }

        function onContentYChanged(): void {
            if (!smoothWheelRoot.mouseScrollAnim.running) {
                return;
            }
            const y = smoothWheelRoot.targetFlickable.contentY;
            const minBound = Math.min(smoothWheelRoot.animStartY, smoothWheelRoot.targetY) - 1.0;
            const maxBound = Math.max(smoothWheelRoot.animStartY, smoothWheelRoot.targetY) + 1.0;
            if (y < minBound || y > maxBound) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }
    }

    property Connections scrollBarConnections: Connections {
        target: smoothWheelRoot.verticalScrollBar

        function onPressedChanged(): void {
            if (smoothWheelRoot.verticalScrollBar !== null && smoothWheelRoot.verticalScrollBar.pressed
                    && smoothWheelRoot.mouseScrollAnim.running) {
                smoothWheelRoot.mouseScrollAnim.stop();
            }
        }
    }

    onWheel: event => {
        const flick = smoothWheelRoot.targetFlickable;
        if (flick === null || !flick.interactive || flick.contentHeight <= flick.height) {
            event.accepted = false;
            return;
        }
        if ((event.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) !== 0) {
            event.accepted = false;
            return;
        }
        const maxY = flick.originY + flick.contentHeight - flick.height;

        // Only treat an event as a direct 1:1 touchpad gesture when it carries
        // both non-zero pixelDelta and real scroll phases (Begin/Update/End/
        // Momentum). On Linux Wayland, Qt can report device.type == TouchPad
        // (4) alongside non-zero pixelDelta (±15px) even for discrete mouse
        // wheels, while leaving phase == Qt.NoScrollPhase (0).
        const isTouchpad = event.pixelDelta.y !== 0 && event.phase !== Qt.NoScrollPhase;

        if (isTouchpad) {
            if (Math.abs(event.pixelDelta.y) < Math.abs(event.pixelDelta.x)) {
                event.accepted = false;
                return;
            }
            if ((event.pixelDelta.y > 0 && flick.contentY <= flick.originY) || (event.pixelDelta.y < 0
                                                                                && flick.contentY >= maxY)) {
                event.accepted = false;
                return;
            }
            if (mouseScrollAnim.running) {
                mouseScrollAnim.stop();
            }
            if (flick.flicking) {
                flick.cancelFlick();
            }
            const touchDelta = event.pixelDelta.y * smoothWheelRoot.touchpadScale;
            flick.contentY = Math.max(flick.originY, Math.min(maxY, flick.contentY - touchDelta));
            event.accepted = true;
            return;
        }

        const notches = event.angleDelta.y !== 0 ? (event.angleDelta.y / 120.0) : (event.pixelDelta.y / 15.0);
        if (notches === 0) {
            event.accepted = false;
            return;
        }
        if ((notches > 0 && flick.contentY <= flick.originY) || (notches < 0 && flick.contentY >= maxY)) {
            event.accepted = false;
            return;
        }

        const stepUnitPx = Math.round(smoothWheelRoot.mousePixelsPerLine * Theme.uiScale) * Math.max(1,
                                                                                                     ThemeHelper.wheelScrollLines);
        const stepPx = Math.abs(notches) * stepUnitPx;
        const sign = notches > 0 ? 1 : -1;

        if (flick.flicking) {
            flick.cancelFlick();
        }

        const sameDirection = mouseScrollAnim.running && ((sign < 0 && smoothWheelRoot.targetY > flick.contentY) || (sign
                                                                                                                     > 0 && smoothWheelRoot.targetY
                                                                                                                     < flick.contentY));
        const baseY = sameDirection ? smoothWheelRoot.targetY : flick.contentY;
        const nextY = Math.max(flick.originY, Math.min(maxY, baseY - sign * stepPx));
        smoothWheelRoot.animStartY = flick.contentY;
        smoothWheelRoot.targetY = nextY;

        if (Theme.reducedMotion || smoothWheelRoot.mouseScrollDuration <= 0) {
            mouseScrollAnim.stop();
            flick.contentY = nextY;
            event.accepted = true;
            return;
        }

        mouseScrollAnim.from = flick.contentY;
        mouseScrollAnim.to = nextY;
        mouseScrollAnim.duration = smoothWheelRoot.mouseScrollDuration;
        mouseScrollAnim.restart();
        event.accepted = true;
    }
}
