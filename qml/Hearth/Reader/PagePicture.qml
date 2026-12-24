import QtQuick
import Hearth.Design
import Hearth.Reader

// The picture of a page. While a finer one comes, the one before stays.
Item {
    id: root

    required property Metrics metrics
    // Its address, without the width; empty for none.
    required property string picture
    // How wide it is on the screen, in pixels of the screen.
    required property int wide
    // Some of its rows, as `src/gallery.rs` reads them.
    property string rows
    // Whether it is about to be seen: the others take no memory.
    property bool near: true

    property string shownPicture

    function load() {
        if (picture !== shownPicture) {
            // Nor the page that was here before.
            image.source = "";
            shownPicture = picture;
        }
        if (!near)
            image.source = "";
        else if (picture !== "" && wide > 0)
            image.source = `image://reader/${picture}${wide}${rows}`;
    }

    onPictureChanged: load()
    onWideChanged: load()
    onRowsChanged: load()
    onNearChanged: load()
    Component.onCompleted: load()

    Image {
        id: image

        anchors.fill: parent
        retainWhileLoading: true
        cache: false
    }

    Waiting {
        anchors.centerIn: parent
        metrics: root.metrics
        expected: image.status === Image.Loading && image.implicitWidth === 0
    }

    Icon {
        anchors.centerIn: parent
        visible: image.status === Image.Error
        name: "warning-circle"
        size: root.metrics.emptyStateIcon
        color: Tokens.textTertiary
    }
}
