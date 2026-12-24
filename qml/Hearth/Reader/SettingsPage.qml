pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Reader

Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.settings

    Header {
        reader: root.reader
        metrics: root.metrics
        title: qsTr("Settings")
    }

    Column {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: Math.min(1290 * root.metrics.unit, root.width - 2 * x)
        spacing: root.metrics.space3

        Setting {
            place: 0
            label: qsTr("Comic server")
            details: {
                if (root.view.server === undefined)
                    return qsTr("Komga, Kavita or OPDS, on a computer of your home or elsewhere.");
                if (root.view.name === undefined)
                    //: %1 is the address of a server.
                    return qsTr("Linked to %1.").arg(root.view.address);
                //: %1 is an account, and %2 the address of a server.
                return qsTr("Signed in as %1, at %2.").arg(root.view.name).arg(root.view.address);
            }

            UiText {
                anchors.right: parent?.right
                anchors.rightMargin: root.metrics.rowPadding
                anchors.verticalCenter: parent?.verticalCenter
                metrics: root.metrics
                color: Tokens.textSecondary
                //: No server is linked yet.
                text: root.view.server ?? qsTr("Link")
            }
        }

        Setting {
            place: 1
            label: qsTr("Two pages side by side")
            details: qsTr("When the screen is wide enough. Each series can be read otherwise: open the options while you read.")

            Toggle {
                anchors.right: parent?.right
                anchors.rightMargin: root.metrics.rowPadding
                anchors.verticalCenter: parent?.verticalCenter
                metrics: root.metrics
                on: root.view.pairs === true
            }
        }
    }

    component Setting: Column {
        id: setting

        required property int place
        required property string label
        required property string details
        default property alias end: line.data

        width: parent.width
        spacing: root.metrics.space2

        RowFrame {
            id: line

            width: parent.width
            metrics: root.metrics
            focused: !root.covered && !root.reader.touch && root.view.focus === setting.place

            Tap {
                onTapped: root.reader.choose(setting.place, 0)
            }

            UiText {
                x: root.metrics.rowPadding
                anchors.verticalCenter: parent.verticalCenter
                metrics: root.metrics
                text: setting.label
            }
        }

        UiText {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            bottomPadding: root.metrics.space4
            wrapMode: Text.Wrap
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            text: setting.details
        }
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        hints: [
            {
                button: HintBar.Back,
                label: qsTr("Back")
            },
            {
                button: HintBar.Accept,
                label: root.view.focus === 1 ? qsTr("Change") : root.view.server === undefined ? qsTr("Link") : qsTr("Sign out")
            }
        ]
    }
}
