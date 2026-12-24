import QtQuick
import Hearth.Design

// A spinner, for what takes a while: what comes at once needs none.
Spinner {
    id: root

    required property bool expected

    visible: false
    onExpectedChanged: visible = false

    Timer {
        interval: 1000
        running: root.expected
        onTriggered: root.visible = true
    }
}
