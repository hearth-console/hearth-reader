import QtQuick
import Hearth.Design
import Hearth.Reader

// The title of a page, and the way back for a finger.
Row {
    id: root

    required property Reader reader
    required property Metrics metrics
    property alias title: title.text
    property alias titleWidth: title.width
    property bool overPages: false

    x: metrics.marginX
    y: metrics.marginTop
    height: 72 * metrics.unit
    spacing: metrics.space4

    IconPill {
        visible: root.reader.touch
        metrics: root.metrics
        icon: "caret-left"
        focused: false
        overPages: root.overPages
        onChosen: root.reader.goBack()
    }

    UiText {
        id: title

        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        textStyle: UiText.Title
        elide: Text.ElideRight
    }
}
