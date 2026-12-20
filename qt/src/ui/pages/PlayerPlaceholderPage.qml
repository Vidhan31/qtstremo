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
    property bool isFullscreen: false
    property int titleBarInset: 0
    property real animatedSubMargin: 22
    signal fullscreenToggleRequested

    readonly property bool isSeeking: seekSlider.pressed
    readonly property bool anyPopupOpen: volumePopup.visible || audioPopup.visible || subtitlePopup.visible
                                         || speedPopup.visible || sleepPopup.visible
    readonly property string nextRenderer: MpvPlayerController.activeRenderer === "gpu" ? "gpu-next" : "gpu"
    readonly property string mediaDisplayTitle: MpvPlayerController.openingTitle.length > 0
                                                ? MpvPlayerController.openingTitle : MpvPlayerController.mediaTitle
    readonly property string mediaStreamLabel: MpvPlayerController.streamLabel
    readonly property int targetSubMargin: (MpvPlayerController.hasMedia && playerPageRoot.controlsVisible
                                            && playerPageRoot.height > 0) ? Math.max(22, Math.min(160, Math.round((
                                                                                                                      bottomBar.height
                                                                                                                      / playerPageRoot.height)
                                                                                                                  * 720.0)
                                                                                                  + 18)) : 22
    readonly property list<real> speedOptions: [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]
    readonly property list<int> sleepValues: [0, 15, 30, 45, 60, 120, -1, -2]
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
        if (MpvPlayerController.streamProgress > 0) {
            text = Math.round(MpvPlayerController.streamProgress) + "%";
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
        if (MpvPlayerController.playing && !playerPageRoot.isSeeking && !playerPageRoot.anyPopupOpen) {
            autoHideTimer.restart();
        } else {
            autoHideTimer.stop();
        }
    }

    function closeAllPopups(): void {
        volumePopup.close();
        audioPopup.close();
        subtitlePopup.close();
        speedPopup.close();
        sleepPopup.close();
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

    onAnyPopupOpenChanged: {
        if (playerPageRoot.anyPopupOpen) {
            autoHideTimer.stop();
        } else {
            playerPageRoot.revealControls();
        }
    }

    focus: true
    Accessible.role: Accessible.Window
    Accessible.name: qsTr("Player")

    Component.onCompleted: {
        forceActiveFocus();
        playerPageRoot.animatedSubMargin = playerPageRoot.targetSubMargin;
        MpvPlayerController.setSubtitleBottomMargin(playerPageRoot.targetSubMargin);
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
        if (event.key === Qt.Key_M) {
            MpvPlayerController.toggleMute();
            playerPageRoot.revealControls();
            event.accepted = true;
        } else if (event.key === Qt.Key_F) {
            playerPageRoot.fullscreenToggleRequested();
            playerPageRoot.revealControls();
            event.accepted = true;
        } else if (event.key === Qt.Key_S && MpvPlayerController.skipSegmentVisible) {
            MpvPlayerController.skipActiveSegment();
            playerPageRoot.revealControls();
            event.accepted = true;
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

        function onPlaybackStateChanged(): void {
            if (MpvPlayerController.playing && !playerPageRoot.isSeeking && !playerPageRoot.anyPopupOpen) {
                autoHideTimer.restart();
            } else {
                autoHideTimer.stop();
                playerPageRoot.controlsVisible = true;
            }
        }

        function onPositionChanged(): void {
            if (!seekSlider.pressed && !MpvPlayerController.seeking && MpvPlayerController.duration > 0) {
                seekSlider.value = MpvPlayerController.position;
            }
        }

        function onDurationChanged(): void {
            if (!seekSlider.pressed) {
                seekSlider.value = MpvPlayerController.duration > 0 ? Math.min(MpvPlayerController.duration, Math.max(0,
                                                                                                                      MpvPlayerController.position)) :
                                                                      0;
            }
        }

        function onAudioStateChanged(): void {
            if (!volumeSlider.pressed) {
                volumeSlider.value = MpvPlayerController.volume;
            }
        }
    }

    Timer {
        id: autoHideTimer

        interval: 3000
        repeat: false
        running: false
        onTriggered: {
            if (MpvPlayerController.playing && !playerPageRoot.isSeeking && !playerPageRoot.anyPopupOpen) {
                playerPageRoot.controlsVisible = false;
            }
        }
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
                if (playerPageRoot.controlsVisible && MpvPlayerController.playing) {
                    autoHideTimer.stop();
                    playerPageRoot.controlsVisible = false;
                } else {
                    playerPageRoot.revealControls();
                }
            }
        }
    }

    // Floating top HUD bar (completely hidden when auto-hidden during playback)
    Item {
        id: topBar

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.topMargin: playerPageRoot.titleBarInset
        height: Theme.topBarHeight
        visible: playerPageRoot.controlsVisible

        Rectangle {
            anchors.fill: parent
            color: Theme.scrim
            Accessible.ignored: true
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.spaceXl
            anchors.rightMargin: Theme.spaceXl
            spacing: Theme.spaceMd

            AppIconButton {
                iconName: "chevron-back"
                iconSize: Theme.iconLg
                buttonSize: Theme.touchTargetMin
                fillColor: Theme.controlBackground
                tooltipText: qsTr("Close Player")
                onClicked: NavigationState.back()
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceXxs

                Text {
                    Layout.fillWidth: true
                    text: playerPageRoot.mediaDisplayTitle.length > 0 ? playerPageRoot.mediaDisplayTitle : qsTr(
                                                                            "Player")
                    color: Theme.textPrimary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontBody
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }

                Text {
                    visible: playerPageRoot.mediaStreamLabel.length > 0
                    Layout.fillWidth: true
                    text: playerPageRoot.mediaStreamLabel
                    color: Theme.textSecondary
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontCaption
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

            Text {
                visible: playerPageRoot.diagnosticsLabel.length > 0
                text: playerPageRoot.diagnosticsLabel
                color: Theme.textSecondary
                font.family: Theme.fontMono
                font.pixelSize: Theme.fontMicro
            }
        }
    }

    // Renderer fallback, playback error, or transient status notice
    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        anchors.topMargin: playerPageRoot.titleBarInset + Theme.topBarHeight + Theme.spaceMd
        visible: playerPageRoot.controlsVisible && (MpvPlayerController.fallbackWarning.length > 0
                                                    || MpvPlayerController.lastError.length > 0
                                                    || MpvPlayerController.statusMessage.length > 0)
        color: Theme.panelScrim
        border.width: Theme.borderWidth
        border.color: MpvPlayerController.lastError.length > 0 ? Theme.danger : (
                                                                     MpvPlayerController.fallbackWarning.length > 0
                                                                     ? Theme.warningBorder : Theme.borderSubtle)
        radius: Theme.radiusMd
        implicitWidth: Math.min(parent.width - Theme.spaceXl * 2, noticeText.implicitWidth + Theme.spaceLg * 2)
        implicitHeight: noticeText.implicitHeight + Theme.spaceSm * 2

        Text {
            id: noticeText

            anchors.centerIn: parent
            width: Math.min(parent.width - Theme.spaceLg * 2, implicitWidth)
            text: MpvPlayerController.lastError.length > 0 ? MpvPlayerController.lastError : (
                                                                 MpvPlayerController.fallbackWarning.length > 0
                                                                 ? MpvPlayerController.fallbackWarning :
                                                                   MpvPlayerController.statusMessage)
            color: MpvPlayerController.lastError.length > 0 ? Theme.danger : (
                                                                  MpvPlayerController.fallbackWarning.length > 0
                                                                  ? Theme.warning : Theme.textPrimary)
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontCaption
            wrapMode: Text.Wrap
            horizontalAlignment: Text.AlignHCenter
        }
    }

    // Contextual action prompts (Skip Intro/Recap/Credits/Preview and Next Episode)
    RowLayout {
        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceXl
        anchors.bottom: parent.bottom
        anchors.bottomMargin: (playerPageRoot.controlsVisible && MpvPlayerController.hasMedia ? bottomBar.height
                                                                                                + Theme.spaceLg :
                                                                                                Theme.space2xl)
        spacing: Theme.spaceSm
        visible: MpvPlayerController.hasMedia && (MpvPlayerController.skipSegmentVisible || (
                                                      MpvPlayerController.hasNextEpisode && (
                                                          playerPageRoot.controlsVisible
                                                          || MpvPlayerController.eofReached)))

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
            visible: MpvPlayerController.hasNextEpisode && (playerPageRoot.controlsVisible
                                                            || MpvPlayerController.eofReached)
            text: MpvPlayerController.nextEpisodeTitle.length > 0 ? qsTr("Next: %1").arg(
                                                                        MpvPlayerController.nextEpisodeTitle) : qsTr(
                                                                        "Next Episode")
            onClicked: MpvPlayerController.playNextEpisode()
        }
    }

    // Manual empty-state launcher (local testing when no stream is active)
    Rectangle {
        anchors.centerIn: parent
        visible: !MpvPlayerController.hasMedia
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
                text: MpvPlayerController.backendAvailable ? qsTr(
                                                                 "Waiting for stream launch, or enter a local video path / HTTP(S) URL.") :
                                                             qsTr("The embedded video backend is not enabled on this platform yet.")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
            }

            RowLayout {
                Layout.fillWidth: true
                visible: MpvPlayerController.backendAvailable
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

    // Floating bottom playback controls (hidden completely when auto-hidden)
    Rectangle {
        id: bottomBar

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        visible: MpvPlayerController.hasMedia && playerPageRoot.controlsVisible
        height: bottomColumn.implicitHeight + Theme.spaceMd * 2
        color: Theme.scrim

        ColumnLayout {
            id: bottomColumn

            anchors.fill: parent
            anchors.leftMargin: Theme.spaceXl
            anchors.rightMargin: Theme.spaceXl
            anchors.topMargin: Theme.spaceSm
            anchors.bottomMargin: Theme.spaceMd
            spacing: Theme.spaceXs

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceMd

                Text {
                    text: playerPageRoot.formatTime(seekSlider.pressed ? seekSlider.value :
                                                                         MpvPlayerController.position)
                    color: Theme.textPrimary
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontCaption
                }

                T.Slider {
                    id: seekSlider

                    Layout.fillWidth: true
                    implicitHeight: Theme.touchTargetMin
                    from: 0
                    to: Math.max(1, MpvPlayerController.duration)
                    enabled: MpvPlayerController.duration > 0
                    Component.onCompleted: seekSlider.value = MpvPlayerController.duration > 0
                                           ? MpvPlayerController.position : 0
                    onPressedChanged: {
                        if (pressed) {
                            autoHideTimer.stop();
                        } else {
                            MpvPlayerController.seekAbsolute(value);
                            playerPageRoot.revealControls();
                        }
                    }

                    background: Item {
                        x: seekSlider.leftPadding
                        y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                        width: seekSlider.availableWidth
                        height: Theme.spaceXxs

                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusXs
                            color: Theme.overlayPressed
                        }

                        Rectangle {
                            width: MpvPlayerController.duration > 0 ? Math.min(1, Math.max(0,
                                                                                           MpvPlayerController.bufferedPosition
                                                                                           / MpvPlayerController.duration))
                                                                      * parent.width : 0
                            height: parent.height
                            radius: Theme.radiusXs
                            color: Theme.textSecondary
                            opacity: 0.4
                        }

                        Rectangle {
                            width: seekSlider.visualPosition * parent.width
                            height: parent.height
                            radius: Theme.radiusXs
                            color: Theme.accent
                        }
                    }

                    handle: Rectangle {
                        x: seekSlider.leftPadding + seekSlider.visualPosition * (seekSlider.availableWidth - width)
                        y: seekSlider.topPadding + seekSlider.availableHeight / 2 - height / 2
                        implicitWidth: Theme.iconSm
                        implicitHeight: Theme.iconSm
                        radius: Theme.radiusPill
                        color: seekSlider.pressed ? Theme.accentHover : Theme.textPrimary
                    }
                }

                Text {
                    text: MpvPlayerController.duration > 0 ? playerPageRoot.formatTime(MpvPlayerController.duration) :
                                                             "--:--"
                    color: Theme.textSecondary
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontCaption
                }

                Text {
                    visible: MpvPlayerController.duration > 0 && MpvPlayerController.bufferedPosition
                             > MpvPlayerController.position + 1
                    text: qsTr("• %1").arg(playerPageRoot.formatTime(Math.min(MpvPlayerController.duration,
                                                                              MpvPlayerController.bufferedPosition)))
                    color: Theme.textSecondary
                    opacity: 0.75
                    font.family: Theme.fontMono
                    font.pixelSize: Theme.fontCaption
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceSm

                AppIconButton {
                    iconName: MpvPlayerController.paused || MpvPlayerController.eofReached ? "play" : "pause"
                    iconSize: Theme.iconLg
                    buttonSize: Theme.touchTargetMin
                    fillColor: Theme.controlBackground
                    tooltipText: MpvPlayerController.paused ? qsTr("Play") : qsTr("Pause")
                    onClicked: {
                        MpvPlayerController.togglePause();
                        playerPageRoot.revealControls();
                    }
                }

                AppButton {
                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("-%1s").arg(Math.round(MpvPlayerController.shortSeekStepSeconds))
                    onClicked: {
                        MpvPlayerController.seekRelative(-MpvPlayerController.shortSeekStepSeconds);
                        playerPageRoot.revealControls();
                    }
                }

                AppButton {
                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("+%1s").arg(Math.round(MpvPlayerController.shortSeekStepSeconds))
                    onClicked: {
                        MpvPlayerController.seekRelative(MpvPlayerController.shortSeekStepSeconds);
                        playerPageRoot.revealControls();
                    }
                }

                AppButton {
                    id: volumeButton

                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: MpvPlayerController.muted ? qsTr("Muted") : qsTr("%1%").arg(Math.round(
                                                                                          MpvPlayerController.volume))

                    onClicked: {
                        playerPageRoot.closeAllPopups();
                        volumePopup.open();
                    }
                }

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    id: audioButton

                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    visible: MpvPlayerController.audioTrackIds.length > 0
                    text: qsTr("Audio")
                    onClicked: {
                        playerPageRoot.closeAllPopups();
                        audioPopup.open();
                    }
                }

                AppButton {
                    id: subtitleButton

                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Subtitles")
                    onClicked: {
                        playerPageRoot.closeAllPopups();
                        subtitlePopup.open();
                    }
                }

                AppButton {
                    id: speedButton

                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("%1x").arg(MpvPlayerController.playbackSpeed)
                    onClicked: {
                        playerPageRoot.closeAllPopups();
                        speedPopup.open();
                    }
                }

                AppButton {
                    id: sleepButton

                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: MpvPlayerController.sleepTimerLabel.length > 0 ? MpvPlayerController.sleepTimerLabel : qsTr(
                                                                               "Sleep")
                    onClicked: {
                        playerPageRoot.closeAllPopups();
                        sleepPopup.open();
                    }
                }

                AppButton {
                    variant: "ghost"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Capture")
                    onClicked: {
                        MpvPlayerController.captureFrame();
                        playerPageRoot.revealControls();
                    }
                }

                AppButton {
                    variant: "secondary"
                    buttonRadius: Theme.radiusPill
                    text: qsTr("Switch to %1").arg(playerPageRoot.nextRenderer)
                    enabled: MpvPlayerController.backendAvailable
                    onClicked: {
                        MpvPlayerController.switchRenderer(playerPageRoot.nextRenderer);
                        playerPageRoot.revealControls();
                    }
                }

                AppIconButton {
                    iconName: playerPageRoot.isFullscreen ? "window-restore" : "window-maximize"
                    iconSize: Theme.iconMd
                    buttonSize: Theme.touchTargetMin
                    fillColor: Theme.controlBackground
                    tooltipText: playerPageRoot.isFullscreen ? qsTr("Exit Fullscreen") : qsTr("Fullscreen")
                    onClicked: playerPageRoot.fullscreenToggleRequested()
                }
            }
        }
    }

    // Volume & Mute Popup
    T.Popup {
        id: volumePopup

        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomBar.x + volumeButton.x
                                            + Theme.spaceXl))
        y: Math.max(Theme.spaceMd, bottomBar.y - height - Theme.spaceSm)
        width: Math.round(240 * Theme.uiScale)
        padding: Theme.spaceMd
        background: PopupPanel {}

        contentItem: RowLayout {
            spacing: Theme.spaceSm

            AppButton {
                variant: MpvPlayerController.muted ? "primary" : "ghost"
                buttonRadius: Theme.radiusPill
                text: MpvPlayerController.muted ? qsTr("Unmute") : qsTr("Mute")
                onClicked: MpvPlayerController.toggleMute()
            }

            T.Slider {
                id: volumeSlider

                Layout.fillWidth: true
                implicitHeight: Theme.touchTargetMin
                from: 0
                to: 150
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
                        width: volumeSlider.visualPosition * parent.width
                        height: parent.height
                        radius: Theme.radiusXs
                        color: Theme.accent
                    }
                }

                handle: Rectangle {
                    x: volumeSlider.leftPadding + volumeSlider.visualPosition * (volumeSlider.availableWidth - width)
                    y: volumeSlider.topPadding + volumeSlider.availableHeight / 2 - height / 2
                    implicitWidth: Theme.iconSm
                    implicitHeight: Theme.iconSm
                    radius: Theme.radiusPill
                    color: Theme.textPrimary
                }
            }
        }
    }

    // Audio Track Popup
    T.Popup {
        id: audioPopup

        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomBar.x + audioButton.x
                                            + Theme.spaceXl))
        y: Math.max(Theme.spaceMd, bottomBar.y - height - Theme.spaceSm)
        width: Theme.dialogWidthSm
        padding: Theme.spaceMd
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceXxs

            Text {
                text: qsTr("Audio Tracks")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                font.weight: Font.Bold
            }

            Repeater {
                model: MpvPlayerController.audioTrackLabels

                delegate: AppButton {
                    id: audioTrackBtn

                    required property int index
                    required property string modelData
                    readonly property int trackId: (index >= 0 && index < MpvPlayerController.audioTrackIds.length)
                                                   ? MpvPlayerController.audioTrackIds[index] : -1

                    Layout.fillWidth: true
                    variant: MpvPlayerController.activeAudioTrackId === trackId ? "primary" : "ghost"
                    text: modelData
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

    // Subtitle Track Popup
    T.Popup {
        id: subtitlePopup

        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomBar.x
                                            + subtitleButton.x + Theme.spaceXl))
        y: Math.max(Theme.spaceMd, bottomBar.y - height - Theme.spaceSm)
        width: Theme.dialogWidthSm
        padding: Theme.spaceMd
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceXxs

            Text {
                text: qsTr("Subtitles")
                color: Theme.textSecondary
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMicro
                font.weight: Font.Bold
            }

            AppButton {
                Layout.fillWidth: true
                variant: MpvPlayerController.activeSubtitleTrackId <= 0 ? "primary" : "ghost"
                text: qsTr("Off")
                onClicked: {
                    MpvPlayerController.selectSubtitleTrack(0);
                    subtitlePopup.close();
                }
            }

            Flickable {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(Math.round(280 * Theme.uiScale), subListColumn.implicitHeight)
                contentHeight: subListColumn.implicitHeight
                clip: true

                ColumnLayout {
                    id: subListColumn

                    width: parent.width
                    spacing: Theme.spaceXxs

                    Repeater {
                        model: MpvPlayerController.subtitleTrackLabels

                        delegate: AppButton {
                            id: subTrackBtn

                            required property int index
                            required property string modelData
                            readonly property int trackId: (index >= 0 && index
                                                            < MpvPlayerController.subtitleTrackIds.length)
                                                           ? MpvPlayerController.subtitleTrackIds[index] : 0

                            Layout.fillWidth: true
                            variant: MpvPlayerController.activeSubtitleTrackId === trackId ? "primary" : "ghost"
                            text: modelData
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

            Text {
                visible: MpvPlayerController.subtitleTrackIds.length === 0
                text: qsTr("No subtitle tracks loaded.")
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontCaption
            }
        }
    }

    // Playback Speed Popup
    T.Popup {
        id: speedPopup

        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomBar.x + speedButton.x
                                            + Theme.spaceXl))
        y: Math.max(Theme.spaceMd, bottomBar.y - height - Theme.spaceSm)
        width: Math.round(160 * Theme.uiScale)
        padding: Theme.spaceMd
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceXxs

            Repeater {
                model: playerPageRoot.speedOptions

                delegate: AppButton {
                    required property real modelData

                    Layout.fillWidth: true
                    variant: Math.abs(MpvPlayerController.playbackSpeed - modelData) < 0.01 ? "primary" : "ghost"
                    text: qsTr("%1x").arg(modelData)
                    onClicked: {
                        MpvPlayerController.setPlaybackSpeed(modelData);
                        speedPopup.close();
                    }
                }
            }
        }
    }

    // Sleep Timer Popup
    T.Popup {
        id: sleepPopup

        x: Math.max(Theme.spaceMd, Math.min(playerPageRoot.width - width - Theme.spaceMd, bottomBar.x + sleepButton.x
                                            + Theme.spaceXl))
        y: Math.max(Theme.spaceMd, bottomBar.y - height - Theme.spaceSm)
        width: Math.round(220 * Theme.uiScale)
        padding: Theme.spaceMd
        background: PopupPanel {}

        contentItem: ColumnLayout {
            spacing: Theme.spaceXxs

            Repeater {
                model: playerPageRoot.sleepLabels

                delegate: AppButton {
                    id: sleepOptionBtn

                    required property int index
                    required property string modelData
                    readonly property int modeValue: playerPageRoot.sleepValues[index]

                    Layout.fillWidth: true
                    variant: MpvPlayerController.sleepTimerMode === modeValue ? "primary" : "ghost"
                    text: modelData
                    onClicked: {
                        MpvPlayerController.setSleepMode(modeValue);
                        sleepPopup.close();
                    }
                }
            }
        }
    }
}
