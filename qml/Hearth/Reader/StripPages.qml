pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// The pages one under the other, without a gap.
ListView {
    id: root

    required property Reader reader
    required property Metrics metrics

    readonly property var view: reader.reading
    // As wide as a book that is held, unless it is enlarged.
    readonly property int stripWidth: Math.round(Math.min(width, 0.9 * height * (view.zoom ?? 1)))
    // In screens by second, while a direction is held.
    readonly property real speed: 1.2
    readonly property real end: originY + contentHeight - height

    // The page at the middle, and which share of it is above.
    property int middle: -1
    property real share: 0
    // The pages are where the reader left them: before, nothing is to be kept.
    property bool settled: false

    function place(page: int) {
        settled = false;
        if (width <= 0 || height <= 0)
            return;
        leap.stop();
        forceLayout();
        positionViewAtIndex(page, ListView.Beginning);
        settled = true;
        follow();
    }

    // Tells which page is seen.
    function follow() {
        if (!settled)
            return;
        const line = contentY + height / 2;
        const page = atYEnd ? count - 1 : indexAt(width / 2, line);
        const item = itemAtIndex(page);
        if (!item)
            return;
        middle = page;
        share = (line - item.y) / item.height;
        if (page !== view.first)
            reader.see(page);
    }

    // Keeps the same line at the middle when the strip has another width.
    function restore() {
        if (!settled || middle < 0)
            return;
        settled = false;
        const kept = share;
        forceLayout();
        positionViewAtIndex(middle, ListView.Beginning);
        const item = itemAtIndex(middle);
        if (item)
            contentY = Math.max(originY, item.y + kept * item.height - height / 2);
        settled = true;
        follow();
    }

    function move(way: real) {
        contentY = Math.min(Math.max(originY, contentY + way), Math.max(originY, end));
    }

    model: view.pages ?? 0
    // Nothing is over the pages: a finger there is meant for them.
    interactive: !view.controls && !view.ended
    cacheBuffer: 2 * height
    boundsBehavior: Flickable.DragOverBounds
    onContentYChanged: follow()
    onStripWidthChanged: Qt.callLater(restore)
    onWidthChanged: {
        if (!settled)
            place(view.first ?? 0);
    }
    onHeightChanged: {
        if (!settled)
            place(view.first ?? 0);
    }
    Component.onCompleted: place(view.first ?? 0)
    onDraggingChanged: {
        // Pulled further than its end.
        if (!dragging && verticalOvershoot > 0.08 * height)
            reader.end();
    }

    delegate: Item {
        id: page

        required property int index

        readonly property var about: {
            root.view;
            return root.reader.stripPageAt(index);
        }
        readonly property int wide: Math.ceil(root.stripWidth * Screen.devicePixelRatio)
        // The size of the picture once it is made to fit. No texture holds a whole
        // strip: it comes by pieces, once its size is known.
        readonly property int pictureHeight: about.wide > 0 ? Math.round(Math.min(about.wide, wide) * about.ratio) : 0
        readonly property int pieceHeight: 2048

        width: root.width
        height: Math.round(root.stripWidth * about.ratio)

        Repeater {
            model: Math.max(1, Math.ceil(page.pictureHeight / page.pieceHeight))

            delegate: PagePicture {
                required property int index

                readonly property real above: page.y + y - root.contentY
                readonly property real part: page.pictureHeight > 0 ? page.pieceHeight / page.pictureHeight * page.height : page.height

                x: Math.round((root.width - width) / 2)
                y: Math.round(index * part)
                width: root.stripWidth
                height: Math.round(Math.min((index + 1) * part, page.height)) - y
                metrics: root.metrics
                near: above < 2 * root.height && above + height > -root.height
                picture: page.about.picture ?? ""
                wide: page.wide
                rows: page.pictureHeight > 0 ? `/${index * page.pieceHeight}/${page.pieceHeight}` : ""
            }
        }
    }

    Connections {
        target: root.reader

        function onPlaced(page) {
            root.place(page);
        }

        function onLeapt(down) {
            if (down && root.atYEnd) {
                root.reader.end();
                return;
            }
            const start = leap.running ? leap.to : root.contentY;
            leap.stop();
            const way = (down ? 0.8 : -0.8) * root.height;
            leap.to = Math.min(Math.max(root.originY, start + way), Math.max(root.originY, root.end));
            leap.start();
        }
    }

    NumberAnimation {
        id: leap

        target: root
        property: "contentY"
        duration: Tokens.durationSlow
        easing.type: Tokens.easingMove
    }

    FrameAnimation {
        readonly property int heading: root.view.heading ?? 0

        running: heading !== 0
        onRunningChanged: {
            if (running && heading > 0 && root.atYEnd)
                root.reader.end();
        }
        onTriggered: root.move(heading * root.speed * root.height * frameTime)
    }

    Tap {
        onTapped: root.reader.toggleControls()
    }

    PinchHandler {
        target: null
        acceptedDevices: PointerDevice.TouchScreen
        enabled: root.interactive
        onScaleChanged: delta => root.reader.zoomAt(root.view.zoom * delta, centroid.position.x, centroid.position.y)
    }
}
