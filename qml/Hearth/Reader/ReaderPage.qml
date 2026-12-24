import QtQuick
import Hearth.Design

// A page, there as long as it is seen. It fades in, and out faster, as a still
// picture: what it was bound to is already about the next one.
Loader {
    id: root

    required property bool shown

    active: shown || opacity > 0
    opacity: shown ? 1 : 0
    visible: opacity > 0
    layer.enabled: opacity < 1 || !shown
    layer.live: shown

    Behavior on opacity {
        NumberAnimation {
            duration: root.shown ? Tokens.durationSlow : Tokens.durationFast
            easing.type: root.shown ? Tokens.easingMove : Tokens.easingExit
        }
    }
}
