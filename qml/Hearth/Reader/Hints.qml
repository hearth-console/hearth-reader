import QtQuick
import Hearth.Design
import Hearth.Reader

// What the buttons do, over the end of what scrolls. A finger needs none.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property var hints
    // What else there is to know about the page.
    property string note: ""

    anchors.left: parent.left
    anchors.right: parent.right
    anchors.bottom: parent.bottom
    height: 140 * metrics.unit
    visible: !reader.touch || note !== ""

    Rectangle {
        anchors.fill: parent
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.alpha(Tokens.bgBase, 0)
            }
            GradientStop {
                position: 0.5
                color: Tokens.bgBase
            }
        }
    }

    UiText {
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.marginX
        anchors.right: bar.left
        anchors.rightMargin: root.metrics.space5
        anchors.verticalCenter: bar.verticalCenter
        elide: Text.ElideRight
        metrics: root.metrics
        textStyle: UiText.Label
        text: root.note
    }

    HintBar {
        id: bar

        // A dialog has its own.
        visible: !root.reader.touch && root.reader.over === Reading.NothingOver
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.reader.buttonLabels
        confirmsRight: root.reader.confirmsRight
        hints: root.hints
    }
}
