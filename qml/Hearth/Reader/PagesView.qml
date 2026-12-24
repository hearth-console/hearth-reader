pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// The pages of a book, and what the reader can call over them.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.reading

    Loader {
        anchors.fill: parent
        sourceComponent: {
            if (root.view.display === undefined)
                return null;
            return root.view.display === "strip" ? strip : spreads;
        }
    }

    Component {
        id: spreads

        SpreadPages {
            reader: root.reader
            metrics: root.metrics
        }
    }

    Component {
        id: strip

        StripPages {
            reader: root.reader
            metrics: root.metrics
        }
    }

    PagesControls {
        anchors.fill: parent
        reader: root.reader
        metrics: root.metrics
        shown: root.view.controls === true
    }

    PagesEnd {
        anchors.fill: parent
        reader: root.reader
        metrics: root.metrics
        shown: root.view.ended === true
        covered: root.covered
    }
}
