pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

// One page or two side by side, and those before and after beside them, for the
// finger that pulls them.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics

    readonly property var view: reader.reading
    // Where the next pages are: on the right, or on the left.
    readonly property int side: view.goesLeft ? -1 : 1
    // Turning a page pulled this far goes on by itself, as a share of the screen.
    readonly property real enough: 0.12

    // Nothing is over the pages: a finger there is meant for them.
    readonly property bool free: !view.controls && !view.ended

    property int spread: -1
    // The spread that is seen, or how far it is on the way to another.
    property real position: 0
    property real zoom: 1
    property real cornerX: 0
    property real cornerY: 0
    // The zoom that the pictures are made for.
    property real settledZoom: 1

    function follow() {
        const turned = view.spread !== spread;
        const near = Math.abs(view.spread - position) <= 1;
        spread = view.spread;
        slide.stop();
        if (turned && near && view.zoom === 1 && zoom === 1 && !Motion.reduced) {
            slide.to = spread;
            slide.start();
        } else {
            position = spread;
        }
        glide.stop();
        if (turned || reader.touch || Motion.reduced) {
            zoom = view.zoom;
            cornerX = view.x;
            cornerY = view.y;
        } else {
            glide.start();
        }
        if (settledZoom !== view.zoom)
            settle.restart();
    }

    clip: true
    onViewChanged: {
        if (view.display !== undefined)
            follow();
    }
    Component.onCompleted: {
        position = view.spread;
        settledZoom = view.zoom;
        follow();
    }

    NumberAnimation {
        id: slide

        target: root
        property: "position"
        duration: Tokens.durationSlow
        easing.type: Tokens.easingEnter
    }

    ParallelAnimation {
        id: glide

        component Glide: NumberAnimation {
            target: root
            duration: Tokens.durationBase
            easing.type: Tokens.easingEnter
        }

        Glide {
            property: "zoom"
            to: root.view.zoom ?? 1
        }

        Glide {
            property: "cornerX"
            to: root.view.x ?? 0
        }

        Glide {
            property: "cornerY"
            to: root.view.y ?? 0
        }
    }

    Timer {
        id: settle

        interval: Tokens.durationSlow
        onTriggered: root.settledZoom = root.view.zoom ?? 1
    }

    Repeater {
        model: 3

        delegate: Item {
            id: slot

            required property int index

            // Each place keeps its spread as long as it is beside the one that is seen.
            readonly property int spread: root.spread - 1 + (index - root.spread % 3 + 4) % 3
            readonly property bool seen: spread === root.spread
            readonly property var pages: {
                root.view;
                return spread >= 0 && spread < root.view.spreads ? root.reader.spreadAt(spread).pages : [];
            }

            x: Math.round((spread - root.position) * root.side * width)
            width: root.width
            height: root.height
            visible: Math.abs(spread - root.position) < 1

            Repeater {
                model: 2

                delegate: PagePicture {
                    required property int index

                    readonly property var page: slot.pages[index] ?? null
                    readonly property real farX: page ? (page.x + page.width) * root.zoom - root.cornerX : 0
                    readonly property real farY: page ? (page.y + page.height) * root.zoom - root.cornerY : 0

                    visible: page !== null
                    // Two pages side by side share an edge.
                    x: page ? Math.round(page.x * root.zoom - root.cornerX) : 0
                    y: page ? Math.round(page.y * root.zoom - root.cornerY) : 0
                    width: Math.round(farX) - x
                    height: Math.round(farY) - y
                    metrics: root.metrics
                    picture: page?.picture ?? ""
                    wide: page ? Math.round(page.width * root.settledZoom * Screen.devicePixelRatio) : 0
                }
            }
        }
    }

    Tap {
        onTapped: point => {
            const x = point.position.x / root.width;
            if (root.view.controls || x > 0.3 && x < 0.7)
                root.reader.toggleControls();
            else
                root.reader.goAside(x > 0.5);
        }
    }

    DragHandler {
        id: drag

        // How far the finger went over a large page already.
        property vector2d followed

        target: null
        acceptedDevices: PointerDevice.TouchScreen | PointerDevice.Stylus
        enabled: root.free
        onActiveChanged: {
            // Unlike the active one, this translation is still there at the end.
            const pulled = Qt.vector2d(persistentTranslation.x, persistentTranslation.y);
            persistentTranslation = Qt.vector2d(0, 0);
            followed = Qt.vector2d(0, 0);
            if (active || root.view.zoom > 1)
                return;
            // The way of the finger, in pages.
            const way = -pulled.x * root.side / root.width;
            if (Math.abs(way) > root.enough && Math.abs(pulled.x) > Math.abs(pulled.y))
                root.reader.turnPage(way > 0);
            slide.to = root.spread;
            slide.restart();
        }
        onPersistentTranslationChanged: {
            if (!active)
                return;
            const now = persistentTranslation;
            if (root.view.zoom > 1) {
                root.reader.drag(followed.x - now.x, followed.y - now.y);
            } else {
                slide.stop();
                const way = -now.x * root.side / root.width;
                // Harder where there is no page.
                root.position = root.spread + (root.spread + way >= 0 ? way : way / 4);
            }
            followed = now;
        }
    }

    PinchHandler {
        target: null
        acceptedDevices: PointerDevice.TouchScreen
        enabled: root.free
        onScaleChanged: delta => root.reader.zoomAt(root.view.zoom * delta, centroid.position.x, centroid.position.y)
        onTranslationChanged: delta => root.reader.drag(-delta.x, -delta.y)
    }
}
