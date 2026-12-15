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

        // Left: Month navigation + 7-column calendar grid
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: Theme.spaceMd

            // Month switcher header
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceLg

                Item {
                    Layout.fillWidth: true
                }

                AppButton {
                    objectName: "calendarPrevMonthButton"
                    variant: "ghost"
                    iconName: "chevron-back"
                    text: CalendarController.previousMonth
                    enabled: !CalendarController.loading && CalendarController.previousMonth.length > 0
                    Accessible.name: qsTr("Previous month %1").arg(CalendarController.previousMonth)
                    onClicked: CalendarController.previous()
                }

                ColumnLayout {
                    Layout.preferredWidth: 160
                    spacing: 0

                    Text {
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        text: CalendarController.selectedYear > 0 ? qsTr("%1").arg(CalendarController.selectedYear) : ""
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        font.weight: Font.Medium
                    }

                    Text {
                        id: monthTitleText

                        objectName: "calendarMonthTitle"
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        text: CalendarController.selectedMonth
                        color: Theme.textPrimary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontH1
                        font.weight: Font.DemiBold
                        font.underline: monthTitleText.activeFocus
                        Accessible.role: Accessible.Heading
                        focus: true
                    }
                }

                T.Button {
                    id: nextMonthButton
                    objectName: "calendarNextMonthButton"

                    enabled: !CalendarController.loading && CalendarController.nextMonth.length > 0
                    implicitWidth: nextBtnRow.implicitWidth + Theme.spaceXl + Theme.spaceXxs
                    implicitHeight: Theme.controlHeightMin
                    Accessible.name: qsTr("Next month %1").arg(CalendarController.nextMonth)
                    onClicked: CalendarController.next()

                    background: Rectangle {
                        radius: Theme.radiusMd
                        color: !nextMonthButton.enabled ? "transparent" : (nextMonthButton.down ? Theme.overlayPressed : (
                                                                                                      nextMonthButton.hovered
                                                                                                      ? Theme.overlayHover :
                                                                                                        "transparent"))
                        border.width: nextMonthButton.visualFocus ? Theme.focusRingWidth : 0
                        border.color: nextMonthButton.visualFocus ? Theme.focusRingColor : "transparent"
                    }

                    contentItem: RowLayout {
                        id: nextBtnRow
                        spacing: Theme.spaceSm

                        Text {
                            text: CalendarController.nextMonth
                            color: nextMonthButton.enabled ? Theme.textPrimary : Theme.textMuted
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontBody
                            font.weight: Font.DemiBold
                        }

                        AppIcon {
                            iconName: "chevron-forward"
                            iconSize: Theme.iconMd
                            tintColor: nextMonthButton.enabled ? Theme.textPrimary : Theme.textMuted
                        }
                    }
                }

                Item {
                    Layout.fillWidth: true
                }
            }

            // Weekday header row
            RowLayout {
                Layout.fillWidth: true
                spacing: Theme.spaceXxs

                Repeater {
                    model: CalendarController.weekdayNames

                    delegate: Text {
                        required property string modelData

                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        horizontalAlignment: Text.AlignHCenter
                        text: modelData
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontCaption
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                        Accessible.ignored: true
                    }
                }
            }

            // Loading state
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: CalendarController.loading

                ColumnLayout {
                    anchors.centerIn: parent
                    spacing: Theme.spaceMd

                    Rectangle {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredWidth: 48
                        Layout.preferredHeight: 48
                        radius: width / 2
                        color: Theme.surface
                        border.color: Theme.border
                        border.width: Theme.borderWidth

                        AppIcon {
                            anchors.centerIn: parent
                            iconName: "calendar"
                            iconSize: Theme.icon2xl
                            tintColor: Theme.accentHover
                        }
                    }

                    Text {
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Loading calendar…")
                        color: Theme.textSecondary
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontBody
                    }
                }
            }

            // Month day grid
            GridLayout {
                id: calendarGrid
                objectName: "calendarGrid"

                Layout.fillWidth: true
                Layout.fillHeight: true
                columns: 7
                columnSpacing: Theme.spaceXxs
                rowSpacing: Theme.spaceXxs
                visible: !CalendarController.loading && CalendarController.cellsModel.count > 0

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
                            const items = dayCellRoot.itemCount === 1 ? qsTr("%1 item").arg(dayCellRoot.itemCount) : qsTr(
                                                                            "%1 items").arg(dayCellRoot.itemCount);
                            const base = dayCellRoot.today ? qsTr("%1, Today, %2").arg(date).arg(items) : qsTr("%1, %2").arg(
                                                                 date).arg(items);
                            return dayCellRoot.selected ? qsTr("%1, Selected").arg(base) : base;
                        }
                        onClicked: {
                            CalendarController.selectDay(dayCellRoot.day);
                            calendarPageRoot.lastDayCell = dayCellRoot;
                            if (dayDrawer.visible) {
                                dayDrawer.forceActiveFocus();
                            }
                        }

                        background: Rectangle {
                            radius: Theme.radiusSm
                            color: {
                                if (dayCellRoot.blank) {
                                    return "transparent";
                                }
                                if (dayCellRoot.selected) {
                                    return Theme.surfacePressed;
                                }
                                if (dayCellRoot.hovered) {
                                    return Theme.surfaceHover;
                                }
                                return Theme.surface;
                            }
                            border.width: dayCellRoot.blank ? 0 : (dayCellRoot.selected || dayCellRoot.visualFocus
                                                                   ? Theme.focusRingWidth : Theme.borderWidth)
                            border.color: {
                                if (dayCellRoot.blank) {
                                    return "transparent";
                                }
                                if (dayCellRoot.visualFocus) {
                                    return Theme.focusRingColor;
                                }
                                if (dayCellRoot.selected) {
                                    return Theme.accent;
                                }
                                return Theme.borderSubtle;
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
                                    Layout.preferredWidth: 26
                                    Layout.preferredHeight: 26
                                    radius: width / 2
                                    color: dayCellRoot.today ? Theme.accent : "transparent"

                                    Text {
                                        anchors.centerIn: parent
                                        text: dayCellRoot.day > 0 ? qsTr("%1").arg(dayCellRoot.day) : ""
                                        color: dayCellRoot.today ? Theme.textOnAccent : Theme.textPrimary
                                        font.family: Theme.fontFamily
                                        font.pixelSize: Theme.fontCaption
                                        font.weight: dayCellRoot.today || dayCellRoot.selected ? Font.Bold : Font.Medium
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
                                    labelWeight: Font.Bold
                                    horizontalPadding: Theme.spaceXxs
                                    Accessible.ignored: true
                                }
                            }

                            Row {
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: cellHeaderRow.bottom
                                anchors.bottom: parent.bottom
                                anchors.margins: Theme.spaceXs
                                spacing: Theme.spaceXxs
                                visible: dayCellRoot.itemCount > 0
                                clip: true

                                Repeater {
                                    model: dayCellRoot.itemsModel

                                    delegate: Item {
                                        id: posterButton

                                        required property int index
                                        required property string posterSource

                                        visible: index < 3
                                        height: parent ? parent.height : 0
                                        width: height * 2 / 3
                                        Accessible.ignored: true

                                        Image {
                                            anchors.fill: parent
                                            source: posterButton.posterSource
                                            fillMode: Image.PreserveAspectCrop
                                            asynchronous: true
                                            cache: true
                                            mipmap: false
                                            sourceSize.width: ThemeHelper.cappedLogicalSize(80, Screen.devicePixelRatio,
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

            PageState {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: AuthController.authenticated && !CalendarController.loading
                         && CalendarController.cellsModel.count === 0
                iconName: "calendar-outline"
                title: qsTr("No calendar days available")
            }
        }

        // Right: Selected day schedule panel
        Rectangle {
            id: dayDrawer

            objectName: "calendarDayDrawer"
            Layout.preferredWidth: Theme.previewDrawerWidth
            Layout.fillHeight: true
            radius: Theme.radiusLg
            color: Theme.backgroundElevated
            border.color: dayDrawer.activeFocus ? Theme.focusRingColor : Theme.border
            border.width: dayDrawer.activeFocus ? Theme.focusRingWidth : Theme.borderWidth
            visible: CalendarController.selectedDay > 0 && !CalendarController.loading
            focus: true
            Accessible.role: Accessible.Grouping
            Accessible.labelledBy: dayDrawerHeading

            Keys.onEscapePressed: {
                if (calendarPageRoot.lastDayCell !== null) {
                    calendarPageRoot.lastDayCell.forceActiveFocus(Qt.TabFocusReason);
                }
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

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
                        labelWeight: Font.Bold
                        horizontalPadding: Theme.spaceSm
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Theme.borderWidth
                    color: Theme.borderSubtle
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

                    T.ScrollBar.vertical: AppScrollBar {}

                    delegate: T.AbstractButton {
                        id: dayItemDelegate

                        required property string metaId
                        required property string mediaType
                        required property string videoId
                        required property string title
                        required property string posterSource

                        width: selectedDayList.width
                        height: 84
                        Accessible.role: Accessible.Button
                        Accessible.name: dayItemDelegate.title
                        onClicked: CalendarController.selectItem(dayItemDelegate.metaId, dayItemDelegate.mediaType,
                                                                 dayItemDelegate.videoId)

                        background: RowButtonBackground {
                            hovered: dayItemDelegate.hovered
                            down: dayItemDelegate.down
                            focused: dayItemDelegate.visualFocus
                        }

                        contentItem: RowLayout {
                            spacing: Theme.spaceMd

                            Rectangle {
                                Layout.preferredWidth: 46
                                Layout.preferredHeight: 68
                                radius: Theme.radiusSm
                                color: Theme.controlBackground
                                clip: true

                                Image {
                                    anchors.fill: parent
                                    source: dayItemDelegate.posterSource
                                    fillMode: Image.PreserveAspectCrop
                                    asynchronous: true
                                    cache: true
                                    mipmap: false
                                    sourceSize.width: ThemeHelper.cappedLogicalSize(46, Screen.devicePixelRatio, 256)
                                    sourceSize.height: ThemeHelper.cappedLogicalSize(68, Screen.devicePixelRatio, 256)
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
                                    maximumLineCount: 2
                                    wrapMode: Text.WordWrap
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: dayItemDelegate.mediaType.length > 0 ? dayItemDelegate.mediaType : qsTr(
                                                                                     "series")
                                    font.capitalization: Font.AllUppercase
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
                                tintColor: Theme.textMuted
                            }
                        }
                    }
                }
            }
        }
    }
}
