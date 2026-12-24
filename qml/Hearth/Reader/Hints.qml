import QtQuick
import Hearth.Design
import Hearth.Reader

// What the buttons do, over the end of what scrolls. A finger needs none.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property var hints

    anchors.left: parent.left
    anchors.right: parent.right
    anchors.bottom: parent.bottom
    height: 140 * metrics.unit
    visible: !reader.touch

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

    HintBar {
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.reader.buttonLabels
        confirmsRight: root.reader.confirmsRight
        hints: root.hints
    }
}
