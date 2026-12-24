pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// The search, the categories, the settings and the way out.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool focused

    readonly property var view: reader.home

    height: 72 * metrics.unit

    component Entry: IconPill {
        required property int place

        metrics: root.metrics
        focused: root.focused && root.view.top === place
        onChosen: root.reader.choose(0, place)
    }

    Entry {
        id: search

        x: root.metrics.marginX
        place: 0
        icon: "magnifying-glass"
    }

    ListView {
        anchors.left: search.right
        anchors.right: last.left
        anchors.leftMargin: root.metrics.space3
        anchors.rightMargin: root.metrics.space3
        height: parent.height
        orientation: ListView.Horizontal
        spacing: root.metrics.space3
        // All but the search before them, and the two buttons after.
        model: root.view.tops - 3
        currentIndex: Math.min(root.view.top - 1, count - 1)
        // A new model sends the list back to its start.
        onModelChanged: currentIndex = Qt.binding(() => Math.min(root.view.top - 1, count - 1))
        highlightRangeMode: ListView.ApplyRange
        preferredHighlightBegin: 0
        preferredHighlightEnd: width
        highlightMoveDuration: Tokens.durationSlow
        highlightMoveVelocity: -1
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentWidth > width
        clip: interactive

        delegate: Entry {
            required property int index

            readonly property var category: root.view, root.reader.homeTopAt(place)

            place: index + 1
            icon: ""
            //: All the comics of a drive that is plugged in.
            text: category.name ?? qsTr("USB drive")
        }
    }

    Row {
        id: last

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        spacing: root.metrics.space3

        Entry {
            place: root.view.tops - 2
            icon: "gear-six"
        }

        Entry {
            place: root.view.tops - 1
            icon: "sign-out"
            text: qsTr("Quit")
        }
    }
}
