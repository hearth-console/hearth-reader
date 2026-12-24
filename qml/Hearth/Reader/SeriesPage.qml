import QtQuick
import Hearth.Design
import Hearth.Reader

// A series: what it is, where to go on, and all its books.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.series
    readonly property bool focused: !covered && !reader.touch
    // The button has the focus, and not a book.
    readonly property bool atTop: view.focus < 0

    function stayAtTop() {
        if (atTop && !books.moving && !rise.running)
            books.contentY = books.originY;
    }

    onAtTopChanged: {
        if (atTop)
            rise.restart();
    }

    // It opens at its top, and does not go there.
    Component.onCompleted: rise.stop()

    CoverGrid {
        id: books

        anchors.fill: parent
        reader: root.reader
        metrics: root.metrics
        model: root.view.count
        place: Math.max(0, root.view.focus)
        highlightRangeMode: root.atTop ? GridView.NoHighlightRange : GridView.ApplyRange
        topMargin: 0
        // The grid moves when its books come, or when what tells about the
        // series grows.
        onCountChanged: Qt.callLater(root.stayAtTop)
        onOriginYChanged: Qt.callLater(root.stayAtTop)

        NumberAnimation on contentY {
            id: rise

            running: false
            to: books.originY
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }

        header: Item {
            // The grid starts after the margin.
            width: root.width - 2 * root.metrics.marginX
            height: about.y + Math.max(cover.height, about.height) + root.metrics.space6

            Cover {
                id: cover

                y: about.y
                width: 300 * root.metrics.unit
                height: 1.42 * width
                metrics: root.metrics
                address: root.view.cover ?? ""
            }

            Column {
                id: about

                anchors.left: cover.right
                anchors.leftMargin: root.metrics.space6
                anchors.right: parent.right
                y: root.metrics.contentTop
                spacing: root.metrics.space3

                UiText {
                    width: parent.width
                    metrics: root.metrics
                    textStyle: UiText.Display
                    text: root.view.title ?? ""
                    elide: Text.ElideRight
                    maximumLineCount: 2
                    wrapMode: Text.Wrap
                }

                UiText {
                    width: parent.width
                    visible: text !== ""
                    metrics: root.metrics
                    textStyle: UiText.Label
                    color: Tokens.textSecondary
                    text: [root.view.authors, root.view.genres].map(names => (names ?? []).join(", ")).filter(Boolean).join(" · ")
                    elide: Text.ElideRight
                }

                UiText {
                    width: Math.min(parent.width, 1200 * root.metrics.unit)
                    visible: text !== ""
                    metrics: root.metrics
                    textStyle: UiText.Label
                    color: Tokens.textSecondary
                    text: root.view.summary ?? ""
                    wrapMode: Text.Wrap
                    elide: Text.ElideRight
                    maximumLineCount: 4
                }

                Item {
                    width: 1
                    height: root.metrics.space2
                }

                Flow {
                    width: parent.width
                    spacing: root.metrics.space3

                    PillButton {
                        visible: root.view.next !== undefined
                        metrics: root.metrics
                        focused: root.focused && root.atTop && root.view.button === 0
                        text: {
                            const next = root.view.next;
                            if (!next)
                                return "";
                            const name = Words.shortly(next.name);
                            if (next.started)
                                //: %1 is a book that the reader has started: "Volume 3".
                                return qsTr("Resume %1").arg(name);
                            if (next.finished)
                                //: %1 is a book: "Volume 3".
                                return qsTr("Read %1 again").arg(name);
                            //: %1 is a book: "Volume 3".
                            return qsTr("Read %1").arg(name);
                        }

                        Tap {
                            onTapped: root.reader.choose(0, 0)
                        }
                    }

                    PillButton {
                        visible: root.view.copies !== undefined && root.view.count > 0
                        metrics: root.metrics
                        focused: root.focused && root.atTop && root.view.button === 1
                        text: {
                            switch (root.view.copies) {
                            case "missing":
                                //: Copies the books of a series from its server.
                                return qsTr("Download the series");
                            case "pending":
                                return qsTr("Cancel the downloads");
                            default:
                                return qsTr("Remove the downloads");
                            }
                        }

                        Tap {
                            onTapped: root.reader.choose(0, 1)
                        }
                    }
                }

                UiText {
                    visible: root.view.lacksRoom === true
                    metrics: root.metrics
                    textStyle: UiText.Label
                    text: qsTr("Not enough space")
                }

                UiText {
                    visible: root.view.trouble !== undefined
                    metrics: root.metrics
                    text: Words.trouble(root.view.trouble ?? "")
                }

                Waiting {
                    metrics: root.metrics
                    expected: root.view.waiting === true
                }
            }
        }

        delegate: Item {
            id: cell

            required property int index

            width: GridView.view.cellWidth
            height: GridView.view.cellHeight

            CoverCard {
                width: cell.GridView.view.cardWidth
                metrics: root.metrics
                card: root.reader.edition, root.reader.bookAt(cell.index)
                focused: root.focused && cell.index === root.view.focus
                title: Words.book(card.name)
                onChosen: root.reader.choose(1, cell.index)
                onHeld: root.reader.chooseLong(cell.index)
            }
        }
    }

    Header {
        reader: root.reader
        metrics: root.metrics
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        hints: {
            const hints = [
                {
                    button: HintBar.Back,
                    label: qsTr("Back")
                }
            ];
            if (!root.atTop)
                hints.push({
                    button: HintBar.Menu,
                    //: What can be done with a book.
                    label: qsTr("Options")
                });
            if (root.view.count > 0)
                hints.push({
                    button: HintBar.Accept,
                    label: root.atTop && root.view.button === 1 ? qsTr("Choose") : qsTr("Read")
                });
            return hints;
        }
    }
}
