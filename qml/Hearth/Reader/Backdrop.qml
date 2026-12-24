pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Effects
import Hearth.Design

// A cover behind the home screen: its colours over the whole of it, and its top on
// the right, dark where text is written.
Item {
    id: root

    required property Metrics metrics
    // Of the picture, without its width; empty for none.
    required property string address
    // Where the dark is whole.
    required property real darkFrom

    // So few pixels are a blur by themselves, which costs nothing to draw.
    readonly property int blurWidth: 24

    component Picture: Image {
        required property int pictureWidth

        source: root.address !== "" && pictureWidth > 0 ? `image://reader/${root.address}${pictureWidth}` : ""
        fillMode: Image.PreserveAspectCrop
        verticalAlignment: Image.AlignTop
        retainWhileLoading: true
        visible: root.address !== ""
    }

    Picture {
        width: parent.width
        height: root.darkFrom
        pictureWidth: root.blurWidth
        opacity: 0.45
    }

    Item {
        id: art

        anchors.right: parent.right
        width: Math.min(parent.width, 900 * root.metrics.unit)
        height: root.darkFrom
        layer.enabled: true
        layer.effect: MultiEffect {
            maskEnabled: true
            maskSource: fade
            maskThresholdMin: 0.5
            maskSpreadAtMin: 1
        }

        Picture {
            anchors.fill: parent
            pictureWidth: Math.ceil(width * Screen.devicePixelRatio)
            opacity: 0.75
        }
    }

    Rectangle {
        id: fade

        anchors.fill: art
        visible: false
        layer.enabled: true
        gradient: Gradient {
            orientation: Gradient.Horizontal

            GradientStop {
                position: 0
                color: "transparent"
            }
            GradientStop {
                position: 0.7
                color: "black"
            }
        }
    }

    Rectangle {
        width: parent.width
        height: root.darkFrom
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.alpha(Tokens.bgBase, 0.35)
            }
            GradientStop {
                position: 0.4
                color: Qt.alpha(Tokens.bgBase, 0.15)
            }
            GradientStop {
                position: 1
                color: Tokens.bgBase
            }
        }
    }
}
