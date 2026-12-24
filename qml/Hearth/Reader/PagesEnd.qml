import QtQuick
import Hearth.Design
import Hearth.Reader

// What comes after the last page.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool shown
    required property bool covered

    readonly property var view: reader.reading
    readonly property bool hasNext: view.next !== undefined

    opacity: shown ? 1 : 0
    visible: opacity > 0
    enabled: shown

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationSlow
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Tokens.bgBase, 0.94)

        // Back to the last page.
        Tap {
            gesturePolicy: TapHandler.ReleaseWithinBounds
            onTapped: root.reader.comeBack()
        }
    }

    Column {
        anchors.centerIn: parent
        spacing: root.metrics.space5

        UiText {
            anchors.horizontalCenter: parent.horizontalCenter
            metrics: root.metrics
            textStyle: UiText.Title
            //: %1 is a book: "Volume 3".
            text: root.view.book ? qsTr("End of “%1”").arg(Words.shortly(root.view.book.name)) : ""
        }

        CoverCard {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: root.hasNext
            width: 300 * root.metrics.unit
            metrics: root.metrics
            card: root.view.next ?? ({})
            focused: false
            gesturePolicy: TapHandler.ReleaseWithinBounds
            title: Words.book(card.name)
            onChosen: root.reader.choose(0, 0)
        }

        Row {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: root.metrics.space3

            PillButton {
                visible: root.hasNext
                metrics: root.metrics
                focused: !root.covered && !root.reader.touch
                text: qsTr("Read on")

                Tap {
                    gesturePolicy: TapHandler.ReleaseWithinBounds
                    onTapped: root.reader.choose(0, 0)
                }
            }

            PillButton {
                metrics: root.metrics
                focused: !root.hasNext && !root.covered && !root.reader.touch
                text: qsTr("Close the book")

                Tap {
                    gesturePolicy: TapHandler.ReleaseWithinBounds
                    onTapped: root.reader.choose(0, 1)
                }
            }
        }
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        hints: {
            const close = {
                button: HintBar.Back,
                label: qsTr("Close the book")
            };
            const next = {
                button: HintBar.Accept,
                label: qsTr("Read on")
            };
            return root.hasNext ? [close, next] : [close];
        }
    }
}
