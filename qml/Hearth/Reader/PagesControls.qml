pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// Where the reader is in the book, and how it is shown, over the pages.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool shown

    readonly property var view: reader.reading
    // The spread under the finger that looks for one, or -1.
    property int sought: -1

    function label(control: string): string {
        switch (control) {
        case "previous":
            //: The book before this one.
            return qsTr("Previous");
        case "next":
            //: The book after this one.
            return qsTr("Next");
        case "display":
            if (view.display === "two")
                return qsTr("Two pages");
            //: The pages one under the other, as webtoons are read.
            return view.display === "one" ? qsTr("One page") : qsTr("Strip");
        case "direction":
            return view.rightToLeft ? qsTr("Right to left") : qsTr("Left to right");
        case "shift":
            //: Changes which pages are side by side, by one page.
            return qsTr("Shift by one page");
        default:
            return "";
        }
    }

    function icon(control: string): string {
        switch (control) {
        case "previous":
            return "skip-back";
        case "next":
            return "skip-forward";
        case "display":
            return view.display === "two" ? "book-open" : view.display === "one" ? "file" : "scroll";
        case "direction":
            return view.rightToLeft ? "arrow-left" : "arrow-right";
        default:
            return "swap";
        }
    }

    function pages(): string {
        const first = (sought < 0 ? view.first : reader.spreadAt(sought).pages[0]?.page ?? 0) + 1;
        const last = sought < 0 ? view.last + 1 : first;
        //: %1 is a page or two, "12" or "12–13", and %2 how many pages there are.
        return qsTr("%1 of %2").arg(last > first ? `${first}–${last}` : first).arg(view.pages);
    }

    opacity: shown ? 1 : 0
    visible: opacity > 0
    enabled: shown

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
        }
    }

    // A finger between two buttons does not touch the pages.
    component Panel: Rectangle {
        width: root.width
        color: Qt.alpha(Tokens.bgOverlay, 0.96)

        MultiPointTouchArea {
            anchors.fill: parent
            mouseEnabled: false
        }
    }

    Panel {
        height: header.y + header.height + root.metrics.space4
    }

    Header {
        id: header

        y: root.metrics.space4
        reader: root.reader
        metrics: root.metrics
        overPages: true
        titleWidth: root.width - 300 * root.metrics.unit
        //: %1 is a series, and %2 one of its books.
        title: root.view.book ? qsTr("%1 · %2").arg(root.view.book.series).arg(Words.book(root.view.book.name)) : ""
    }

    Panel {
        id: panel

        anchors.bottom: parent.bottom
        height: column.height + 2 * root.metrics.space5

        Column {
            id: column

            x: root.metrics.marginX
            y: root.metrics.space5
            width: parent.width - 2 * x
            spacing: root.metrics.space4

            UiText {
                anchors.horizontalCenter: parent.horizontalCenter
                metrics: root.metrics
                textStyle: UiText.Label
                text: root.visible && root.view.pages ? root.pages() : ""
            }

            Item {
                id: bar

                readonly property int last: Math.max(1, (root.view.spreads ?? 1) - 1)
                readonly property real place: (root.sought < 0 ? root.view.spread ?? 0 : root.sought) / last
                readonly property bool focused: !root.reader.touch && root.view.control < 0

                width: parent.width
                height: root.metrics.sliderKnob * 2

                Rectangle {
                    id: track

                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width
                    height: root.metrics.sliderTrack
                    radius: height / 2
                    color: Tokens.strokeStrong

                    Rectangle {
                        x: root.view.goesLeft ? parent.width - width : 0
                        width: bar.place * parent.width
                        height: parent.height
                        radius: parent.radius
                        color: Tokens.accent
                    }
                }

                Rectangle {
                    id: knob

                    x: (root.view.goesLeft ? 1 - bar.place : bar.place) * bar.width - width / 2
                    anchors.verticalCenter: parent.verticalCenter
                    width: root.metrics.sliderKnob
                    height: width
                    radius: width / 2
                    color: Tokens.accent

                    FocusRing {
                        visible: bar.focused
                        metrics: root.metrics
                        targetRadius: knob.radius
                        surface: Tokens.bgOverlay
                    }
                }

                MultiPointTouchArea {
                    function seek(points) {
                        const at = Math.min(Math.max(0, points[0].x / width), 1);
                        root.sought = Math.round((root.view.goesLeft ? 1 - at : at) * bar.last);
                    }

                    anchors.fill: parent
                    maximumTouchPoints: 1
                    mouseEnabled: false
                    onPressed: points => seek(points)
                    onUpdated: points => seek(points)
                    onReleased: {
                        root.reader.seekTo(root.sought);
                        root.sought = -1;
                    }
                    onCanceled: root.sought = -1
                }
            }

            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: root.metrics.space3

                Repeater {
                    model: (root.view.buttons ?? []).length

                    delegate: IconPill {
                        required property int index

                        readonly property string control: root.view.buttons?.[index] ?? ""

                        metrics: root.metrics
                        icon: root.icon(control)
                        text: root.label(control)
                        focused: !root.reader.touch && root.view.control === index
                        overPages: true
                        onChosen: root.reader.choose(0, index)
                    }
                }
            }
        }
    }
}
