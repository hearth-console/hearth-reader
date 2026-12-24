pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// What there is to read, by rows.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.home
    readonly property bool focused: !covered && !reader.touch
    readonly property real cardWidth: 184 * metrics.unit
    // The series of the drives fill the width, as in a library.
    readonly property int across: metrics.libraryColumns(width)
    readonly property real gridCardWidth: metrics.libraryTileWidth(width)

    onAcrossChanged: reader.setColumnsAtHome(across)
    Component.onCompleted: reader.setColumnsAtHome(across)

    function heading(row: var): string {
        switch (row.about) {
        case "started":
            //: Comics that the reader has not finished.
            return qsTr("Continue reading");
        case "drives":
            //: Comics of a drive plugged into the console.
            return row.isFirst ? qsTr("On the USB drive") : "";
        case "library":
            return row.name;
        default:
            return "";
        }
    }

    UiText {
        x: root.metrics.marginX
        y: root.metrics.marginTop
        height: buttons.height
        metrics: root.metrics
        textStyle: UiText.Title
        text: "Hearth Reader"
    }

    Row {
        id: buttons

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: root.metrics.marginTop
        spacing: root.metrics.space3

        component Button: IconPill {
            required property int place

            metrics: root.metrics
            focused: root.focused && root.view.row < 0 && root.view.top === place
            onChosen: root.reader.choose(0, place)
        }

        Button {
            place: 0
            icon: "magnifying-glass"
            text: qsTr("Search")
        }

        Button {
            place: 1
            icon: "gear-six"
            text: qsTr("Settings")
        }

        Button {
            place: 2
            icon: "sign-out"
            //: Closes the application.
            text: qsTr("Quit")
        }
    }

    Waiting {
        anchors.centerIn: parent
        metrics: root.metrics
        expected: root.view.waiting && root.view.count === 0
    }

    ListView {
        id: rows

        anchors.fill: parent
        anchors.topMargin: root.metrics.contentTop
        clip: true
        spacing: root.metrics.space4
        bottomMargin: root.metrics.space7 + root.metrics.space6
        model: root.view.count
        currentIndex: Math.max(0, root.view.row)
        // A new model sends the list back to its start.
        onModelChanged: currentIndex = Qt.binding(() => Math.max(0, root.view.row))
        highlightRangeMode: ListView.ApplyRange
        preferredHighlightBegin: 0
        preferredHighlightEnd: height * 0.6
        highlightMoveDuration: Tokens.durationSlow
        highlightMoveVelocity: -1
        boundsBehavior: Flickable.StopAtBounds

        delegate: Loader {
            id: line

            required property int index

            readonly property var row: root.reader.edition, root.view, root.reader.homeRowAt(index)
            readonly property bool current: root.focused && index === root.view.row
            readonly property bool inGrid: row.about === "drives"
            readonly property real cardWidth: inGrid ? root.gridCardWidth : root.cardWidth

            width: rows.width
            sourceComponent: row.about === "notice" ? notice : cards

            Component {
                id: notice

                NoticeRow {
                    metrics: root.metrics
                    notice: line.row.notice ?? ""
                    focused: line.current
                    onChosen: root.reader.choose(line.index + 1, 0)
                }
            }

            Component {
                id: cards

                Column {
                    UiText {
                        visible: text !== ""
                        leftPadding: root.metrics.marginX
                        bottomPadding: root.metrics.space3
                        topPadding: root.metrics.space3
                        metrics: root.metrics
                        textStyle: UiText.Label
                        text: root.heading(line.row)
                    }

                    ListView {
                        id: shelf

                        width: line.width
                        height: line.cardWidth * 1.42 + root.metrics.space3 + 2 * root.metrics.captionLine
                        orientation: ListView.Horizontal
                        spacing: line.inGrid ? root.metrics.libraryGap : root.metrics.homeTileGap
                        interactive: !line.inGrid
                        leftMargin: root.metrics.marginX
                        rightMargin: root.metrics.marginX
                        model: line.row.count ?? 0
                        currentIndex: line.row.column ?? 0
                        onModelChanged: currentIndex = Qt.binding(() => line.row.column ?? 0)
                        highlightRangeMode: ListView.ApplyRange
                        // The card before the one that has the focus stays in sight.
                        preferredHighlightBegin: root.metrics.marginX + line.cardWidth + spacing
                        preferredHighlightEnd: width - root.metrics.marginX
                        highlightMoveDuration: Tokens.durationSlow
                        highlightMoveVelocity: -1
                        boundsBehavior: Flickable.StopAtBounds

                        delegate: CoverCard {
                            required property int index

                            readonly property bool started: line.row.about === "started"

                            width: line.cardWidth
                            metrics: root.metrics
                            card: root.reader.edition, root.reader.homeCardAt(line.index, index)
                            focused: line.current && index === line.row.column
                            title: {
                                if (card.more)
                                    //: The last card of a row, which opens all the others.
                                    return qsTr("See all");
                                return (started ? card.series : card.title) ?? "";
                            }
                            subtitle: started ? Words.shortly(card.name) : ""
                            onChosen: root.reader.choose(line.index + 1, index)
                        }
                    }
                }
            }
        }
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        hints: [
            {
                button: HintBar.Back,
                label: qsTr("Quit")
            },
            {
                button: HintBar.Accept,
                label: qsTr("Open")
            }
        ]
    }
}
