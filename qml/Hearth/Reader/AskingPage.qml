import QtQuick
import Hearth.Design
import Hearth.Reader

// Asks for a line of text: the field, and the keyboard under it.
Item {
    id: root

    required property Reader reader
    required property Metrics metrics
    required property bool covered

    readonly property var view: reader.asking
    readonly property TextEntryView entry: reader.textEntry
    readonly property bool variantsOpen: entry.variants.length > 0
    readonly property bool waiting: view.waiting === true

    function title(): string {
        switch (view.question) {
        case "address":
            return qsTr("What is the address of your server?");
        case "name":
            return qsTr("What is the name of your account?");
        case "password":
            return qsTr("What is the password?");
        case "search":
            return qsTr("Search for a series");
        default:
            return "";
        }
    }

    function help(): string {
        switch (view.question) {
        case "address":
            return qsTr("Komga, Kavita or an OPDS catalogue, such as 192.168.1.5 or comics.example.org");
        case "name":
            if (view.byMail)
                //: %1 is the kind of the server: "Komga".
                return qsTr("On %1, it is an email address.").arg(view.server);
            //: %1 is the kind of the server: "Kavita".
            return qsTr("The one you use on %1.").arg(view.server ?? "");
        default:
            return "";
        }
    }

    function trouble(): string {
        switch (view.trouble) {
        case "unreachable":
            return qsTr("Nothing answers at this address.");
        case "untrusted":
            return qsTr("The certificate of this server cannot be trusted.");
        case "no-server":
            return qsTr("There is no comic server at this address.");
        case "too-old":
            return qsTr("This server is too old. Its owner can update it.");
        case "refused":
            return qsTr("The name or the password is wrong.");
        case "failed":
            return qsTr("Something went wrong on the server. Try again.");
        default:
            return "";
        }
    }

    UiText {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: field.top
        anchors.bottomMargin: root.metrics.space5
        metrics: root.metrics
        textStyle: UiText.Title
        text: root.title()
    }

    EntryField {
        id: field

        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.round(keyboard.y / 2 - height / 2)
        width: Math.round(Math.min(root.metrics.textFieldWidth, keyboard.width - 2 * (cancel.width + root.metrics.space4)))
        metrics: root.metrics
        entry: root.entry
        title: root.title()
        onCaretRequested: position => root.reader.placeCaret(position)
    }

    Row {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: field.bottom
        anchors.topMargin: root.metrics.space3
        spacing: root.metrics.iconGap

        Spinner {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.waiting
            metrics: root.metrics
        }

        UiText {
            metrics: root.metrics
            textStyle: UiText.Label
            color: root.trouble() !== "" && !root.waiting ? Tokens.textPrimary : Tokens.textSecondary
            text: root.waiting ? qsTr("Connecting…") : root.trouble() || root.help()
        }
    }

    PillButton {
        id: cancel

        visible: root.reader.touch
        anchors.left: keyboard.left
        anchors.leftMargin: keyboard.inset
        anchors.verticalCenter: field.verticalCenter
        metrics: root.metrics
        text: qsTr("Cancel")

        Tap {
            onTapped: root.reader.cancelTyping()
        }
    }

    Keyboard {
        id: keyboard

        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.round(root.metrics.contentBottom) - height
        width: Math.round(Math.min(root.metrics.keyboardMaxWidth, root.width - 2 * root.metrics.marginX))
        height: Math.round(Math.min(root.metrics.keyboardMaxHeight, root.metrics.contentBottom - root.metrics.contentTop - root.metrics.textFieldZone))
        opacity: root.waiting ? 0.4 : 1
        metrics: root.metrics
        entry: root.entry
        active: !root.covered && !root.waiting
        buttonLabels: root.reader.buttonLabels
        word: KeyWords.word
        spokenName: KeyWords.spokenName
        onTouched: (finger, phase, x, y) => root.reader.touchKeyboard(finger, phase, x, y)

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationBase
            }
        }
    }

    Hints {
        reader: root.reader
        metrics: root.metrics
        hints: [
            {
                button: HintBar.Back,
                label: root.variantsOpen ? qsTr("Back") : qsTr("Cancel")
            }
        ]
    }

    Connections {
        target: root.reader

        function onNudged(direction) {
            if (direction === Controller.InPlace)
                field.nudge();
            else
                keyboard.nudge(direction);
        }
    }
}
