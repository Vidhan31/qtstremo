pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

// Transparent Under-QML overlay root: zero opaque fill, rounded corners, blur,
// or scrolling wrappers so libmpv renders directly into the opaque #000000
// window backbuffer underneath. Controls hide via `visible: false` (never
// opacity 0) and stop all timers/animations when idle so 24fps playback only
// wakes at the video framerate.
Item {
    id: playerPageRoot

    property bool controlsVisible: true
    property bool keepControlsVisible: false
    property bool externalInteractionActive: false
    property bool statsVisible: false
    property bool isFullscreen: false
    property int titleBarInset: 0
    property real animatedSubMargin: 22
    property bool lastAnnouncedPaused: false
    property bool lastAnnouncedMuted: false
    property real lastAnnouncedSpeed: 1.0
    property real lastAnnouncedVolume: -1
    property bool hasAnnouncedMediaState: false
    property int displayedPositionSecs: 0
    property int lastSubtitleTrackId: -1
    signal fullscreenToggleRequested

    onControlsVisibleChanged: {
        if (controlsVisible) {
            playerPageRoot.syncDisplayedSeekState();
        }
    }

    function syncDisplayedSeekState(): void {
        if (seekSlider.pressed) {
            playerPageRoot.displayedPositionSecs = Math.max(0, Math.floor(seekSlider.value));
            return;
        }
        if (MpvPlayerController.duration > 0) {
            if (!MpvPlayerController.seeking) {
                seekSlider.value = Math.min(MpvPlayerController.duration, Math.max(0, MpvPlayerController.position));
            }
            playerPageRoot.displayedPositionSecs = Math.max(0, Math.floor(MpvPlayerController.position));
        } else {
            seekSlider.value = 0;
            playerPageRoot.displayedPositionSecs = 0;
        }
    }

    readonly property bool isOpeningStream: !MpvPlayerController.hasMedia && MpvPlayerController.openingTitle.length
                                            > 0 && MpvPlayerController.lastError.length === 0
    readonly property bool isSeeking: seekSlider.pressed
    readonly property bool anyPopupOpen: volumePopup.visible || audioPopup.visible || subtitlePopup.visible
                                         || speedPopup.visible || sleepPopup.visible || morePopup.visible
    readonly property bool textInputFocused: mediaUrlField.textInputItem !== null
                                             && mediaUrlField.textInputItem.activeFocus
    readonly property bool playerShortcutsEnabled: playerPageRoot.visible && playerPageRoot.enabled &&
                                                   !playerPageRoot.textInputFocused && !playerPageRoot.anyPopupOpen
    readonly property bool anyControlFocused: {
        const win = playerPageRoot.Window.window;
        const activeItem = win ? win.activeFocusItem : null;
        if (!activeItem || activeItem === playerPageRoot) {
            return false;
        }
        for (let item = activeItem; item; item = item.parent) {
            if (item === playerPageRoot) {
                return true;
            }
        }
        return false;
    }
    readonly property bool canAutoHideControls: MpvPlayerController.playing && !keepControlsVisible &&
                                                !externalInteractionActive && !isSeeking && !anyPopupOpen &&
                                                !anyControlFocused
    readonly property real maxPopupHeight: Math.max(180, playerPageRoot.height - playerPageRoot.titleBarInset - Theme.topBarHeight
                                                    - bottomBar.height - Theme.spaceLg)
    readonly property string mediaDisplayTitle: MpvPlayerController.openingTitle.length > 0
                                                ? MpvPlayerController.openingTitle : MpvPlayerController.mediaTitle
    readonly property string mediaStreamLabel: MpvPlayerController.streamLabel
    readonly property string volumeIconName: MpvPlayerController.muted || MpvPlayerController.volume <= 0
                                             ? "volume-mute" : (MpvPlayerController.volume < 50 ? "volume-low" :
                                                                                                  "volume-high")
    readonly property bool nonDefaultSpeed: Math.abs(MpvPlayerController.playbackSpeed - 1.0) >= 0.01
    readonly property bool hasActiveSubtitle: MpvPlayerController.activeSubtitleTrackId > 0
                                              || MpvPlayerController.activeSecondarySubtitleTrackId > 0
    readonly property bool timedNextEpisode: MpvPlayerController.nextEpisodePromptSeconds > 0
                                             && MpvPlayerController.duration > 0 && MpvPlayerController.position > 0
                                             && MpvPlayerController.duration - MpvPlayerController.position
                                             <= MpvPlayerController.nextEpisodePromptSeconds
    readonly property bool showNextEpisode: MpvPlayerController.hasNextEpisode && (controlsVisible
                                                                                   || MpvPlayerController.eofReached
                                                                                   || timedNextEpisode)
    readonly property int targetSubMargin: (MpvPlayerController.hasMedia && playerPageRoot.controlsVisible
                                            && playerPageRoot.height > 0) ? Math.max(22, Math.min(160, Math.round((
                                                                                                                      bottomBar.height
                                                                                                                      / playerPageRoot.height)
                                                                                                                  * 720.0)
                                                                                                  + 18)) : 22
    readonly property list<real> speedOptions: [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]
    readonly property list<string> digitSeekSequences: ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
    readonly property list<string> aspectRatioOptions: ["auto", "16:9", "21:9", "4:3", "stretch"]
    readonly property list<string> aspectRatioLabels: [qsTr("Auto"), qsTr("16:9"), qsTr("21:9"), qsTr("4:3"), qsTr(
            "Stretch")]
    readonly property list<int> rotationOptions: [0, 90, 180, 270]
    readonly property list<int> sleepValues: [0, 15, 30, 45, 60, 120, -1, -2]
    readonly property bool nonDefaultSessionControls: MpvPlayerController.aspectRatioOverride !== "auto" || Math.abs(
                                                          MpvPlayerController.panscan) > 0.001
                                                      || MpvPlayerController.videoRotation !== 0 || Math.abs(
                                                          MpvPlayerController.audioDelaySecs) > 0.001 || Math.abs(
                                                          MpvPlayerController.subDelaySecs) > 0.001
                                                      || MpvPlayerController.sessionDeinterlaceOverride.length > 0
                                                      || MpvPlayerController.hasSessionDebandOverride
    readonly property list<string> sleepLabels: [qsTr("Off"), qsTr("15 min"), qsTr("30 min"), qsTr("45 min"), qsTr(
            "1 hour"), qsTr("2 hours"), qsTr("End of episode"), qsTr("End of next episode")]
    readonly property string diagnosticsLabel: {
        if (!MpvPlayerController.backendAvailable) {
            return qsTr("No video backend");
        }
        let label = "";
        if (MpvPlayerController.activeRenderer.length > 0) {
            label = MpvPlayerController.activeRenderer;
        }
        if (MpvPlayerController.activeHwdec.length > 0) {
            label = label.length > 0 ? label + " • " + MpvPlayerController.activeHwdec :
                                       MpvPlayerController.activeHwdec;
        } else if (MpvPlayerController.softwareRenderer) {
            label = label.length > 0 ? label + " • " + qsTr("sw") : qsTr("sw");
        }
        if (MpvPlayerController.targetWidth > 0 && MpvPlayerController.targetHeight > 0) {
            const geom = qsTr("%1x%2 %3b").arg(MpvPlayerController.targetWidth).arg(
                      MpvPlayerController.targetHeight).arg(MpvPlayerController.targetBitDepth);
            label = label.length > 0 ? label + " • " + geom : geom;
        }
        if (MpvPlayerController.displayRefreshRate > 0) {
            const hz = qsTr("%1Hz").arg(Math.round(MpvPlayerController.displayRefreshRate));
            label = label.length > 0 ? label + " • " + hz : hz;
        }
        return label;
    }

    function formatTime(seconds: real): string {
        if (!(seconds >= 0) || seconds === Infinity) {
            return "0:00";
        }
        const total = Math.floor(seconds);
        const h = Math.floor(total / 3600);
        const m = Math.floor((total % 3600) / 60);
        const s = total % 60;
        const ss = s < 10 ? "0" + s : "" + s;
        if (h > 0) {
            const mm = m < 10 ? "0" + m : "" + m;
            return h + ":" + mm + ":" + ss;
        }
        return m + ":" + ss;
    }

    function formatAccessibleTime(seconds: real): string {
        if (!(seconds >= 0) || seconds === Infinity) {
            return qsTr("0 seconds");
        }
        const total = Math.floor(seconds);
        const h = Math.floor(total / 3600);
        const m = Math.floor((total % 3600) / 60);
        const s = total % 60;
        let text = "";
        if (h > 0) {
            text = h === 1 ? qsTr("1 hour") : qsTr("%1 hours").arg(h);
        }
        if (m > 0) {
            const mText = m === 1 ? qsTr("1 minute") : qsTr("%1 minutes").arg(m);
            text = text.length > 0 ? text + " " + mText : mText;
        }
        if (s > 0 || text.length === 0) {
            const sText = s === 1 ? qsTr("1 second") : qsTr("%1 seconds").arg(s);
            text = text.length > 0 ? text + " " + sText : sText;
        }
        return text;
    }

    function skipSegmentColor(kind: string): color {
        if (kind === "intro") {
            return Theme.playerSkipIntro;
        }
        if (kind === "recap") {
            return Theme.playerSkipRecap;
        }
        if (kind === "credits") {
            return Theme.playerSkipCredits;
        }
        if (kind === "preview") {
            return Theme.playerSkipPreview;
        }
        return Theme.playerSkipDefault;
    }

    function skipSegmentDisplayLabel(kind: string, fallbackLabel: string): string {
        if (kind === "intro") {
            return qsTr("Intro");
        }
        if (kind === "recap") {
            return qsTr("Recap");
        }
        if (kind === "credits") {
            return qsTr("Credits");
        }
        if (kind === "preview") {
            return qsTr("Preview");
        }
        return fallbackLabel;
    }

    function seekPreviewTextForTime(seconds: real): string {
        const formatted = playerPageRoot.formatTime(seconds);
        if (!(seconds >= 0) || seconds === Infinity) {
            return formatted;
        }
        let segKind = "";
        let segFallbackLabel = "";
        const segStarts = MpvPlayerController.skipSegmentStarts;
        const segEnds = MpvPlayerController.skipSegmentEnds;
        const segKinds = MpvPlayerController.skipSegmentKinds;
        const segLabels = MpvPlayerController.skipSegmentLabels;
        const segCount = Math.min(MpvPlayerController.skipSegmentCount, Math.min(segStarts.length, segEnds.length));
        for (let i = 0; i < segCount; ++i) {
            if (seconds >= segStarts[i] && seconds < segEnds[i]) {
                if (i < segKinds.length) {
                    segKind = segKinds[i];
                }
                if (i < segLabels.length) {
                    segFallbackLabel = segLabels[i];
                }
                break;
            }
        }
        const segLabel = playerPageRoot.skipSegmentDisplayLabel(segKind, segFallbackLabel);
        let chapterTitle = "";
        const chapTimes = MpvPlayerController.chapterTimes;
        const chapTitles = MpvPlayerController.chapterTitles;
        const chapCount = Math.min(MpvPlayerController.chapterCount, Math.min(chapTimes.length, chapTitles.length));
        for (let i = 0; i < chapCount; ++i) {
            if (chapTimes[i] <= seconds + 0.001) {
                chapterTitle = chapTitles[i];
            } else {
                break;
            }
        }
        let prefix = segLabel;
        if (chapterTitle !== "" && chapterTitle !== segLabel) {
            prefix = prefix !== "" ? prefix + " • " + chapterTitle : chapterTitle;
        }
        return prefix !== "" ? prefix + " • " + formatted : formatted;
    }

    function formatSpeed(bytesPerSec: real): string {
        if (!(bytesPerSec > 0)) {
            return "";
        }
        if (bytesPerSec >= 1048576) {
            const tenths = Math.round((bytesPerSec / 1048576) * 10);
            const whole = Math.floor(tenths / 10);
            const frac = tenths % 10;
            return whole + "." + frac + " MB/s";
        }
        if (bytesPerSec >= 1024) {
            return Math.round(bytesPerSec / 1024) + " KB/s";
        }
        return Math.round(bytesPerSec) + " B/s";
    }

    function bufferingBadgeText(): string {
        let text = "";
        if (MpvPlayerController.buffering) {
            const pct = MpvPlayerController.cacheBufferingPercent;
            text = pct > 0 && pct < 100 ? qsTr("Buffering %1%").arg(pct) : qsTr("Buffering");
        } else if (MpvPlayerController.seeking) {
            text = qsTr("Seeking");
        }
        const speed = playerPageRoot.formatSpeed(MpvPlayerController.cacheSpeedBytesPerSec);
        if (speed.length > 0 && (MpvPlayerController.buffering || MpvPlayerController.seeking)) {
            text = text.length > 0 ? text + " • " + speed : speed;
        }
        return text;
    }

    function torrentStatsText(): string {
        if (!MpvPlayerController.hasStreamStats) {
            return "";
        }
        let text = "";
        if (MpvPlayerController.streamProgress >= 0) {
            const pct = Math.max(0, Math.min(100, Math.round(MpvPlayerController.streamProgress)));
            text = pct + "%";
        }
        if (MpvPlayerController.streamDownloadSpeed.length > 0) {
            text = text.length > 0 ? text + " • " + MpvPlayerController.streamDownloadSpeed :
                                     MpvPlayerController.streamDownloadSpeed;
        }
        if (MpvPlayerController.streamPeerCount > 0) {
            const peers = qsTr("%1 peers").arg(MpvPlayerController.streamPeerCount);
            text = text.length > 0 ? text + " • " + peers : peers;
        }
        return text;
    }

    function revealControls(): void {
        playerPageRoot.controlsVisible = true;
        if (playerPageRoot.canAutoHideControls) {
            autoHideTimer.restart();
        } else {
            autoHideTimer.stop();
        }
    }

    function toggleKeepControlsVisible(): void {
        playerPageRoot.keepControlsVisible = !playerPageRoot.keepControlsVisible;
        A11y.say(playerPageRoot, playerPageRoot.keepControlsVisible ? qsTr("Controls pinned visible") : qsTr(
                                                                          "Controls auto-hide enabled"), false);
    }

    function closeAllPopups(): void {
        volumePopup.close();
        audioPopup.close();
        subtitlePopup.close();
        speedPopup.close();
        sleepPopup.close();
        morePopup.close();
    }

    function loadEnteredMedia(): void {
        const target = mediaUrlField.text;
        if (target.length > 0) {
            MpvPlayerController.loadMedia(target);
            playerPageRoot.forceActiveFocus();
        }
    }

    function handleBackOrEscape(): void {
        if (playerPageRoot.anyPopupOpen) {
            playerPageRoot.closeAllPopups();
            playerPageRoot.revealControls();
            return;
        }
        if (playerPageRoot.isFullscreen && SettingsController.escExitFullscreen) {
            playerPageRoot.fullscreenToggleRequested();
            return;
        }
        NavigationState.back();
    }

    function stepPlaybackSpeed(delta: int): void {
        const options = playerPageRoot.speedOptions;
        if (options.length === 0) {
            return;
        }
        let nearestIndex = 0;
        let smallestDiff = Math.abs(MpvPlayerController.playbackSpeed - options[0]);
        for (let i = 1; i < options.length; ++i) {
            const diff = Math.abs(MpvPlayerController.playbackSpeed - options[i]);
            if (diff < smallestDiff) {
                smallestDiff = diff;
                nearestIndex = i;
            }
        }
        const nextIndex = Math.max(0, Math.min(options.length - 1, nearestIndex + delta));
        MpvPlayerController.setPlaybackSpeed(options[nextIndex]);
        playerPageRoot.revealControls();
    }

    function toggleSubtitles(): void {
        const ids = MpvPlayerController.subtitleTrackIds;
        if (MpvPlayerController.activeSubtitleTrackId > 0) {
            playerPageRoot.lastSubtitleTrackId = MpvPlayerController.activeSubtitleTrackId;
            MpvPlayerController.selectSubtitleTrack(0);
            A11y.say(playerPageRoot, qsTr("Subtitles off"), false);
            playerPageRoot.revealControls();
            return;
        }
        let targetId = 0;
        for (let i = 0; i < ids.length; ++i) {
            if (ids[i] === playerPageRoot.lastSubtitleTrackId && ids[i] > 0) {
                targetId = ids[i];
                break;
            }
        }
        if (targetId <= 0) {
            for (let i = 0; i < ids.length; ++i) {
                if (ids[i] > 0) {
                    targetId = ids[i];
                    break;
                }
            }
        }
        if (targetId > 0) {
            MpvPlayerController.selectSubtitleTrack(targetId);
            const idx = ids.indexOf(targetId);
            const label = (idx >= 0 && idx < MpvPlayerController.subtitleTrackLabels.length)
                  ? MpvPlayerController.subtitleTrackLabels[idx] : qsTr("On");
            A11y.say(playerPageRoot, qsTr("Subtitles: %1").arg(label), false);
            playerPageRoot.revealControls();
        }
    }

    function cycleSubtitleTrack(): void {
        const ids = MpvPlayerController.subtitleTrackIds;
        const labels = MpvPlayerController.subtitleTrackLabels;
        if (ids.length === 0) {
            return;
        }
        let firstId = 0;
        let firstLabel = "";
        let nextId = 0;
        let nextLabel = "";
        let foundCurrent = false;
        let validCount = 0;
        const activeId = MpvPlayerController.activeSubtitleTrackId;
        for (let i = 0; i < ids.length; ++i) {
            const id = ids[i];
            if (id <= 0) {
                continue;
            }
            const label = i < labels.length ? labels[i] : qsTr("Track %1").arg(id);
            if (validCount === 0) {
                firstId = id;
                firstLabel = label;
            }
            if (foundCurrent && nextId === 0) {
                nextId = id;
                nextLabel = label;
            }
            if (id === activeId) {
                foundCurrent = true;
            }
            validCount += 1;
        }
        if (validCount === 0) {
            return;
        }
        if (!foundCurrent) {
            playerPageRoot.lastSubtitleTrackId = firstId;
            MpvPlayerController.selectSubtitleTrack(firstId);
            A11y.say(playerPageRoot, qsTr("Subtitles: %1").arg(firstLabel), false);
        } else if (nextId > 0) {
            playerPageRoot.lastSubtitleTrackId = nextId;
            MpvPlayerController.selectSubtitleTrack(nextId);
            A11y.say(playerPageRoot, qsTr("Subtitles: %1").arg(nextLabel), false);
        } else {
            playerPageRoot.lastSubtitleTrackId = activeId;
            MpvPlayerController.selectSubtitleTrack(0);
            A11y.say(playerPageRoot, qsTr("Subtitles off"), false);
        }
        playerPageRoot.revealControls();
    }

    function cycleAudioTrack(): void {
        const ids = MpvPlayerController.audioTrackIds;
        const labels = MpvPlayerController.audioTrackLabels;
        if (ids.length < 2) {
            return;
        }
        const currentIdx = ids.indexOf(MpvPlayerController.activeAudioTrackId);
        const nextIdx = (currentIdx + 1) % ids.length;
        const nextId = ids[nextIdx];
        const nextLabel = nextIdx < labels.length ? labels[nextIdx] : qsTr("Track %1").arg(nextId);
        MpvPlayerController.selectAudioTrack(nextId);
        A11y.say(playerPageRoot, qsTr("Audio: %1").arg(nextLabel), false);
        playerPageRoot.revealControls();
    }

    function seekToFraction(fraction: real): void {
        if (!MpvPlayerController.hasMedia || MpvPlayerController.duration <= 0) {
            return;
        }
        MpvPlayerController.seekAbsolute(MpvPlayerController.duration * fraction);
        playerPageRoot.revealControls();
    }

    // Minimalist menu row shared across Audio, Subtitle, Speed, and Sleep popups.
    component MenuOptionRow: T.AbstractButton {
        id: rowRoot

        property bool selected: false
        property string labelText: ""

        Layout.fillWidth: true
        implicitHeight: Math.max(Theme.touchTargetMin, Math.round(36 * Theme.uiScale))
        hoverEnabled: true
        focusPolicy: Qt.StrongFocus
        Accessible.role: Accessible.MenuItem
        Accessible.name: labelText

        background: Rectangle {
            radius: Theme.radiusMd
            color: !rowRoot.enabled ? "transparent" : (rowRoot.down ? Theme.overlayPressed : (rowRoot.hovered
                                                                                              ? Theme.overlayHover : (
                                                                                                    rowRoot.selected
                                                                                                    ? Theme.accentSoft :
                                                                                                      "transparent")))
            border.color: rowRoot.visualFocus ? Theme.focusRingColor : "transparent"
            border.width: rowRoot.visualFocus ? Theme.focusRingWidth : 0
        }

        contentItem: RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.spaceMd
            anchors.rightMargin: Theme.spaceSm
            spacing: Theme.spaceSm

            Text {
                Layout.fillWidth: true
                text: rowRoot.labelText
                textFormat: Text.PlainText
                color: !rowRoot.enabled ? Theme.textMuted : (rowRoot.selected ? Theme.accentBright : Theme.textPrimary)
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                font.weight: rowRoot.selected ? Font.DemiBold : Font.Normal
                elide: Text.ElideRight
                maximumLineCount: 1
                verticalAlignment: Text.AlignVCenter
            }

            AppIcon {
                visible: rowRoot.selected
                iconName: "checkmark"
                iconSize: Theme.iconSm
                tintColor: Theme.accentBright
            }
        }
    }

    component MenuSectionLabel: Text {
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Math.max(10, Math.round(11 * Theme.uiScale))
        font.weight: Font.DemiBold
        font.letterSpacing: Theme.trackingEyebrow
        font.capitalization: Font.AllUppercase
        leftPadding: Theme.spaceMd
        topPadding: Theme.spaceXxs
        bottomPadding: Theme.spaceXxs
    }

    // Center-zero bipolar slider with fine nudge buttons and a click-to-reset offset pill.
    component DelaySyncControl: ColumnLayout {
        id: delayRoot

        required property string labelText
        property string shortcutHint: ""
        required property double valueSecs
        required property double stepSecs
        required property double rangeSecs
        required property string accessibleLabel

        readonly property int valueMs: Math.round(valueSecs * 1000)
        readonly property bool isNonZero: Math.abs(valueSecs) > 0.001
        readonly property string formattedValue: (valueMs > 0 ? "+" : "") + valueMs + " ms"
        readonly property int buttonSize: Math.max(Theme.touchTargetMin, Math.round(32 * Theme.uiScale))

        signal stepped(double deltaSeconds)
        signal movedTo(double valueSeconds)
        signal resetRequested

        Layout.fillWidth: true
        spacing: Math.round(3 * Theme.uiScale)

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceXs

            Text {
                text: delayRoot.labelText
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                font.weight: Font.Medium
                elide: Text.ElideRight
            }

            Text {
                visible: delayRoot.shortcutHint.length > 0
                text: delayRoot.shortcutHint
                color: Theme.textMuted
                font.family: Theme.fontMono
                font.pixelSize: Math.max(10, Math.round(10 * Theme.uiScale))
            }

            Item {
                Layout.fillWidth: true
            }

            T.AbstractButton {
                id: resetPill

                enabled: delayRoot.isNonZero
                hoverEnabled: true
                focusPolicy: Qt.StrongFocus
                implicitWidth: offsetLabel.implicitWidth + Theme.spaceSm * 2
                implicitHeight: Math.round(22 * Theme.uiScale)
                Accessible.role: Accessible.Button
                Accessible.name: delayRoot.isNonZero ? qsTr("Reset %1 to 0 milliseconds").arg(
                                                           delayRoot.accessibleLabel) : qsTr("%1 is 0 milliseconds").arg(
                                                           delayRoot.accessibleLabel)
                T.ToolTip.visible: hovered && delayRoot.isNonZero
                T.ToolTip.text: qsTr("Click to reset to 0 ms")
                T.ToolTip.delay: 350
                onClicked: delayRoot.resetRequested()

                background: Rectangle {
                    radius: Theme.radiusPill
                    color: !delayRoot.isNonZero ? "transparent" : (resetPill.down ? Theme.accentPressed : (
                                                                                        resetPill.hovered
                                                                                        ? Theme.overlayHover :
                                                                                          Theme.accentSoft))
                    border.color: resetPill.visualFocus ? Theme.focusRingColor : "transparent"
                    border.width: resetPill.visualFocus ? Theme.focusRingWidth : 0
                }

                contentItem: Text {
                    id: offsetLabel

                    text: delayRoot.formattedValue
                    color: delayRoot.isNonZero ? Theme.accentBright : Theme.textPrimary
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontMicro
                    font.weight: delayRoot.isNonZero ? Font.DemiBold : Font.Normal
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceXs

            T.AbstractButton {
                id: minusBtn

                Layout.preferredWidth: delayRoot.buttonSize
                Layout.preferredHeight: delayRoot.buttonSize
                hoverEnabled: true
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Decrease %1 by %2 milliseconds").arg(delayRoot.accessibleLabel).arg(Math.round(
                                                                                                               delayRoot.stepSecs
                                                                                                               * 1000))
                onClicked: delayRoot.stepped(-delayRoot.stepSecs)

                background: Rectangle {
                    radius: Theme.radiusPill
                    color: minusBtn.down ? Theme.overlayPressed : (minusBtn.hovered ? Theme.settingsControlHover :
                                                                                      Theme.settingsControlBackground)
                    border.color: minusBtn.visualFocus ? Theme.focusRingColor : (Theme.highContrast ? Theme.border :
                                                                                                      "transparent")
                    border.width: minusBtn.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                }

                contentItem: Text {
                    text: "−"
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBodyLg
                    font.weight: Font.Medium
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }

            T.Slider {
                id: delaySlider

                readonly property real mappedPosition: ThemeHelper.systemRightToLeft ? (1 - position) : position

                Layout.fillWidth: true
                implicitHeight: delayRoot.buttonSize
                from: -delayRoot.rangeSecs
                to: delayRoot.rangeSecs
                stepSize: delayRoot.stepSecs
                value: Math.max(-delayRoot.rangeSecs, Math.min(delayRoot.rangeSecs, delayRoot.valueSecs))
                Accessible.name: delayRoot.accessibleLabel
                Accessible.onIncreaseAction: {
                    delaySlider.increase();
                    delayRoot.movedTo(delaySlider.value);
                }
                Accessible.onDecreaseAction: {
                    delaySlider.decrease();
                    delayRoot.movedTo(delaySlider.value);
                }
                onMoved: delayRoot.movedTo(value)

                background: Item {
                    x: delaySlider.leftPadding
                    y: delaySlider.topPadding + delaySlider.availableHeight / 2 - height / 2
                    width: delaySlider.availableWidth
                    height: Math.max(Theme.spaceSm, Math.round(10 * Theme.uiScale))

                    Rectangle {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        height: Theme.spaceXxs
                        radius: Theme.radiusXs
                        color: Theme.overlayPressed
                    }

                    Rectangle {
                        readonly property real centerX: parent.width / 2
                        readonly property real handleX: delaySlider.mappedPosition * parent.width

                        anchors.verticalCenter: parent.verticalCenter
                        x: Math.min(centerX, handleX)
                        width: Math.abs(handleX - centerX)
                        height: Theme.spaceXxs
                        radius: Theme.radiusXs
                        color: Theme.accent
                        visible: width > 1
                    }

                    Rectangle {
                        anchors.centerIn: parent
                        width: 2
                        height: Math.round(10 * Theme.uiScale)
                        radius: 1
                        color: delayRoot.isNonZero ? Theme.textMuted : Theme.textPrimary
                    }
                }

                handle: Rectangle {
                    x: delaySlider.leftPadding + delaySlider.mappedPosition * (delaySlider.availableWidth - width)
                    y: delaySlider.topPadding + delaySlider.availableHeight / 2 - height / 2
                    implicitWidth: Theme.iconSm
                    implicitHeight: Theme.iconSm
                    radius: Theme.radiusPill
                    color: delayRoot.isNonZero ? Theme.textPrimary : Theme.textSecondary
                    border.color: delaySlider.visualFocus ? Theme.focusRingColor : (delaySlider.pressed ? Theme.accent :
                                                                                                          "transparent")
                    border.width: delaySlider.visualFocus ? Theme.focusRingWidth : (delaySlider.pressed ? 2 : 0)
                    scale: Theme.reducedMotion ? 1.0 : (delaySlider.pressed ? 1.16 : (delaySlider.hovered ? 1.08 : 1.0))

                    Behavior on scale {
                        enabled: !Theme.reducedMotion
                        NumberAnimation {
                            duration: Theme.animFast
                        }
                    }
                }
            }

            T.AbstractButton {
                id: plusBtn

                Layout.preferredWidth: delayRoot.buttonSize
                Layout.preferredHeight: delayRoot.buttonSize
                hoverEnabled: true
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Increase %1 by %2 milliseconds").arg(delayRoot.accessibleLabel).arg(Math.round(
                                                                                                               delayRoot.stepSecs
                                                                                                               * 1000))
                onClicked: delayRoot.stepped(delayRoot.stepSecs)

                background: Rectangle {
                    radius: Theme.radiusPill
                    color: plusBtn.down ? Theme.overlayPressed : (plusBtn.hovered ? Theme.settingsControlHover :
                                                                                    Theme.settingsControlBackground)
                    border.color: plusBtn.visualFocus ? Theme.focusRingColor : (Theme.highContrast ? Theme.border :
                                                                                                     "transparent")
                    border.width: plusBtn.visualFocus ? Theme.focusRingWidth : Theme.borderWidth
                }

                contentItem: Text {
                    text: "+"
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBodyLg
                    font.weight: Font.Medium
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: delayRoot.buttonSize + Theme.spaceXs
            Layout.rightMargin: delayRoot.buttonSize + Theme.spaceXs

            Text {
                text: qsTr("Earlier")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Math.max(10, Math.round(10 * Theme.uiScale))
            }

            Item {
                Layout.fillWidth: true
            }

            Text {
                text: qsTr("Later")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Math.max(10, Math.round(10 * Theme.uiScale))
            }
        }
    }

    onTargetSubMarginChanged: {
        if (Theme.reducedMotion) {
            subMarginAnim.stop();
            playerPageRoot.animatedSubMargin = playerPageRoot.targetSubMargin;
            MpvPlayerController.setSubtitleBottomMargin(playerPageRoot.targetSubMargin);
        } else {
            subMarginAnim.from = playerPageRoot.animatedSubMargin;
            subMarginAnim.to = playerPageRoot.targetSubMargin;
            subMarginAnim.restart();
        }
    }

    onAnimatedSubMarginChanged: {
        MpvPlayerController.setSubtitleBottomMargin(Math.round(playerPageRoot.animatedSubMargin));
    }

    onKeepControlsVisibleChanged: {
        if (playerPageRoot.keepControlsVisible) {
            autoHideTimer.stop();
            playerPageRoot.controlsVisible = true;
        } else {
            playerPageRoot.revealControls();
        }
    }

    onAnyPopupOpenChanged: {
        if (playerPageRoot.anyPopupOpen) {
            autoHideTimer.stop();
        } else {
            playerPageRoot.revealControls();
        }
    }

    onAnyControlFocusedChanged: {
        if (playerPageRoot.anyControlFocused) {
            autoHideTimer.stop();
            playerPageRoot.controlsVisible = true;
        } else if (playerPageRoot.controlsVisible) {
            playerPageRoot.revealControls();
        } else {
            autoHideTimer.stop();
        }
    }

    focus: true
    Accessible.role: Accessible.Window
    Accessible.name: qsTr("Player")

    Component.onCompleted: {
        forceActiveFocus();
        playerPageRoot.animatedSubMargin = playerPageRoot.targetSubMargin;
        MpvPlayerController.setSubtitleBottomMargin(playerPageRoot.targetSubMargin);
        playerPageRoot.lastAnnouncedPaused = MpvPlayerController.paused;
        playerPageRoot.lastAnnouncedMuted = MpvPlayerController.muted;
        playerPageRoot.lastAnnouncedSpeed = MpvPlayerController.playbackSpeed;
        playerPageRoot.lastAnnouncedVolume = Math.round(MpvPlayerController.volume);
        playerPageRoot.hasAnnouncedMediaState = MpvPlayerController.hasMedia;
        const title = playerPageRoot.mediaDisplayTitle;
        A11y.say(playerPageRoot, title.length > 0 ? qsTr("%1 — player opened.").arg(title) : qsTr("Player opened."),
                 false);
    }

    Keys.onEscapePressed: playerPageRoot.handleBackOrEscape()
    Keys.onSpacePressed: {
        if (MpvPlayerController.hasMedia) {
            MpvPlayerController.togglePause();
            playerPageRoot.revealControls();
        }
    }
    Keys.onLeftPressed: function (event: KeyEvent) {
        if (MpvPlayerController.hasMedia) {
            const step = (event.modifiers & Qt.ShiftModifier) ? MpvPlayerController.seekStepSeconds :
                                                                MpvPlayerController.shortSeekStepSeconds;
            MpvPlayerController.seekRelative(-step);
            playerPageRoot.revealControls();
        }
    }
    Keys.onRightPressed: function (event: KeyEvent) {
        if (MpvPlayerController.hasMedia) {
            const step = (event.modifiers & Qt.ShiftModifier) ? MpvPlayerController.seekStepSeconds :
                                                                MpvPlayerController.shortSeekStepSeconds;
            MpvPlayerController.seekRelative(step);
            playerPageRoot.revealControls();
        }
    }
    Keys.onUpPressed: {
        if (MpvPlayerController.hasMedia) {
            MpvPlayerController.setVolume(MpvPlayerController.volume + 5);
            playerPageRoot.revealControls();
        }
    }
    Keys.onDownPressed: {
        if (MpvPlayerController.hasMedia) {
            MpvPlayerController.setVolume(MpvPlayerController.volume - 5);
            playerPageRoot.revealControls();
        }
    }
    Keys.onPressed: function (event: KeyEvent) {
        if (event.key === Qt.Key_PageUp && MpvPlayerController.chapterCount > 0) {
            if (MpvPlayerController.nextChapter()) {
                playerPageRoot.revealControls();
            }
            event.accepted = true;
        } else if (event.key === Qt.Key_PageDown && MpvPlayerController.chapterCount > 0) {
            if (MpvPlayerController.previousChapter()) {
                playerPageRoot.revealControls();
            }
            event.accepted = true;
        }
    }

    // Scoped player shortcuts (WCAG 2.1.4: disabled whenever a text input or popup is open).
    Shortcut {
        sequences: ["M"]
        enabled: playerPageRoot.playerShortcutsEnabled
        onActivated: {
            MpvPlayerController.toggleMute();
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["F"]
        enabled: playerPageRoot.playerShortcutsEnabled
        onActivated: {
            playerPageRoot.fullscreenToggleRequested();
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["K"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.togglePause();
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["J"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.seekRelative(-MpvPlayerController.seekStepSeconds);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["L"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.seekRelative(MpvPlayerController.seekStepSeconds);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["I"]
        enabled: playerPageRoot.playerShortcutsEnabled
        onActivated: {
            playerPageRoot.statsVisible = !playerPageRoot.statsVisible;
            if (playerPageRoot.statsVisible) {
                playerPageRoot.revealControls();
            }
        }
    }

    Shortcut {
        sequences: ["S"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.skipSegmentVisible
        onActivated: {
            MpvPlayerController.skipActiveSegment();
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["Shift+P"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.chapterCount > 0
        onActivated: {
            if (MpvPlayerController.previousChapter()) {
                playerPageRoot.revealControls();
            }
        }
    }

    Shortcut {
        sequences: ["Shift+N"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.chapterCount > 0
        onActivated: {
            if (MpvPlayerController.nextChapter()) {
                playerPageRoot.revealControls();
            }
        }
    }

    Shortcut {
        sequences: ["N"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasNextEpisode
        onActivated: MpvPlayerController.playNextEpisode()
    }

    Shortcut {
        sequences: ["Z"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.stepSubDelay(-0.1);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["X"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.stepSubDelay(0.1);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["["]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.stepAudioDelay(-0.05);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["]"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: {
            MpvPlayerController.stepAudioDelay(0.05);
            playerPageRoot.revealControls();
        }
    }

    Shortcut {
        sequences: ["<"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: playerPageRoot.stepPlaybackSpeed(-1)
    }

    Shortcut {
        sequences: [">"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: playerPageRoot.stepPlaybackSpeed(1)
    }

    Shortcut {
        sequences: ["C"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: playerPageRoot.toggleSubtitles()
    }

    Shortcut {
        sequences: ["V"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: playerPageRoot.cycleSubtitleTrack()
    }

    Shortcut {
        sequences: ["B"]
        enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
        onActivated: playerPageRoot.cycleAudioTrack()
    }

    Repeater {
        model: playerPageRoot.digitSeekSequences

        delegate: Shortcut {
            required property int index
            required property string modelData

            sequences: [modelData]
            enabled: playerPageRoot.playerShortcutsEnabled && MpvPlayerController.hasMedia
                     && MpvPlayerController.duration > 0
            onActivated: playerPageRoot.seekToFraction(index / 10.0)
        }
    }

    NumberAnimation {
        id: subMarginAnim

        target: playerPageRoot
        property: "animatedSubMargin"
        duration: Theme.animNormal
        easing.type: Easing.OutCubic
    }

    Connections {
        target: MpvPlayerController

        function onMediaStateChanged(): void {
            if (MpvPlayerController.hasMedia) {
                if (!playerPageRoot.hasAnnouncedMediaState) {
                    playerPageRoot.lastAnnouncedPaused = MpvPlayerController.paused;
                    playerPageRoot.lastAnnouncedSpeed = MpvPlayerController.playbackSpeed;
                    playerPageRoot.lastAnnouncedMuted = MpvPlayerController.muted;
                    playerPageRoot.lastAnnouncedVolume = Math.round(MpvPlayerController.volume);
                    playerPageRoot.hasAnnouncedMediaState = true;
                }
            } else {
                playerPageRoot.hasAnnouncedMediaState = false;
                volumeAnnounceTimer.stop();
            }
        }

        function onPlaybackStateChanged(): void {
            if (playerPageRoot.canAutoHideControls) {
                autoHideTimer.restart();
            } else {
                autoHideTimer.stop();
                playerPageRoot.controlsVisible = true;
            }
            if (MpvPlayerController.hasMedia && playerPageRoot.hasAnnouncedMediaState) {
                if (MpvPlayerController.paused !== playerPageRoot.lastAnnouncedPaused) {
                    playerPageRoot.lastAnnouncedPaused = MpvPlayerController.paused;
                    A11y.say(playerPageRoot, MpvPlayerController.paused ? qsTr("Paused") : qsTr("Playing"), false);
                }
                if (Math.abs(MpvPlayerController.playbackSpeed - playerPageRoot.lastAnnouncedSpeed) >= 0.01) {
                    playerPageRoot.lastAnnouncedSpeed = MpvPlayerController.playbackSpeed;
                    A11y.say(playerPageRoot, qsTr("Playback speed %1×").arg(MpvPlayerController.playbackSpeed), false);
                }
            }
        }

        function onPositionChanged(): void {
            if (playerPageRoot.controlsVisible && !seekSlider.pressed && !MpvPlayerController.seeking
                    && MpvPlayerController.duration > 0) {
                seekSlider.value = MpvPlayerController.position;
                const secs = Math.max(0, Math.floor(MpvPlayerController.position));
                if (secs !== playerPageRoot.displayedPositionSecs) {
                    playerPageRoot.displayedPositionSecs = secs;
                }
            }
        }

        function onDurationChanged(): void {
            playerPageRoot.syncDisplayedSeekState();
        }

        function onAudioStateChanged(): void {
            if (!volumeSlider.pressed) {
                volumeSlider.value = MpvPlayerController.volume;
            }
            if (MpvPlayerController.muted !== playerPageRoot.lastAnnouncedMuted) {
                playerPageRoot.lastAnnouncedMuted = MpvPlayerController.muted;
                volumeAnnounceTimer.stop();
                A11y.say(playerPageRoot, MpvPlayerController.muted ? qsTr("Muted") : qsTr("Unmuted"), false);
                return;
            }
            const roundedVolume = Math.round(MpvPlayerController.volume);
            if (roundedVolume !== playerPageRoot.lastAnnouncedVolume && !MpvPlayerController.muted) {
                volumeAnnounceTimer.restart();
            }
        }

        function onStatusMessageChanged(): void {
            if (MpvPlayerController.statusMessage.length > 0) {
                statusDismissTimer.restart();
            } else {
                statusDismissTimer.stop();
            }
        }

        function onChapterNavigated(chapterIndex: int, title: string): void {
            const label = title.length > 0 ? qsTr("Chapter %1: %2").arg(chapterIndex + 1).arg(title) : qsTr(
                                                 "Chapter %1").arg(chapterIndex + 1);
            A11y.say(playerPageRoot, label, false);
        }
    }

    Timer {
        id: autoHideTimer

        interval: 3000
        repeat: false
        running: false
        onTriggered: {
            if (playerPageRoot.canAutoHideControls) {
                playerPageRoot.controlsVisible = false;
            }
        }
    }

    Timer {
        id: volumeAnnounceTimer

        interval: 250
        repeat: false
        running: false
        onTriggered: {
            const roundedVolume = Math.round(MpvPlayerController.volume);
            if (roundedVolume !== playerPageRoot.lastAnnouncedVolume && !MpvPlayerController.muted) {
                playerPageRoot.lastAnnouncedVolume = roundedVolume;
                A11y.say(playerPageRoot, qsTr("Volume %1 percent").arg(roundedVolume), false);
            }
        }
    }

    Timer {
        id: statusDismissTimer

        interval: 4000
        repeat: false
        running: false
        onTriggered: MpvPlayerController.clearStatusMessage()
    }

    HoverHandler {
        id: pointerHover

        cursorShape: (!playerPageRoot.controlsVisible && MpvPlayerController.hasMedia) ? Qt.BlankCursor : Qt.ArrowCursor
        onPointChanged: playerPageRoot.revealControls()
    }

    TapHandler {
        onTapped: {
            if (playerPageRoot.anyPopupOpen) {
                playerPageRoot.closeAllPopups();
                return;
            }
            if (MpvPlayerController.hasMedia) {
                if (playerPageRoot.controlsVisible && MpvPlayerController.playing &&
                        !playerPageRoot.keepControlsVisible) {
                    autoHideTimer.stop();
                    if (playerPageRoot.anyControlFocused) {
                        playerPageRoot.forceActiveFocus();
                    }
                    playerPageRoot.controlsVisible = false;
                } else {
                    playerPageRoot.revealControls();
                }
            }
        }

        onDoubleTapped: {
            if (MpvPlayerController.hasMedia && !playerPageRoot.anyPopupOpen) {
                playerPageRoot.fullscreenToggleRequested();
                playerPageRoot.revealControls();
            }
        }
    }

    WheelHandler {
        enabled: MpvPlayerController.hasMedia && !playerPageRoot.anyPopupOpen
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        onWheel: function (wheel: WheelEvent) {
            const deltaY = wheel.angleDelta.y;
            if (deltaY !== 0) {
                MpvPlayerController.setVolume(MpvPlayerController.volume + (deltaY > 0 ? 5 : -5));
                playerPageRoot.revealControls();
            }
        }
    }

    // Center buffering indicator (remains visible even when HUD is auto-hidden)
    ColumnLayout {
        anchors.centerIn: parent
        spacing: Theme.spaceSm
        visible: MpvPlayerController.hasMedia && MpvPlayerController.buffering

        AppBusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 44
            implicitHeight: 44
            indicatorColor: Theme.textPrimary
            accessibleLabel: qsTr("Buffering")
        }

        Text {
            Layout.alignment: Qt.AlignHCenter
            visible: !playerPageRoot.controlsVisible && playerPageRoot.bufferingBadgeText().length > 0
            text: playerPageRoot.bufferingBadgeText()
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            font.weight: Font.Medium
        }
    }

    // Floating top HUD bar with smooth gradient scrim (starts behind titleBarInset
    // so the transparent CustomTitleBar blends with zero seam).
    Item {
        id: topBar

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceXl
        visible: playerPageRoot.controlsVisible

        Rectangle {
            anchors.fill: parent
            Accessible.ignored: true

            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: Theme.playerScrimTop
                }
                GradientStop {
                    position: 0.55
                    color: Theme.playerScrimTopMid
                }
                GradientStop {
                    position: 1.0
                    color: "transparent"
                }
            }
        }

        // Absorb taps on empty header space so they don't hide controls.
        TapHandler {}

        RowLayout {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.topMargin: playerPageRoot.titleBarInset
            anchors.leftMargin: Theme.spaceLg
            anchors.rightMargin: Theme.spaceLg
            height: Theme.topBarHeight
            spacing: Theme.spaceMd

            AppIconButton {
                iconName: "chevron-back"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Close Player")
                onClicked: NavigationState.back()
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2

                Text {
                    Layout.fillWidth: true
                    text: playerPageRoot.mediaDisplayTitle.length > 0 ? playerPageRoot.mediaDisplayTitle : qsTr(
                                                                            "Player")
                    textFormat: Text.PlainText
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBodyLg
                    font.weight: Font.DemiBold
                    maximumLineCount: 1
                    elide: Text.ElideRight
                }

                Text {
                    visible: playerPageRoot.mediaStreamLabel.length > 0
                    Layout.fillWidth: true
                    text: playerPageRoot.mediaStreamLabel
                    textFormat: Text.PlainText
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMicro
                    maximumLineCount: 1
                    elide: Text.ElideRight
                }
            }

            AppBadge {
                visible: MpvPlayerController.buffering || MpvPlayerController.seeking
                text: playerPageRoot.bufferingBadgeText()
            }

            AppBadge {
                visible: MpvPlayerController.hasStreamStats && playerPageRoot.torrentStatsText().length > 0
                text: playerPageRoot.torrentStatsText()
            }

            AppBadge {
                visible: MpvPlayerController.sleepTimerLabel.length > 0
                text: MpvPlayerController.sleepTimerLabel
            }

            AppBadge {
                visible: playerPageRoot.statsVisible && playerPageRoot.diagnosticsLabel.length > 0
                text: playerPageRoot.diagnosticsLabel
            }
        }
    }

    // Playback error, fallback warning, or auto-dismissing status notice
    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm
        visible: (MpvPlayerController.lastError.length > 0 || MpvPlayerController.statusMessage.length > 0) || (
                     playerPageRoot.controlsVisible && MpvPlayerController.fallbackWarning.length > 0)
        color: Theme.panelScrim
        border.width: Theme.borderWidth
        border.color: MpvPlayerController.lastError.length > 0 ? Theme.danger : (
                                                                     MpvPlayerController.fallbackWarning.length > 0
                                                                     && MpvPlayerController.statusMessage.length === 0
                                                                     ? Theme.warningBorder : Theme.borderSubtle)
        radius: Theme.radiusMd
        implicitWidth: Math.min(parent.width - Theme.spaceXl * 2, noticeRow.implicitWidth + Theme.spaceLg * 2)
        implicitHeight: Math.max(Theme.touchTargetMin, noticeRow.implicitHeight + Theme.spaceXs * 2)

        RowLayout {
            id: noticeRow

            anchors.centerIn: parent
            width: Math.min(playerPageRoot.width - Theme.spaceXl * 2 - Theme.spaceLg * 2, implicitWidth)
            spacing: Theme.spaceSm

            Text {
                Layout.fillWidth: true
                text: MpvPlayerController.lastError.length > 0 ? MpvPlayerController.lastError : (
                                                                     MpvPlayerController.statusMessage.length > 0
                                                                     ? MpvPlayerController.statusMessage :
                                                                       MpvPlayerController.fallbackWarning)
                textFormat: Text.PlainText
                color: MpvPlayerController.lastError.length > 0 ? Theme.danger : (
                                                                      MpvPlayerController.statusMessage.length === 0
                                                                      && MpvPlayerController.fallbackWarning.length > 0
                                                                      ? Theme.warning : Theme.textPrimary)
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
            }

            AppIconButton {
                visible: MpvPlayerController.lastError.length > 0
                iconName: "close"
                iconSize: Theme.iconSm
                buttonSize: Theme.touchTargetMin
                tooltipText: qsTr("Dismiss error")
                onClicked: MpvPlayerController.clearError()
            }
        }
    }

    // Contextual action prompts (Skip Intro/Recap/Credits/Preview and Next Episode)
    RowLayout {
        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceXl
        anchors.bottom: parent.bottom
        anchors.bottomMargin: (playerPageRoot.controlsVisible && MpvPlayerController.hasMedia ? bottomBar.height
                                                                                                + Theme.spaceSm :
                                                                                                Theme.space2xl)
        spacing: Theme.spaceSm
        visible: MpvPlayerController.hasMedia && (MpvPlayerController.skipSegmentVisible
                                                  || playerPageRoot.showNextEpisode)

        AppButton {
            variant: "primary"
            buttonRadius: Theme.radiusPill
            visible: MpvPlayerController.skipSegmentVisible
            text: MpvPlayerController.skipSegmentLabel.length > 0 ? MpvPlayerController.skipSegmentLabel : qsTr("Skip")
            onClicked: {
                MpvPlayerController.skipActiveSegment();
                playerPageRoot.revealControls();
            }
        }

        AppButton {
            variant: "secondary"
            buttonRadius: Theme.radiusPill
            visible: playerPageRoot.showNextEpisode
            text: MpvPlayerController.nextEpisodeTitle.length > 0 ? qsTr("Next: %1").arg(
                                                                        MpvPlayerController.nextEpisodeTitle) : qsTr(
                                                                        "Next Episode")
            onClicked: MpvPlayerController.playNextEpisode()
        }
    }

    // Clean opening/loading state while a stream resolves before libmpv starts
    ColumnLayout {
        anchors.centerIn: parent
        spacing: Theme.spaceMd
        visible: playerPageRoot.isOpeningStream

        AppBusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            implicitWidth: 44
            implicitHeight: 44
            indicatorColor: Theme.textPrimary
            accessibleLabel: qsTr("Opening stream")
        }

        Text {
            Layout.alignment: Qt.AlignHCenter
            Layout.maximumWidth: Math.max(200, playerPageRoot.width - Theme.spaceXl * 2)
            text: playerPageRoot.mediaDisplayTitle
            textFormat: Text.PlainText
            color: Theme.textPrimary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontBodyLg
            font.weight: Font.DemiBold
            horizontalAlignment: Text.AlignHCenter
            elide: Text.ElideRight
            maximumLineCount: 1
        }

        Text {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Opening stream…")
            color: Theme.textSecondary
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            horizontalAlignment: Text.AlignHCenter
        }
    }

    // Empty-state card (manual URL test launcher gated to debug builds or env opt-in)
    Rectangle {
        anchors.centerIn: parent
        visible: !MpvPlayerController.hasMedia && !playerPageRoot.isOpeningStream
        width: Math.min(parent.width - Theme.spaceXl * 2, Theme.dialogWidthLg)
        implicitHeight: emptyContent.implicitHeight + Theme.spaceXl * 2
        color: Theme.modalBackground
        border.width: Theme.borderWidth
        border.color: Theme.modalBorder
        radius: Theme.radiusLg

        ColumnLayout {
            id: emptyContent

            anchors.fill: parent
            anchors.margins: Theme.spaceXl
            spacing: Theme.spaceMd

            Text {
                Layout.fillWidth: true
                text: MpvPlayerController.backendAvailable ? (MpvPlayerController.lastError.length > 0 ? qsTr(
                                                                                                             "Could not start playback") :
                                                                                                         qsTr("Ready to play")) :
                                                             qsTr("Video playback unavailable")
                color: Theme.textPrimary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontH2
                font.weight: Font.DemiBold
                horizontalAlignment: Text.AlignHCenter
            }

            Text {
                Layout.fillWidth: true
                text: MpvPlayerController.backendAvailable ? (MpvPlayerController.debugMediaInputEnabled ? qsTr(
                                                                                                               "Waiting for stream launch, or enter a local video path / HTTP(S) URL.") :
                                                                                                           qsTr("Waiting for stream launch.")) :
                                                             qsTr("The embedded video backend is not enabled on this platform yet.")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
            }

            RowLayout {
                Layout.fillWidth: true
                visible: MpvPlayerController.backendAvailable && MpvPlayerController.debugMediaInputEnabled
                spacing: Theme.spaceSm

                AppTextField {
                    id: mediaUrlField

                    Layout.fillWidth: true
                    placeholderText: qsTr("/path/to/video.mkv or https://...")
                    accessibleName: qsTr("Media path or URL")
                    onSubmitted: playerPageRoot.loadEnteredMedia()
                }

                AppButton {
                    variant: "primary"
                    text: qsTr("Play")
                    enabled: mediaUrlField.text.length > 0
                    onClicked: playerPageRoot.loadEnteredMedia()
                }
            }
        }
    }

    // Floating bottom playback controls with smooth gradient scrim (completely hidden when idle)
    Item {
        id: bottomBar

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        visible: MpvPlayerController.hasMedia && playerPageRoot.controlsVisible
        height: bottomColumn.implicitHeight + Theme.spaceXl + Theme.spaceMd

        Rectangle {
            anchors.fill: parent
            Accessible.ignored: true

            gradient: Gradient {
                GradientStop {
                    position: 0.0
                    color: "transparent"
                }
                GradientStop {
                    position: 0.45
                    color: Theme.playerScrimBottomMid
                }
                GradientStop {
                    position: 1.0
                    color: Theme.playerScrimBottom
                }
            }
        }

        // Absorb taps on empty control bar space so they don't hide controls.
        TapHandler {}

        // Seekbar hover timestamp preview pill (includes chapter title and/or skip segment label)
        Rectangle {
            id: seekPreviewPill

            readonly property real previewRatio: {
                if (!seekHover.hovered || seekSlider.availableWidth <= 0) {
                    return 0;
                }
                const raw = Math.max(0, Math.min(1, (seekHover.point.position.x - seekSlider.leftPadding)
                                                 / seekSlider.availableWidth));
                return ThemeHelper.systemRightToLeft ? (1 - raw) : raw;
            }
            readonly property real previewSeconds: previewRatio * MpvPlayerController.duration
            readonly property real maxPillWidth: Math.max(80, bottomBar.width - Theme.spaceMd * 2)

            visible: seekHover.hovered && !seekSlider.pressed && MpvPlayerController.duration > 0
            x: Math.max(Theme.spaceMd, Math.min(bottomBar.width - width - Theme.spaceMd, bottomColumn.x + seekSlider.x
                                                + seekHover.point.position.x - width / 2))
            y: bottomColumn.y - height - Theme.spaceXxs
            radius: Theme.radiusSm
            color: Theme.panelScrim
            border.width: Theme.borderWidth
            border.color: Theme.borderSubtle
            implicitWidth: Math.min(maxPillWidth, seekPreviewText.implicitWidth + Theme.spaceSm * 2)
            implicitHeight: seekPreviewText.implicitHeight + Theme.spaceXxs * 2
            Accessible.ignored: true

            Text {
                id: seekPreviewText

                anchors.centerIn: parent
                width: Math.min(implicitWidth, seekPreviewPill.maxPillWidth - Theme.spaceSm * 2)
                text: playerPageRoot.seekPreviewTextForTime(seekPreviewPill.previewSeconds)
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.textPrimary
                font.family: Theme.fontMono
                font.pixelSize: Theme.fontMicro
            }
        }

        ColumnLayout {
            id: bottomColumn

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.leftMargin: Theme.spaceLg
            anchors.rightMargin: Theme.spaceLg
            anchors.bottomMargin: Theme.spaceMd
            spacing: Theme.spaceXxs

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceMd

                Text {
                    text: playerPageRoot.formatTime(seekSlider.pressed ? Math.max(0, Math.floor(seekSlider.value)) :
                                                                         playerPageRoot.displayedPositionSecs)

                    color: Theme.textPrimary
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontMicro
                    font.weight: Font.Medium
                }

                T.Slider {
                    id: seekSlider

                    Layout.fillWidth: true
                    implicitHeight: Theme.touchTargetMin
                    from: 0
                    to: Math.max(1, MpvPlayerController.duration)
                    enabled: MpvPlayerController.duration > 0
                    Accessible.name: qsTr("Seek position")
                    Accessible.description: MpvPlayerController.duration > 0 ? qsTr("%1 of %2").arg(
                                                                                   playerPageRoot.formatAccessibleTime(
                                                                                       seekSlider.pressed ? Math.max(0,
                                                                                                                     Math.floor(
                                                                                                                         seekSlider.value)) :
                                                                                                            playerPageRoot.displayedPositionSecs)).arg(
                                                                                   playerPageRoot.formatAccessibleTime(
                                                                                       MpvPlayerController.duration)) :
                                                                               qsTr("Duration unavailable")
                    Component.onCompleted: playerPageRoot.syncDisplayedSeekState()
                    onPressedChanged: {
                        if (pressed) {
                            autoHideTimer.stop();
                        } else {
                            MpvPlayerController.seekAbsolute(value);
                            playerPageRoot.revealControls();
                        }
                    }

                    HoverHandler {
                        id: seekHover

                        cursorShape: seekSlider.enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    }

                    background: Item {
                        id: seekTrack

                        x: seekSlider.leftPadding
                        y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                        width: seekSlider.availableWidth
                        height: (seekHover.hovered || seekSlider.pressed) ? Theme.spaceXxs + 2 : Theme.spaceXxs

                        // 1. Base track
                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusXs
                            color: Theme.overlayPressed
                            Accessible.ignored: true
                        }

                        // 2. Buffered progress
                        Rectangle {
                            x: ThemeHelper.systemRightToLeft ? seekTrack.width - width : 0
                            width: MpvPlayerController.duration > 0 ? Math.min(1, Math.max(0,
                                                                                           MpvPlayerController.bufferedPosition
                                                                                           / MpvPlayerController.duration))
                                                                      * seekTrack.width : 0
                            height: seekTrack.height
                            radius: Theme.radiusXs
                            color: Theme.playerBufferBar
                            Accessible.ignored: true
                        }

                        // 3. Skip-segment spans (Intro, Recap, Credits, Preview)
                        Repeater {
                            model: MpvPlayerController.skipSegmentCount

                            delegate: Rectangle {
                                required property int index
                                readonly property real dur: MpvPlayerController.duration
                                readonly property real startSec: index >= 0 && index
                                                                 < MpvPlayerController.skipSegmentStarts.length
                                                                 ? MpvPlayerController.skipSegmentStarts[index] : 0
                                readonly property real endSec: index >= 0 && index
                                                               < MpvPlayerController.skipSegmentEnds.length
                                                               ? MpvPlayerController.skipSegmentEnds[index] : 0
                                readonly property string segKind: index >= 0 && index
                                                                  < MpvPlayerController.skipSegmentKinds.length
                                                                  ? MpvPlayerController.skipSegmentKinds[index] : ""
                                readonly property real clampedStart: dur > 0 ? Math.max(0, Math.min(1, startSec / dur)) :
                                                                               0
                                readonly property real clampedEnd: dur > 0 ? Math.max(clampedStart, Math.min(1, endSec
                                                                                                             / dur)) : 0

                                visible: dur > 0 && clampedEnd > clampedStart
                                width: Math.max(Theme.highContrast ? 3 : 2, (clampedEnd - clampedStart)
                                                * seekTrack.width)
                                x: ThemeHelper.systemRightToLeft ? seekTrack.width - clampedEnd * seekTrack.width :
                                                                   clampedStart * seekTrack.width
                                height: seekTrack.height
                                radius: Theme.radiusXs
                                color: playerPageRoot.skipSegmentColor(segKind)
                                border.color: Theme.playerSkipBorder
                                border.width: Theme.highContrast ? 1 : 0
                                Accessible.ignored: true
                            }
                        }

                        // 4. Played progress
                        Rectangle {
                            x: ThemeHelper.systemRightToLeft ? seekTrack.width - width : 0
                            width: seekSlider.position * seekTrack.width
                            height: seekTrack.height
                            radius: Theme.radiusXs
                            color: Theme.accent
                            Accessible.ignored: true
                        }

                        // 5. Chapter ticks
                        Repeater {
                            model: MpvPlayerController.chapterCount

                            delegate: Rectangle {
                                required property int index
                                readonly property real dur: MpvPlayerController.duration
                                readonly property real chapSec: index >= 0 && index
                                                                < MpvPlayerController.chapterTimes.length
                                                                ? MpvPlayerController.chapterTimes[index] : -1
                                readonly property real ratio: dur > 0 ? Math.max(0, Math.min(1, chapSec / dur)) : 0
                                readonly property real mappedRatio: ThemeHelper.systemRightToLeft ? (1 - ratio) : ratio
                                readonly property int tickWidth: Theme.highContrast ? 3 : 2

                                visible: dur > 0 && chapSec > 0.001 && chapSec < dur
                                x: Math.max(0, Math.min(seekTrack.width - tickWidth, mappedRatio * seekTrack.width - tickWidth
                                                        / 2))
                                y: -1
                                width: tickWidth
                                height: seekTrack.height + 2
                                radius: Theme.radiusXs
                                color: Theme.playerChapterTick
                                Accessible.ignored: true
                            }
                        }
                    }

                    handle: Rectangle {
                        readonly property int handleSize: (seekHover.hovered || seekSlider.pressed) ? Theme.iconSm + 2 :
                                                                                                      Theme.iconSm - 2
                        readonly property real mappedPosition: ThemeHelper.systemRightToLeft ? (1
                                                                                                - seekSlider.position) :
                                                                                               seekSlider.position

                        x: seekSlider.leftPadding + mappedPosition * (seekSlider.availableWidth - width)
                        y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                        implicitWidth: handleSize
                        implicitHeight: handleSize
                        radius: Theme.radiusPill
                        color: seekSlider.pressed ? Theme.accentHover : Theme.textPrimary
                        border.color: seekSlider.visualFocus ? Theme.focusRingColor : "transparent"
                        border.width: seekSlider.visualFocus ? Theme.focusRingWidth : 0
                    }
                }

                Text {
                    text: MpvPlayerController.duration > 0 ? playerPageRoot.formatTime(MpvPlayerController.duration) :
                                                             "--:--"
                    color: Theme.textSecondary
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontMicro
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceXxs

                AppIconButton {
                    iconName: MpvPlayerController.paused || MpvPlayerController.eofReached ? "play" : "pause"
                    iconSize: Theme.iconXl
                    buttonSize: 42
                    tooltipText: MpvPlayerController.eofReached ? qsTr("Replay (Space)") : (MpvPlayerController.paused
                                                                                            ? qsTr("Play (Space)") :
                                                                                              qsTr("Pause (Space)"))
                    onClicked: {
                        MpvPlayerController.togglePause();
                        playerPageRoot.revealControls();
                    }
                }

                AppIconButton {
                    iconName: "seek-back"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    tooltipText: qsTr("Back %1s (←)").arg(Math.round(MpvPlayerController.shortSeekStepSeconds))
                    accessibleName: qsTr("Seek back %1 seconds").arg(Math.round(
                                                                         MpvPlayerController.shortSeekStepSeconds))
                    onClicked: {
                        MpvPlayerController.seekRelative(-MpvPlayerController.shortSeekStepSeconds);
                        playerPageRoot.revealControls();
                    }
                }

                AppIconButton {
                    iconName: "seek-forward"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    tooltipText: qsTr("Forward %1s (→)").arg(Math.round(MpvPlayerController.shortSeekStepSeconds))
                    accessibleName: qsTr("Seek forward %1 seconds").arg(Math.round(
                                                                            MpvPlayerController.shortSeekStepSeconds))
                    onClicked: {
                        MpvPlayerController.seekRelative(MpvPlayerController.shortSeekStepSeconds);
                        playerPageRoot.revealControls();
                    }
                }

                AppIconButton {
                    id: volumeButton

                    iconName: playerPageRoot.volumeIconName
                    iconSize: Theme.iconLg
                    buttonSize: Theme.touchTargetMin
                    iconColor: volumePopup.visible ? Theme.accentBright : Theme.textPrimary
                    tooltipText: MpvPlayerController.muted ? qsTr("Muted") : qsTr("Volume %1%").arg(Math.round(
                                                                                                        MpvPlayerController.volume))
                    accessibleName: qsTr("Volume")
                    onClicked: {
                        if (volumePopup.visible) {
                            volumePopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            volumePopup.open();
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                }

                AppIconButton {
                    id: audioButton

                    iconName: "audio-track"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    visible: MpvPlayerController.audioTrackIds.length > 0
                    iconColor: audioPopup.visible ? Theme.accentBright : Theme.textPrimary
                    tooltipText: qsTr("Audio tracks (B)")
                    onClicked: {
                        if (audioPopup.visible) {
                            audioPopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            audioPopup.open();
                        }
                    }
                }

                AppIconButton {
                    id: subtitleButton

                    iconName: "subtitles"
                    iconSize: Theme.iconLg
                    buttonSize: Theme.touchTargetMin
                    iconColor: (subtitlePopup.visible || playerPageRoot.hasActiveSubtitle) ? Theme.accentBright :
                                                                                             Theme.textPrimary
                    tooltipText: qsTr("Subtitles (C / V)")
                    onClicked: {
                        if (subtitlePopup.visible) {
                            subtitlePopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            subtitlePopup.open();
                        }
                    }
                }

                AppIconButton {
                    id: speedButton

                    iconName: "speed"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    iconColor: (speedPopup.visible || playerPageRoot.nonDefaultSpeed) ? Theme.accentBright :
                                                                                        Theme.textPrimary
                    tooltipText: qsTr("Speed (%1×) (< / >)").arg(MpvPlayerController.playbackSpeed)
                    accessibleName: qsTr("Playback speed")
                    onClicked: {
                        if (speedPopup.visible) {
                            speedPopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            speedPopup.open();
                        }
                    }
                }

                AppIconButton {
                    id: sleepButton

                    iconName: "sleep-timer"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    iconColor: (sleepPopup.visible || MpvPlayerController.sleepTimerLabel.length > 0)
                               ? Theme.accentBright : Theme.textPrimary
                    tooltipText: MpvPlayerController.sleepTimerLabel.length > 0 ? qsTr("Sleep (%1)").arg(
                                                                                      MpvPlayerController.sleepTimerLabel) :
                                                                                  qsTr("Sleep timer")
                    accessibleName: qsTr("Sleep timer")
                    onClicked: {
                        if (sleepPopup.visible) {
                            sleepPopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            sleepPopup.open();
                        }
                    }
                }

                AppIconButton {
                    iconName: playerPageRoot.keepControlsVisible ? "eye" : "eye-off"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    iconColor: playerPageRoot.keepControlsVisible ? Theme.accentBright : Theme.textPrimary
                    tooltipText: playerPageRoot.keepControlsVisible ? qsTr("Auto-hide controls") : qsTr(
                                                                          "Keep controls visible")
                    accessibleName: playerPageRoot.keepControlsVisible ? qsTr(
                                                                             "Controls pinned visible. Activate to enable auto-hide") :
                                                                         qsTr("Controls auto-hide enabled. Activate to keep controls visible")
                    onClicked: playerPageRoot.toggleKeepControlsVisible()
                }

                AppIconButton {
                    id: moreButton

                    iconName: "sliders"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    iconColor: (morePopup.visible || playerPageRoot.nonDefaultSessionControls) ? Theme.accentBright :
                                                                                                 Theme.textPrimary
                    tooltipText: qsTr("Video & sync adjustments")
                    accessibleName: qsTr("Video and sync adjustments")
                    onClicked: {
                        if (morePopup.visible) {
                            morePopup.close();
                        } else {
                            playerPageRoot.closeAllPopups();
                            morePopup.open();
                        }
                    }
                }

                AppIconButton {
                    iconName: "camera"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    tooltipText: qsTr("Capture screenshot (%1)").arg(SettingsController.screenshotFormat === "webp"
                                                                     ? "WEBP" : (SettingsController.screenshotFormat
                                                                                 === "jxl" ? "JXL" : "PNG"))
                    onClicked: {
                        MpvPlayerController.captureFrame();
                        playerPageRoot.revealControls();
                    }
                }

                AppIconButton {
                    iconName: playerPageRoot.isFullscreen ? "window-restore" : "window-maximize"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    tooltipText: playerPageRoot.isFullscreen ? qsTr("Exit Fullscreen (F)") : qsTr("Fullscreen (F)")
                    onClicked: playerPageRoot.fullscreenToggleRequested()
                }
            }
        }
    }

    // Volume & Mute Popup
    T.Popup {
        id: volumePopup

        readonly property real popupContentWidth: Math.round(240 * Theme.uiScale)
        readonly property real popupContentHeight: volumeContent.implicitHeight + padding * 2

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x
                                            + volumeButton.x - (width - volumeButton.width) / 2))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: popupContentWidth
        height: Math.min(playerPageRoot.maxPopupHeight, Math.max(Theme.touchTargetMin + padding * 2,
                                                                 popupContentHeight))

        padding: Theme.spaceSm
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        onOpened: volumeSlider.value = MpvPlayerController.volume

        contentItem: RowLayout {
            id: volumeContent

            spacing: Theme.spaceSm

            AppIconButton {
                iconName: playerPageRoot.volumeIconName
                iconSize: Theme.iconMd
                buttonSize: Theme.touchTargetMin
                iconColor: MpvPlayerController.muted ? Theme.danger : Theme.textPrimary
                tooltipText: MpvPlayerController.muted ? qsTr("Unmute (M)") : qsTr("Mute (M)")
                onClicked: MpvPlayerController.toggleMute()
            }

            T.Slider {
                id: volumeSlider

                Layout.fillWidth: true
                implicitHeight: Theme.touchTargetMin
                from: 0
                to: Math.max(100, MpvPlayerController.volumeMax)
                Accessible.name: qsTr("Volume level")
                Accessible.onIncreaseAction: {
                    volumeSlider.increase();
                    MpvPlayerController.setVolume(volumeSlider.value);
                }
                Accessible.onDecreaseAction: {
                    volumeSlider.decrease();
                    MpvPlayerController.setVolume(volumeSlider.value);
                }
                Component.onCompleted: volumeSlider.value = MpvPlayerController.volume
                onMoved: MpvPlayerController.setVolume(value)

                background: Item {
                    x: volumeSlider.leftPadding
                    y: volumeSlider.topPadding + volumeSlider.availableHeight / 2 - height / 2
                    width: volumeSlider.availableWidth
                    height: Theme.spaceXxs

                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusXs
                        color: Theme.overlayPressed
                    }

                    Rectangle {
                        x: ThemeHelper.systemRightToLeft ? parent.width - width : 0
                        width: volumeSlider.position * parent.width
                        height: parent.height
                        radius: Theme.radiusXs
                        color: Theme.accent
                    }
                }

                handle: Rectangle {
                    readonly property real mappedPosition: ThemeHelper.systemRightToLeft ? (1 - volumeSlider.position) :
                                                                                           volumeSlider.position

                    x: volumeSlider.leftPadding + mappedPosition * (volumeSlider.availableWidth - width)
                    y: volumeSlider.topPadding + volumeSlider.availableHeight / 2 - height / 2
                    implicitWidth: Theme.iconSm - 1
                    implicitHeight: Theme.iconSm - 1
                    radius: Theme.radiusPill
                    color: Theme.textPrimary
                    border.color: volumeSlider.visualFocus ? Theme.focusRingColor : "transparent"
                    border.width: volumeSlider.visualFocus ? Theme.focusRingWidth : 0
                }
            }

            Text {
                Layout.preferredWidth: Math.round(38 * Theme.uiScale)
                horizontalAlignment: Text.AlignRight
                text: MpvPlayerController.muted ? qsTr("0%") : qsTr("%1%").arg(Math.round(MpvPlayerController.volume))
                color: Theme.textSecondary
                font.family: Theme.fontMono
                font.pixelSize: Theme.fontMicro
            }
        }
    }

    // Audio Track & Sync Popup
    T.Popup {
        id: audioPopup

        readonly property real listHeight: Math.min(Math.round(240 * Theme.uiScale), audioListColumn.implicitHeight)

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x
                                            + audioButton.x + audioButton.width - width))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: Math.round(330 * Theme.uiScale)
        height: Math.min(playerPageRoot.maxPopupHeight, audioColumn.implicitHeight + padding * 2)
        padding: Theme.spaceSm
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: ColumnLayout {
            id: audioColumn

            spacing: Theme.spaceXxs

            MenuSectionLabel {
                id: audioHeader

                text: qsTr("Audio")
            }

            Flickable {
                Layout.fillWidth: true
                Layout.preferredHeight: audioPopup.listHeight
                contentHeight: audioListColumn.implicitHeight
                clip: true

                ColumnLayout {
                    id: audioListColumn

                    width: parent.width
                    spacing: 2

                    Repeater {
                        model: MpvPlayerController.audioTrackLabels

                        delegate: MenuOptionRow {
                            required property int index
                            required property string modelData
                            readonly property int trackId: (index >= 0 && index
                                                            < MpvPlayerController.audioTrackIds.length)
                                                           ? MpvPlayerController.audioTrackIds[index] : -1

                            labelText: modelData
                            selected: MpvPlayerController.activeAudioTrackId === trackId
                            onClicked: {
                                if (trackId >= 0) {
                                    MpvPlayerController.selectAudioTrack(trackId);
                                }
                                audioPopup.close();
                            }
                        }
                    }
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.borderWidth
                Layout.topMargin: Theme.spaceXs
                Layout.bottomMargin: Theme.spaceXs
                color: Theme.popupDivider
                Accessible.ignored: true
            }

            DelaySyncControl {
                Layout.leftMargin: Theme.spaceXs
                Layout.rightMargin: Theme.spaceXs
                Layout.bottomMargin: Theme.spaceXxs
                labelText: qsTr("Audio delay")
                shortcutHint: qsTr("[ / ]")
                valueSecs: MpvPlayerController.audioDelaySecs
                stepSecs: 0.05
                rangeSecs: 2.0
                accessibleLabel: qsTr("audio delay")
                onStepped: function (deltaSeconds) {
                    MpvPlayerController.stepAudioDelay(deltaSeconds);
                }
                onMovedTo: function (valueSeconds) {
                    MpvPlayerController.stepAudioDelay(valueSeconds - MpvPlayerController.audioDelaySecs);
                }
                onResetRequested: MpvPlayerController.resetAudioDelay()
            }
        }
    }

    // Subtitle Track & Sync Popup (Primary & optional Secondary)
    T.Popup {
        id: subtitlePopup

        readonly property bool hasSubtitles: MpvPlayerController.subtitleTrackIds.length > 0
        readonly property bool hasSecondaryChoice: MpvPlayerController.subtitleTrackIds.length > 1
        readonly property real primaryListHeight: hasSubtitles ? Math.min(Math.round(200 * Theme.uiScale),
                                                                          subListColumn.implicitHeight) : 0
        readonly property real secondaryListHeight: hasSecondaryChoice ? Math.min(Math.round(130 * Theme.uiScale),
                                                                                  secondarySubListColumn.implicitHeight) :
                                                                         0

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x
                                            + subtitleButton.x + subtitleButton.width - width))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: Math.round(330 * Theme.uiScale)
        height: Math.min(playerPageRoot.maxPopupHeight, subtitleColumn.implicitHeight + padding * 2)
        padding: Theme.spaceSm
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: ColumnLayout {
            id: subtitleColumn

            spacing: 2

            MenuSectionLabel {
                id: subtitleHeader

                text: qsTr("Subtitles")
            }

            MenuOptionRow {
                labelText: qsTr("Off")
                selected: MpvPlayerController.activeSubtitleTrackId <= 0
                onClicked: {
                    MpvPlayerController.selectSubtitleTrack(0);
                    subtitlePopup.close();
                }
            }

            Flickable {
                Layout.fillWidth: true
                Layout.preferredHeight: subtitlePopup.primaryListHeight
                contentHeight: subListColumn.implicitHeight
                clip: true
                visible: subtitlePopup.hasSubtitles

                ColumnLayout {
                    id: subListColumn

                    width: parent.width
                    spacing: 2

                    Repeater {
                        model: MpvPlayerController.subtitleTrackLabels

                        delegate: MenuOptionRow {
                            required property int index
                            required property string modelData
                            readonly property int trackId: (index >= 0 && index
                                                            < MpvPlayerController.subtitleTrackIds.length)
                                                           ? MpvPlayerController.subtitleTrackIds[index] : 0

                            labelText: modelData
                            selected: MpvPlayerController.activeSubtitleTrackId === trackId
                            onClicked: {
                                if (trackId !== 0) {
                                    MpvPlayerController.selectSubtitleTrack(trackId);
                                }
                                subtitlePopup.close();
                            }
                        }
                    }
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.borderWidth
                Layout.topMargin: Theme.spaceXxs
                Layout.bottomMargin: Theme.spaceXxs
                color: Theme.popupDivider
                visible: subtitlePopup.hasSecondaryChoice
                Accessible.ignored: true
            }

            MenuSectionLabel {
                id: secondaryHeader

                visible: subtitlePopup.hasSecondaryChoice
                text: qsTr("Secondary")
            }

            MenuOptionRow {
                visible: subtitlePopup.hasSecondaryChoice
                labelText: qsTr("Off")
                selected: MpvPlayerController.activeSecondarySubtitleTrackId <= 0
                onClicked: {
                    MpvPlayerController.selectSecondarySubtitleTrack(0);
                    subtitlePopup.close();
                }
            }

            Flickable {
                Layout.fillWidth: true
                Layout.preferredHeight: subtitlePopup.secondaryListHeight
                contentHeight: secondarySubListColumn.implicitHeight
                clip: true
                visible: subtitlePopup.hasSecondaryChoice

                ColumnLayout {
                    id: secondarySubListColumn

                    width: parent.width
                    spacing: 2

                    Repeater {
                        model: MpvPlayerController.subtitleTrackLabels

                        delegate: MenuOptionRow {
                            required property int index
                            required property string modelData
                            readonly property int trackId: (index >= 0 && index
                                                            < MpvPlayerController.subtitleTrackIds.length)
                                                           ? MpvPlayerController.subtitleTrackIds[index] : 0

                            enabled: trackId !== MpvPlayerController.activeSubtitleTrackId
                            labelText: modelData
                            selected: MpvPlayerController.activeSecondarySubtitleTrackId === trackId
                            onClicked: {
                                if (trackId !== 0) {
                                    MpvPlayerController.selectSecondarySubtitleTrack(trackId);
                                }
                                subtitlePopup.close();
                            }
                        }
                    }
                }
            }

            Text {
                id: subtitleEmptyText

                visible: !subtitlePopup.hasSubtitles
                leftPadding: Theme.spaceMd
                topPadding: Theme.spaceXxs
                bottomPadding: Theme.spaceXxs
                text: qsTr("No subtitle tracks loaded.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.borderWidth
                Layout.topMargin: Theme.spaceXs
                Layout.bottomMargin: Theme.spaceXs
                color: Theme.popupDivider
                visible: subtitlePopup.hasSubtitles
                Accessible.ignored: true
            }

            DelaySyncControl {
                Layout.leftMargin: Theme.spaceXs
                Layout.rightMargin: Theme.spaceXs
                Layout.bottomMargin: Theme.spaceXxs
                visible: subtitlePopup.hasSubtitles
                labelText: qsTr("Subtitle delay")
                shortcutHint: qsTr("Z / X")
                valueSecs: MpvPlayerController.subDelaySecs
                stepSecs: 0.1
                rangeSecs: 5.0
                accessibleLabel: qsTr("subtitle delay")
                onStepped: function (deltaSeconds) {
                    MpvPlayerController.stepSubDelay(deltaSeconds);
                }
                onMovedTo: function (valueSeconds) {
                    MpvPlayerController.stepSubDelay(valueSeconds - MpvPlayerController.subDelaySecs);
                }
                onResetRequested: MpvPlayerController.resetSubDelay()
            }
        }
    }

    // Playback Speed Popup
    T.Popup {
        id: speedPopup

        readonly property real computedHeight: speedHeader.implicitHeight + speedColumn.implicitHeight + padding * 2
                                               + Theme.spaceXs

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x
                                            + speedButton.x + speedButton.width - width))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: Math.round(168 * Theme.uiScale)
        height: Math.min(playerPageRoot.maxPopupHeight, computedHeight)
        padding: Theme.spaceSm
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: 2

            MenuSectionLabel {
                id: speedHeader

                text: qsTr("Speed")
            }

            ColumnLayout {
                id: speedColumn

                Layout.fillWidth: true
                spacing: 2

                Repeater {
                    model: playerPageRoot.speedOptions

                    delegate: MenuOptionRow {
                        required property real modelData

                        labelText: modelData === 1.0 ? qsTr("Normal (1×)") : qsTr("%1×").arg(modelData)
                        selected: Math.abs(MpvPlayerController.playbackSpeed - modelData) < 0.01
                        onClicked: {
                            MpvPlayerController.setPlaybackSpeed(modelData);
                            speedPopup.close();
                        }
                    }
                }
            }
        }
    }

    // Sleep Timer Popup
    T.Popup {
        id: sleepPopup

        readonly property real computedHeight: sleepHeader.implicitHeight + sleepColumn.implicitHeight + padding * 2
                                               + Theme.spaceXs

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x
                                            + sleepButton.x + sleepButton.width - width))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: Math.round(230 * Theme.uiScale)
        height: Math.min(playerPageRoot.maxPopupHeight, computedHeight)
        padding: Theme.spaceSm
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: 2

            MenuSectionLabel {
                id: sleepHeader

                text: qsTr("Sleep timer")
            }

            ColumnLayout {
                id: sleepColumn

                Layout.fillWidth: true
                spacing: 2

                Repeater {
                    model: playerPageRoot.sleepLabels

                    delegate: MenuOptionRow {
                        required property int index
                        required property string modelData
                        readonly property int modeValue: playerPageRoot.sleepValues[index]

                        labelText: modelData
                        selected: MpvPlayerController.sleepTimerMode === modeValue
                        onClicked: {
                            MpvPlayerController.setSleepMode(modeValue);
                            sleepPopup.close();
                        }
                    }
                }
            }
        }
    }

    // Per-session Video & Processing Popover (ephemeral, never persisted)
    T.Popup {
        id: morePopup

        readonly property real computedHeight: moreColumn.implicitHeight + padding * 2

        parent: playerPageRoot
        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomColumn.x + moreButton.x
                                            + moreButton.width - width))
        y: Math.max(playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceSm, bottomBar.y + bottomColumn.y
                    - height - Theme.spaceSm)
        width: Math.round(360 * Theme.uiScale)
        height: Math.min(playerPageRoot.maxPopupHeight, computedHeight)
        padding: Theme.spaceMd
        focus: true
        closePolicy: T.Popup.CloseOnEscape | T.Popup.CloseOnPressOutside
        background: PopupPanel {}

        contentItem: Flickable {
            contentHeight: moreColumn.implicitHeight
            clip: true

            ColumnLayout {
                id: moreColumn

                width: parent.width
                spacing: Theme.spaceSm

                RowLayout {
                    Layout.fillWidth: true

                    MenuSectionLabel {
                        leftPadding: 0
                        text: qsTr("Video (This Session)")
                    }

                    AppInfoTooltip {
                        tooltipText: qsTr(
                                         "These adjustments only apply to the current playback session and reset automatically when you stop watching.")
                        labelName: qsTr("About session adjustments")
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    AppButton {
                        visible: playerPageRoot.nonDefaultSessionControls
                        variant: "secondary"
                        buttonRadius: Theme.radiusPill
                        text: qsTr("Reset")
                        onClicked: MpvPlayerController.resetSessionVideoControls()
                    }
                }

                Text {
                    text: qsTr("Aspect ratio")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMicro
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs

                    Repeater {
                        model: playerPageRoot.aspectRatioOptions

                        delegate: AppChip {
                            required property int index
                            required property string modelData
                            text: playerPageRoot.aspectRatioLabels[index]
                            selected: MpvPlayerController.aspectRatioOverride === modelData
                            onClicked: MpvPlayerController.setAspectRatioOverride(modelData)
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceSm

                    Text {
                        text: qsTr("Zoom / panscan")
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                    }

                    AppInfoTooltip {
                        tooltipText: qsTr(
                                         "Crops top/bottom black bars on ultrawide movies by zooming in slightly (0.00 = full frame).")
                        labelName: qsTr("About zoom and panscan")
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    Text {
                        readonly property int panscanPct: Math.round(MpvPlayerController.panscan * 100)
                        text: Math.floor(panscanPct / 100) + "." + (panscanPct % 100 < 10 ? "0" : "") + (panscanPct
                                                                                                         % 100)
                        color: Theme.textPrimary
                        font.family: Theme.fontMono
                        font.pixelSize: Theme.fontMicro
                    }
                }

                T.Slider {
                    id: panscanSlider

                    Layout.fillWidth: true
                    implicitHeight: Theme.touchTargetMin
                    from: 0.0
                    to: 1.0
                    stepSize: 0.05
                    value: MpvPlayerController.panscan
                    Accessible.name: qsTr("Ultrawide zoom panscan")
                    Accessible.onIncreaseAction: {
                        panscanSlider.increase();
                        MpvPlayerController.setPanscan(panscanSlider.value);
                    }
                    Accessible.onDecreaseAction: {
                        panscanSlider.decrease();
                        MpvPlayerController.setPanscan(panscanSlider.value);
                    }
                    onMoved: MpvPlayerController.setPanscan(value)

                    background: Item {
                        x: panscanSlider.leftPadding
                        y: panscanSlider.topPadding + panscanSlider.availableHeight / 2 - height / 2
                        width: panscanSlider.availableWidth
                        height: Theme.spaceXxs

                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusXs
                            color: Theme.overlayPressed
                        }

                        Rectangle {
                            x: ThemeHelper.systemRightToLeft ? parent.width - width : 0
                            width: panscanSlider.position * parent.width
                            height: parent.height
                            radius: Theme.radiusXs
                            color: Theme.accent
                        }
                    }

                    handle: Rectangle {
                        readonly property real mappedPosition: ThemeHelper.systemRightToLeft ? (1
                                                                                                - panscanSlider.position) :
                                                                                               panscanSlider.position

                        x: panscanSlider.leftPadding + mappedPosition * (panscanSlider.availableWidth - width)
                        y: panscanSlider.topPadding + panscanSlider.availableHeight / 2 - height / 2
                        implicitWidth: Theme.iconSm
                        implicitHeight: Theme.iconSm
                        radius: Theme.radiusPill
                        color: Theme.textPrimary
                        border.color: panscanSlider.visualFocus ? Theme.focusRingColor : "transparent"
                        border.width: panscanSlider.visualFocus ? Theme.focusRingWidth : 0
                    }
                }

                Text {
                    text: qsTr("Rotation")
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMicro
                }

                Flow {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs

                    Repeater {
                        model: playerPageRoot.rotationOptions

                        delegate: AppChip {
                            required property int modelData
                            text: qsTr("%1°").arg(modelData)
                            selected: MpvPlayerController.videoRotation === modelData
                            onClicked: MpvPlayerController.setVideoRotation(modelData)
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Theme.borderWidth
                    Layout.topMargin: Theme.spaceXxs
                    Layout.bottomMargin: Theme.spaceXxs
                    color: Theme.popupDivider
                    Accessible.ignored: true
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs

                    Text {
                        Layout.fillWidth: true
                        text: qsTr("Deinterlace (this video)")
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        elide: Text.ElideRight
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: Theme.spaceXs

                        AppChip {
                            text: qsTr("Auto")
                            selected: MpvPlayerController.sessionDeinterlaceOverride === ""
                                      || MpvPlayerController.sessionDeinterlaceOverride === "auto"
                            onClicked: MpvPlayerController.setSessionDeinterlaceOverride("auto")
                        }

                        AppChip {
                            text: qsTr("On")
                            selected: MpvPlayerController.sessionDeinterlaceOverride === "yes"
                            onClicked: MpvPlayerController.setSessionDeinterlaceOverride("yes")
                        }

                        AppChip {
                            text: qsTr("Off")
                            selected: MpvPlayerController.sessionDeinterlaceOverride === "no"
                            onClicked: MpvPlayerController.setSessionDeinterlaceOverride("no")
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceSm

                    Text {
                        Layout.fillWidth: true
                        text: qsTr("Deband (this video)")
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        elide: Text.ElideRight
                    }

                    AppSwitch {
                        checked: MpvPlayerController.sessionDebandActive
                        Accessible.name: qsTr("Toggle debanding for this video")
                        onToggled: MpvPlayerController.setSessionDebandEnabled(checked)
                    }
                }

                Rectangle {
                    visible: MpvPlayerController.canDownloadCurrentStream || MpvPlayerController.isLocalPlayback
                             || MpvPlayerController.downloadStatus.length > 0
                    Layout.fillWidth: true
                    Layout.preferredHeight: Theme.borderWidth
                    Layout.topMargin: Theme.spaceXxs
                    Layout.bottomMargin: Theme.spaceXxs
                    color: Theme.popupDivider
                    Accessible.ignored: true
                }

                RowLayout {
                    visible: MpvPlayerController.canDownloadCurrentStream || MpvPlayerController.isLocalPlayback
                             || MpvPlayerController.downloadStatus.length > 0
                    Layout.fillWidth: true
                    spacing: Theme.spaceSm

                    Text {
                        Layout.fillWidth: true
                        text: {
                            if (MpvPlayerController.isLocalPlayback || MpvPlayerController.downloadStatus
                                    === "finished") {
                                return qsTr("Available offline");
                            }
                            if (MpvPlayerController.downloadStatus === "running") {
                                return qsTr("Downloading (%1%)").arg(Math.round(MpvPlayerController.downloadProgress
                                                                                * 100));
                            }
                            if (MpvPlayerController.downloadStatus === "paused") {
                                return qsTr("Download paused");
                            }
                            if (MpvPlayerController.downloadStatus === "error") {
                                return qsTr("Download failed");
                            }
                            return qsTr("Offline download");
                        }
                        color: MpvPlayerController.isLocalPlayback || MpvPlayerController.downloadStatus === "finished"
                               ? Theme.success : (MpvPlayerController.downloadStatus === "error" ? Theme.danger :
                                                                                                   Theme.textSecondary)
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMicro
                        elide: Text.ElideRight
                    }

                    AppButton {
                        visible: MpvPlayerController.canDownloadCurrentStream && !MpvPlayerController.isLocalPlayback
                                 && MpvPlayerController.downloadStatus.length === 0
                        variant: "secondary"
                        buttonRadius: Theme.radiusPill
                        text: qsTr("Download")
                        onClicked: MpvPlayerController.downloadCurrentStream()
                    }
                }
            }
        }
    }
}
