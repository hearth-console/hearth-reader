import QtQuick
import QtQuick.Effects
import Hearth.Design
import Hearth.Reader

// A cover, with round corners.
Item {
    id: root

    required property Metrics metrics
    // Of its picture, without the width; empty for none.
    required property string address
    // Of ReaderIcons, where there is no picture.
    property string icon: "books"
    property bool dimmed: false

    default property alias overlay: content.data

    Item {
        id: content

        anchors.fill: parent
        layer.enabled: true
        layer.effect: MultiEffect {
            maskEnabled: true
            maskSource: corners
            maskThresholdMin: 0.5
            maskSpreadAtMin: 1
        }

        Rectangle {
            anchors.fill: parent
            color: Tokens.bgElevated
        }

        Image {
            id: picture

            anchors.fill: parent
            source: root.address !== "" && width > 0 ? `image://reader/${root.address}${Math.ceil(width * Screen.devicePixelRatio)}` : ""
            fillMode: Image.PreserveAspectCrop
            // The first piece of a strip starts at its top.
            verticalAlignment: Image.AlignTop
            opacity: status !== Image.Ready ? 0 : root.dimmed ? 0.45 : 1

            Behavior on opacity {
                NumberAnimation {
                    duration: Tokens.durationBase
                }
            }
        }

        PathShape {
            anchors.centerIn: parent
            visible: root.address === "" || picture.status === Image.Error
            path: ReaderIcons.path(root.icon)
            drawingSize: Icons.viewBoxSize
            size: root.metrics.emptyStateIcon
            color: Tokens.textSecondary
        }
    }

    Rectangle {
        id: corners

        anchors.fill: parent
        visible: false
        layer.enabled: true
        radius: root.metrics.radiusMedium
    }
}
