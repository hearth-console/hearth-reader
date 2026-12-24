import QtQuick
import Hearth.Design

// Something short over a cover.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    // In place of the text.
    property string icon

    width: Math.max(height, label.implicitWidth + 2 * metrics.space3)
    height: 40 * metrics.unit
    radius: height / 2
    color: Qt.alpha(Tokens.bgBase, 0.85)

    UiText {
        id: label

        anchors.centerIn: parent
        metrics: root.metrics
        textStyle: UiText.Caption
    }

    Icon {
        anchors.centerIn: parent
        visible: root.icon !== ""
        name: root.icon
        size: 26 * root.metrics.unit
        color: Tokens.textPrimary
    }
}
