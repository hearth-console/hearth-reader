import QtQuick
import Hearth.Design
import Hearth.Reader

// A book or a series by its cover, and its name under it.
Item {
    id: root

    required property Metrics metrics
    // As `book` or `series` of `src/bridge/view.rs` describes it.
    required property var card
    required property bool focused
    required property string title
    property string subtitle

    readonly property real coverHeight: Math.round(coverRatio * width)
    readonly property real coverRatio: 1.42

    property int gesturePolicy: TapHandler.DragThreshold

    signal chosen
    signal held

    implicitHeight: coverHeight + metrics.space3 + 2 * metrics.captionLine

    Tap {
        id: tap

        gesturePolicy: root.gesturePolicy
        onTapped: root.chosen()
        onLongPressed: root.held()
    }

    Item {
        id: cover

        width: root.width
        height: root.coverHeight
        opacity: tap.pressed ? 0.7 : 1
        transform: Lift {
            target: cover
            focused: root.focused
            focusScale: Tokens.tileFocusScale
        }

        Cover {
            anchors.fill: parent
            metrics: root.metrics
            address: root.card.cover ?? ""
            icon: root.card.more ? "arrow-right" : "books"
            dimmed: root.card.finished === true

            ProgressLine {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.margins: root.metrics.space3
                visible: root.card.started === true
                height: root.metrics.space2
                progress: root.card.read ?? 0
            }
        }

        Badge {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.margins: root.metrics.space3
            visible: root.card.copy !== undefined
            metrics: root.metrics
            opacity: root.card.copy === "waiting" ? 0.6 : 1
            //: How much of a book is copied to this device.
            text: root.card.copy === "part" ? qsTr("%1 %").arg(Math.floor(100 * root.card.copied)) : ""
            icon: {
                switch (root.card.copy) {
                case "part":
                    return "";
                case "failed":
                    return "warning-circle";
                default:
                    return "download-simple";
                }
            }
        }

        Badge {
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: root.metrics.space3
            visible: root.card.finished === true || (root.card.unread ?? 0) > 0
            metrics: root.metrics
            text: root.card.finished ? "" : root.card.unread ?? ""
            icon: root.card.finished ? "check" : ""
        }

        FocusRing {
            visible: root.focused
            metrics: root.metrics
            targetRadius: root.metrics.radiusMedium
        }
    }

    Column {
        anchors.top: parent.top
        anchors.topMargin: root.coverHeight + root.metrics.space3
        width: parent.width

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Caption
            color: root.focused ? Tokens.textPrimary : Tokens.textSecondary
            text: root.title
            elide: Text.ElideRight
            // Two lines for a name that is alone.
            wrapMode: root.subtitle === "" ? Text.Wrap : Text.NoWrap
            maximumLineCount: root.subtitle === "" ? 2 : 1
        }

        UiText {
            width: parent.width
            visible: root.subtitle !== ""
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textTertiary
            text: root.subtitle
            elide: Text.ElideRight
        }
    }
}
