pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as T
import Stremio

Item {
    id: calendarPageRoot

    readonly property bool showCalendarContent: AuthController.authenticated || CalendarController.cellsModel.count > 0
    property Item lastDayCell: null
    readonly property Item pageHeading: monthTitleText

    onVisibleChanged: {
        if (visible) {
            A11y.say(calendarPageRoot, qsTr("%1 page").arg(qsTr("Calendar")), false);
            // The month title lives in the authenticated layout; forcing
            // focus onto it while hidden strands keyboard users.
            if (showCalendarContent) {
                monthTitleText.forceActiveFocus();
            }
        }
    }

    // Unauthenticated empty state
    PageState {
        anchors.centerIn: parent
        width: Math.min(calendarPageRoot.width - Theme.spaceXl * 2, Math.round(440 * Theme.uiScale))
        visible: !calendarPageRoot.showCalendarContent
        iconName: "calendar-outline"
        title: qsTr("Schedule your personal watching calendar")
        description: qsTr("Log in to see release dates for series in your Library.")
        announceOnShow: false
    }

    // Authenticated calendar view
    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceXl
        anchors.rightMargin: Theme.spaceXl
        anchors.topMargin: Theme.spaceSm
        anchors.bottomMargin: Theme.spaceLg
        spacing: Theme.spaceLg
        visible: calendarPageRoot.showCalendarContent

        // Left: Month toolbar + unified calendar surface
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.spaceMd

            // Native desktop month toolbar
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceMd

                RowLayout {
                    spacing: Theme.spaceSm

                    Text {
                        id: monthTitleText

                        objectName: "calendarMonthTitle"
                        text: CalendarController.selectedMonth
                        textFormat: Text.PlainText
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH1
                        font.weight: Font.DemiBold
                        Accessible.role: Accessible.Heading
                        focus: true
                        Layout.alignment: Qt.AlignBaseline
                    }

                    Text {
                        text: CalendarController.selectedYear > 0 ? qsTr("%1").arg(CalendarController.selectedYear) : ""
                        textFormat: Text.PlainText
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH2
                        font.weight: Font.Medium
                        Layout.alignment: Qt.AlignBaseline
                    }
                }

                Item {
                    Layout.fillWidth: true
                }

                RowLayout {
                    spacing: Theme.spaceSm

                    AppButton {
                        objectName: "calendarPrevMonthButton"
                        variant: "overlay"
                        buttonRadius: Theme.radiusPill
                        iconName: "chevron-back"
                        text: CalendarController.previousMonth
                        enabled: !CalendarController.loading && CalendarController.previousMonth.length > 0
                        Accessible.name: qsTr("Previous month %1").arg(CalendarController.previousMonth)
                        onClicked: CalendarController.previous()
                    }

                    AppButton {
                        objectName: "calendarNextMonthButton"
                        variant: "overlay"
                        buttonRadius: Theme.radiusPill
                        trailingIconName: "chevron-forward"
                        text: CalendarController.nextMonth
                        enabled: !CalendarController.loading && CalendarController.nextMonth.length > 0
                        Accessible.name: qsTr("Next month %1").arg(CalendarController.nextMonth)
                        onClicked: CalendarController.next()
                    }
                }
            }

            // Weekday header row
            RowLayout {
                Layout.fillWidth: true
                spacing: 1

                Repeater {
                    model: CalendarController.weekdayNames

                    delegate: Text {
                        required property string modelData

                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        horizontalAlignment: Text.AlignHCenter
                        text: modelData
                        textFormat: Text.PlainText
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                        Accessible.ignored: true
                    }
                }
            }

            // Unified calendar container
            Rectangle {
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 0
                color: Theme.backgroundElevated
                border.color: Theme.highContrast ? Theme.border : Theme.settingsRowDivider
                border.width: Theme.borderWidth

                ColumnLayout {
                    anchors.fill: parent
                    spacing: 0

                    // Loading skeleton
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        color: Theme.settingsRowDivider
                        visible: CalendarController.loading
                        Accessible.role: Accessible.ProgressBar
                        Accessible.name: qsTr("Loading calendar…")

                        GridLayout {
                            anchors.fill: parent
                            columns: 7
                            columnSpacing: 1
                            rowSpacing: 1

                            Repeater {
                                model: 35

                                delegate: Rectangle {
                                    id: calendarSkeletonCell

                                    required property int index

                                    Layout.fillWidth: true
                                    Layout.fillHeight: true
                                    color: Theme.surface
                                    Accessible.ignored: true

                                    ColumnLayout {
                                        anchors.fill: parent
                                        anchors.margins: Theme.spaceSm
                                        spacing: Theme.spaceXs

                                        SkeletonBlock {
                                            Layout.preferredWidth: 24
                                            Layout.preferredHeight: 16
                                            radius: Theme.radiusXs
                                        }

                                        SkeletonBlock {
                                            visible: calendarSkeletonCell.index % 3 === 0
                                            Layout.fillWidth: true
                                            Layout.preferredHeight: 14
                                            radius: Theme.radiusXs
                                        }

                                        Item {
                                            Layout.fillHeight: true
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Month day grid over hairline dividers
                    Rectangle {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        color: Theme.settingsRowDivider
                        visible: !CalendarController.loading && CalendarController.cellsModel.count > 0

                        GridLayout {
                            id: calendarGrid
                            objectName: "calendarGrid"

                            anchors.fill: parent
                            columns: 7
                            columnSpacing: 1
                            rowSpacing: 1

                            Repeater {
                                model: CalendarController.cellsModel

                                delegate: T.AbstractButton {
                                    id: dayCellRoot

                                    required property bool blank
                                    required property int day
                                    required property bool today
                                    required property bool selected
                                    required property int itemCount
                                    required property CalendarItemListModel itemsModel

                                    Layout.fillWidth: true
                                    Layout.fillHeight: true
                                    Layout.preferredWidth: 1
                                    Layout.preferredHeight: 1
                                    Layout.minimumWidth: Theme.touchTargetMin
                                    Layout.minimumHeight: Theme.touchTargetMin
                                    enabled: !dayCellRoot.blank
                                    Accessible.role: Accessible.Button
                                    Accessible.ignored: dayCellRoot.blank
                                    Accessible.expandable: !dayCellRoot.blank
                                    Accessible.expanded: dayCellRoot.selected
                                    Accessible.name: {
                                        if (dayCellRoot.blank) {
                                            return "";
                                        }
                                        const date = qsTr("%1 %2, %3").arg(CalendarController.selectedMonth).arg(
                                                  dayCellRoot.day).arg(CalendarController.selectedYear);
                                        const items = dayCellRoot.itemCount === 1 ? qsTr("%1 item").arg(
                                                                                        dayCellRoot.itemCount) : qsTr(
                                                                                        "%1 items").arg(
                                                                                        dayCellRoot.itemCount);
                                        const base = dayCellRoot.today ? qsTr("%1, Today, %2").arg(date).arg(items) : qsTr(
                                                                             "%1, %2").arg(date).arg(items);
                                        return dayCellRoot.selected ? qsTr("%1, Selected").arg(base) : base;
                                    }
                                    onClicked: {
                                        CalendarController.selectDay(dayCellRoot.day);
                                        calendarPageRoot.lastDayCell = dayCellRoot;
                                        if (dayDrawer.visible && selectedDayList.visible) {
                                            selectedDayList.forceActiveFocus();
                                        }
                                    }

                                    background: Rectangle {
                                        color: {
                                            if (dayCellRoot.blank) {
                                                return Theme.backgroundElevated;
                                            }
                                            if (dayCellRoot.selected) {
                                                return Theme.accentSoft;
                                            }
                                            if (dayCellRoot.hovered) {
                                                return Theme.surfaceHover;
                                            }
                                            if (dayCellRoot.today) {
                                                return Theme.surfacePressed;
                                            }
                                            return Theme.surface;
                                        }
                                        border.width: dayCellRoot.blank ? 0 : (dayCellRoot.visualFocus
                                                                               || dayCellRoot.selected
                                                                               ? Theme.focusRingWidth : 0)
                                        border.color: {
                                            if (dayCellRoot.visualFocus) {
                                                return Theme.focusRingColor;
                                            }
                                            if (dayCellRoot.selected) {
                                                return Theme.accent;
                                            }
                                            return "transparent";
                                        }

                                        Behavior on color {
                                            enabled: dayCellRoot.visible && !Theme.reducedMotion
                                            ColorAnimation {
                                                duration: Theme.animFast
                                            }
                                        }
                                    }

                                    contentItem: Item {
                                        visible: !dayCellRoot.blank
                                        clip: true

                                        RowLayout {
                                            id: cellHeaderRow
                                            anchors.left: parent.left
                                            anchors.right: parent.right
                                            anchors.top: parent.top
                                            anchors.margins: Theme.spaceXs
                                            spacing: Theme.spaceXxs

                                            Rectangle {
                                                Layout.preferredWidth: Math.max(24, Math.round(24 * Theme.uiScale))
                                                Layout.preferredHeight: Math.max(24, Math.round(24 * Theme.uiScale))
                                                radius: width / 2
                                                color: dayCellRoot.today ? Theme.accent : "transparent"

                                                Text {
                                                    anchors.centerIn: parent
                                                    text: dayCellRoot.day > 0 ? qsTr("%1").arg(dayCellRoot.day) : ""
                                                    textFormat: Text.PlainText
                                                    color: dayCellRoot.today ? Theme.textOnAccent : (
                                                                                   dayCellRoot.selected
                                                                                   ? Theme.textPrimary : (
                                                                                         dayCellRoot.itemCount > 0
                                                                                         ? Theme.textPrimary :
                                                                                           Theme.textSecondary))
                                                    font.family: Theme.fontFamily
                                                    font.pixelSize: Theme.fontCaption
                                                    font.weight: dayCellRoot.today || dayCellRoot.selected ? Font.Bold :
                                                                                                             Font.Medium
                                                }
                                            }

                                            Item {
                                                Layout.fillWidth: true
                                            }

                                            AppBadge {
                                                visible: dayCellRoot.itemCount > 0
                                                text: qsTr("%1").arg(dayCellRoot.itemCount)
                                                fillColor: Theme.accentSoft
                                                labelColor: Theme.accentBright
                                                borderColor: "transparent"
                                                labelWeight: Font.Bold
                                                horizontalPadding: Theme.spaceXs
                                                Accessible.ignored: true
                                            }
                                        }

                                        Row {
                                            anchors.left: parent.left
                                            anchors.right: parent.right
                                            anchors.top: cellHeaderRow.bottom
                                            anchors.bottom: parent.bottom
                                            anchors.leftMargin: Theme.spaceXs
                                            anchors.rightMargin: Theme.spaceXs
                                            anchors.topMargin: Theme.spaceXxs
                                            anchors.bottomMargin: Theme.spaceXs
                                            spacing: Theme.spaceXxs
                                            visible: dayCellRoot.itemCount > 0
                                            clip: true

                                            Repeater {
                                                model: dayCellRoot.itemsModel

                                                delegate: Rectangle {
                                                    id: posterFrame

                                                    required property int index
                                                    required property string posterSource

                                                    visible: index < 3
                                                    height: parent ? parent.height : 0
                                                    width: Math.round(height * 2 / 3)
                                                    radius: Theme.radiusXs
                                                    color: Theme.controlBackground
                                                    border.color: Theme.settingsCardBorder
                                                    border.width: 1
                                                    clip: true
                                                    Accessible.ignored: true

                                                    Image {
                                                        anchors.fill: parent
                                                        source: posterFrame.posterSource
                                                        fillMode: Image.PreserveAspectCrop
                                                        asynchronous: true
                                                        cache: true
                                                        mipmap: false
                                                        sourceSize.width: ThemeHelper.cappedLogicalSize(80,
                                                                                                        Screen.devicePixelRatio,
                                                                                                        256)
                                                        sourceSize.height: ThemeHelper.cappedLogicalSize(120,
                                                                                                         Screen.devicePixelRatio,
                                                                                                         256)
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    PageState {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: AuthController.authenticated && !CalendarController.loading
                                 && CalendarController.cellsModel.count === 0
                        iconName: "calendar-outline"
                        title: qsTr("No calendar days available")
                    }
                }
            }
        }

        // Right: Selected day schedule panel (native desktop inspector pane)
        Rectangle {
            id: dayDrawer

            objectName: "calendarDayDrawer"
            Layout.preferredWidth: Theme.previewDrawerWidth
            Layout.fillHeight: true
            radius: 0
            color: Theme.backgroundElevated
            border.color: Theme.highContrast ? Theme.border : "transparent"
            border.width: Theme.highContrast ? Theme.borderWidth : 0
            visible: CalendarController.selectedDay > 0 && !CalendarController.loading
            Accessible.role: Accessible.Grouping
            Accessible.labelledBy: dayDrawerHeading

            Keys.onEscapePressed: {
                if (calendarPageRoot.lastDayCell !== null) {
                    calendarPageRoot.lastDayCell.forceActiveFocus(Qt.TabFocusReason);
                }
            }

            Rectangle {
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                width: 1
                color: Theme.settingsRowDivider
                visible: !Theme.highContrast
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXxs

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Theme.spaceSm

                        Text {
                            id: dayDrawerHeading

                            Layout.fillWidth: true
                            text: CalendarController.selectedDay > 0 ? qsTr("%1 %2, %3").arg(
                                                                           CalendarController.selectedMonth).arg(
                                                                           CalendarController.selectedDay).arg(
                                                                           CalendarController.selectedYear) : ""
                            textFormat: Text.PlainText
                            color: Theme.textPrimary
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontH2
                            font.weight: Font.DemiBold
                            elide: Text.ElideRight
                        }

                        AppBadge {
                            visible: CalendarController.selectedDayIsToday
                            text: qsTr("Today")
                            fillColor: Theme.accentSoft
                            labelColor: Theme.accentBright
                            borderColor: "transparent"
                            labelWeight: Font.Bold
                            horizontalPadding: Theme.spaceSm
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: CalendarController.selectedDayItemsModel.count > 0
                        text: CalendarController.selectedDayItemsModel.count === 1 ? qsTr("%1 release").arg(
                                                                                         CalendarController.selectedDayItemsModel.count) :
                                                                                     qsTr("%1 releases").arg(
                                                                                         CalendarController.selectedDayItemsModel.count)
                        textFormat: Text.PlainText
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        font.weight: Font.Medium
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 1
                    color: Theme.settingsRowDivider
                }

                PageState {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    visible: CalendarController.selectedDayItemsModel.count === 0
                    iconName: "calendar-outline"
                    title: qsTr("No releases scheduled for this day")
                    announceOnShow: false
                }

                ListView {
                    id: selectedDayList
                    objectName: "calendarSelectedDayList"

                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    visible: CalendarController.selectedDayItemsModel.count > 0
                    clip: true
                    spacing: Theme.spaceSm
                    model: CalendarController.selectedDayItemsModel

                    T.ScrollBar.vertical: AppScrollBar {
                        id: selectedDayScrollBar
                    }

                    SmoothWheelHandler {
                        targetFlickable: selectedDayList
                        verticalScrollBar: selectedDayScrollBar
                    }

                    delegate: T.AbstractButton {
                        id: dayItemDelegate

                        required property string metaId
                        required property string mediaType
                        required property string videoId
                        required property string title
                        required property string episodeTitle
                        required property int season
                        required property int episode
                        required property string posterSource

                        readonly property string episodeLabel: {
                            const hasSeasonEpisode = dayItemDelegate.season >= 0 && dayItemDelegate.episode >= 0;
                            const s = (dayItemDelegate.season < 10 ? "0" : "") + dayItemDelegate.season;
                            const e = (dayItemDelegate.episode < 10 ? "0" : "") + dayItemDelegate.episode;
                            const code = hasSeasonEpisode ? qsTr("S%1E%2").arg(s).arg(e) : "";
                            if (code.length > 0 && dayItemDelegate.episodeTitle.length > 0) {
                                return qsTr("%1 · %2").arg(code).arg(dayItemDelegate.episodeTitle);
                            }
                            if (code.length > 0) {
                                return code;
                            }
                            return dayItemDelegate.episodeTitle;
                        }

                        width: selectedDayList.width
                        height: Math.round(88 * Theme.uiScale)
                        Accessible.role: Accessible.Button
                        Accessible.name: dayItemDelegate.episodeLabel.length > 0 ? qsTr("%1, %2").arg(
                                                                                       dayItemDelegate.title).arg(
                                                                                       dayItemDelegate.episodeLabel) :
                                                                                   dayItemDelegate.title
                        onClicked: CalendarController.selectItem(dayItemDelegate.metaId, dayItemDelegate.mediaType,
                                                                 dayItemDelegate.videoId)

                        background: RowButtonBackground {
                            hovered: dayItemDelegate.hovered
                            down: dayItemDelegate.down
                            focused: dayItemDelegate.visualFocus
                            restFill: Theme.settingsCardBackground
                            restBorder: Theme.highContrast ? Theme.border : Theme.settingsCardBorder
                        }

                        contentItem: RowLayout {
                            spacing: Theme.spaceMd

                            Rectangle {
                                Layout.preferredWidth: Math.round(48 * Theme.uiScale)
                                Layout.preferredHeight: Math.round(70 * Theme.uiScale)
                                radius: Theme.radiusSm
                                color: Theme.controlBackground
                                border.color: Theme.settingsCardBorder
                                border.width: 1
                                clip: true

                                Image {
                                    anchors.fill: parent
                                    source: dayItemDelegate.posterSource
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    cache: true
                                    mipmap: false
                                    sourceSize.width: ThemeHelper.cappedLogicalSize(48, Screen.devicePixelRatio, 256)
                                    sourceSize.height: ThemeHelper.cappedLogicalSize(70, Screen.devicePixelRatio, 256)
                                }
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: Theme.spaceXxs

                                Text {
                                    Layout.fillWidth: true
                                    text: dayItemDelegate.title
                                    textFormat: Text.PlainText
                                    color: Theme.textPrimary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontBody
                                    font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                }

                                Text {
                                    Layout.fillWidth: true
                                    visible: dayItemDelegate.episodeLabel.length > 0
                                    text: dayItemDelegate.episodeLabel
                                    textFormat: Text.PlainText
                                    color: Theme.textSecondary
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontCaption
                                    font.weight: Font.Normal
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: dayItemDelegate.mediaType.length > 0 ? dayItemDelegate.mediaType : qsTr(
                                                                                     "series")
                                    textFormat: Text.PlainText
                                    font.capitalization: Font.AllUppercase
                                    font.letterSpacing: Theme.trackingEyebrow
                                    color: Theme.textMuted
                                    font.family: Theme.fontFamily
                                    font.pixelSize: Theme.fontMicro
                                    font.weight: Font.Medium
                                    elide: Text.ElideRight
                                }
                            }

                            AppIcon {
                                iconName: "chevron-forward"
                                iconSize: Theme.iconMd
                                tintColor: dayItemDelegate.hovered ? Theme.textPrimary : Theme.textMuted
                            }
                        }
                    }
                }
            }
        }
    }
}
