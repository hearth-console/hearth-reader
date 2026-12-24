import QtQuick
import Hearth.Design
import Hearth.Reader

// All the series of a library, or those that a search found.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.grid

    Header {
        id: header

        reader: root.reader
        metrics: root.metrics
        titleWidth: Math.min(1400 * root.metrics.unit, root.width - 400 * root.metrics.unit)
        title: {
            if (root.view.search !== undefined)
                //: The title of what a search found. %1 is what was typed.
                return qsTr("“%1”").arg(root.view.search);
            return root.view.category ?? Words.onDrives();
        }
    }

    Waiting {
        anchors.centerIn: parent
        metrics: root.metrics
        expected: root.view.waiting === true && root.view.count === 0
    }

    UiText {
        anchors.centerIn: parent
        width: Math.min(root.metrics.readingWidth, parent.width - 2 * root.metrics.marginX)
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        visible: !root.view.waiting && root.view.count === 0
        metrics: root.metrics
        color: Tokens.textSecondary
        text: {
            if (root.view.trouble !== undefined)
                return Words.trouble(root.view.trouble);
            if (root.view.search !== undefined)
                return qsTr("Nothing matches.");
            return qsTr("There is nothing to read here yet.");
        }
    }

    CoverGrid {
        anchors.fill: parent
        anchors.topMargin: root.metrics.contentTop
        reader: root.reader
        metrics: root.metrics
        model: root.view.count
        place: root.view.focus ?? 0

        delegate: Item {
            id: cell

            required property int index

            width: GridView.view.cellWidth
            height: GridView.view.cellHeight

            CoverCard {
                width: cell.GridView.view.cardWidth
                metrics: root.metrics
                card: root.reader.edition, root.reader.gridCardAt(cell.index)
                focused: !root.covered && !root.reader.touch && cell.index === root.view.focus
                title: card.title ?? ""
                onChosen: root.reader.choose(0, cell.index)
            }
        }
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        note: root.view.count > 0 ? Words.trouble(root.view.trouble ?? "") : ""
        hints: {
            const back = {
                button: HintBar.Back,
                label: qsTr("Back")
            };
            const open = {
                button: HintBar.Accept,
                label: qsTr("Open")
            };
            return root.view.count > 0 ? [back, open] : [back];
        }
    }
}
