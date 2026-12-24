pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// Asks before something that the reader may not have meant, or says what could
// not be done.
DialogLayer {
    id: root

    required property Reader reader
    required property string title
    required property string details
    // Of its buttons, the one that changes nothing first.
    required property list<string> answers
    // One under the other, and not side by side.
    property bool stacked: false

    active: shown && !reader.touch
    buttonLabels: reader.buttonLabels
    confirmsRight: reader.confirmsRight
    hints: reader.touch ? [] : [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    UiText {
        width: parent.width
        wrapMode: Text.Wrap
        metrics: root.metrics
        textStyle: UiText.Title
        text: root.title
    }

    UiText {
        width: parent.width
        visible: text !== ""
        wrapMode: Text.Wrap
        metrics: root.metrics
        color: Tokens.textSecondary
        text: root.details
    }

    Grid {
        id: grid

        width: parent.width
        columns: root.stacked ? 1 : root.answers.length
        spacing: root.metrics.space3

        Repeater {
            model: root.answers

            delegate: PillButton {
                required property int index
                required property string modelData

                width: (grid.width - (grid.columns - 1) * grid.spacing) / grid.columns
                metrics: root.metrics
                focused: root.active && index === root.reader.overFocus
                text: modelData

                Tap {
                    onTapped: root.reader.choose(0, parent.index)
                }
            }
        }
    }

    Connections {
        target: root.reader
        enabled: root.shown

        function onNudged(direction) {
            root.nudge(direction);
        }
    }
}
