import QtQuick
import Hearth.Design

// How much of a book is read, from 0 to 1.
Rectangle {
    id: root

    required property real progress

    radius: height / 2
    color: Tokens.strokeStrong

    Rectangle {
        width: Math.max(height, parent.width * root.progress)
        height: parent.height
        radius: root.radius
        color: Tokens.accent
    }
}
