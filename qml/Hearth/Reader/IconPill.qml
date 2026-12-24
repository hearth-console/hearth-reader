import QtQuick
import Hearth.Design
import Hearth.Reader

// A button with an icon, and its name if there is room for it.
Rectangle {
    id: root

    required property Metrics metrics
    // Of ReaderIcons, or else of Icons; empty for a name alone.
    required property string icon
    property alias text: label.text
    required property bool focused
    // Over the pages, a finger does nothing more than this.
    property bool overPages: false

    signal chosen

    implicitWidth: label.text === "" ? height : row.implicitWidth + 2 * metrics.rowPadding
    implicitHeight: 72 * metrics.unit
    radius: height / 2
    color: focused ? Tokens.focusFill : tap.pressed ? Tokens.strokeStrong : Tokens.stroke
    transform: Lift {
        target: root
        focused: root.focused
    }

    Tap {
        id: tap

        gesturePolicy: root.overPages ? TapHandler.ReleaseWithinBounds : TapHandler.DragThreshold
        onTapped: root.chosen()
    }

    Row {
        id: row

        anchors.centerIn: parent
        spacing: root.metrics.space3

        PathShape {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.icon !== ""
            path: ReaderIcons.path(root.icon) || Icons.path(root.icon)
            drawingSize: Icons.viewBoxSize
            size: root.metrics.chevronSize
            color: root.focused ? Tokens.textOnFocus : Tokens.textPrimary
        }

        UiText {
            id: label

            anchors.verticalCenter: parent.verticalCenter
            visible: text !== ""
            metrics: root.metrics
            textStyle: UiText.Label
            color: root.focused ? Tokens.textOnFocus : Tokens.textPrimary
        }
    }
}
