import QtQuick
import Hearth.Design
import Hearth.Reader

// The page that is open, and what stands over it.
Item {
    id: root

    required property Reader reader

    readonly property Metrics metrics: Metrics {
        viewHeight: root.height
        // On a screen taller than 16:9, it is the width that counts, down to
        // what is still easy to touch on a tablet that is held upright.
        uiScale: Math.max(0.5, Math.min(1, root.width / root.height * 9 / 16))
    }
    readonly property bool covered: reader.over !== Reading.NothingOver || reader.opening

    // The keys stand for the buttons of a controller.
    function button(key: int): int {
        switch (key) {
        case Qt.Key_Up:
            return Reading.Up;
        case Qt.Key_Down:
            return Reading.Down;
        case Qt.Key_Left:
            return Reading.Left;
        case Qt.Key_Right:
            return Reading.Right;
        case Qt.Key_Return:
            return Reading.Confirm;
        case Qt.Key_Escape:
            return Reading.Back;
        case Qt.Key_Tab:
            return Reading.Menu;
        case Qt.Key_Space:
            return Reading.Action;
        case Qt.Key_PageUp:
            return Reading.Previous;
        case Qt.Key_PageDown:
            return Reading.Next;
        case Qt.Key_Minus:
            return Reading.Smaller;
        case Qt.Key_Plus:
        case Qt.Key_Equal:
            return Reading.Larger;
        default:
            return -1;
        }
    }

    function resize() {
        if (width > 0 && height > 0)
            reader.resize(width, height, Screen.devicePixelRatio);
    }

    onWidthChanged: resize()
    onHeightChanged: resize()

    focus: true
    Keys.onPressed: event => {
        if (reader.typing) {
            if (!event.isAutoRepeat)
                reader.typeKey(event.key, event.text, true);
            return;
        }
        const pressed = button(event.key);
        if (pressed >= 0 && !event.isAutoRepeat)
            reader.press(pressed);
    }
    Keys.onReleased: event => {
        if (!event.isAutoRepeat)
            reader.typeKey(event.key, event.text, false);
        const released = button(event.key);
        if (released >= 0 && !event.isAutoRepeat)
            reader.release(released);
    }

    Window.onActiveChanged: {
        if (!Window.active)
            reader.letKeysGo();
    }

    Connections {
        target: root.reader

        function onConfirmed() {
            Motion.pressed();
        }

        function onNudged(direction) {
            if (root.reader.over === Reading.NothingOver && !root.reader.typing)
                push.play(direction);
        }
    }

    FrameAnimation {
        running: root.reader.ticking
        onTriggered: root.reader.tick()
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.bgBase
    }

    Item {
        anchors.fill: parent
        enabled: root.reader.over === Reading.NothingOver
        transform: Nudge {
            id: push

            metrics: root.metrics
        }

        Page {
            page: Reading.Home
            sourceComponent: HomeView {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }

        Page {
            page: Reading.Grid
            sourceComponent: GridPage {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }

        Page {
            page: Reading.Series
            sourceComponent: SeriesPage {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }

        Page {
            page: Reading.Settings
            sourceComponent: SettingsPage {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }

        Page {
            page: Reading.Asking
            sourceComponent: AskingPage {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }

        Page {
            page: Reading.Pages
            sourceComponent: PagesView {
                reader: root.reader
                metrics: root.metrics
                covered: root.covered
            }
        }
    }

    component Page: ReaderPage {
        required property int page

        anchors.fill: parent
        shown: root.reader.page === page
    }

    // A book that takes a while to open.
    Rectangle {
        anchors.fill: parent
        visible: opening.visible
        color: Tokens.scrim
    }

    Waiting {
        id: opening

        anchors.centerIn: parent
        metrics: root.metrics
        expected: root.reader.opening
    }

    component Question: QuestionDialog {
        required property int about

        reader: root.reader
        metrics: root.metrics
        shown: root.reader.over === about
    }

    Question {
        about: Reading.Quitting
        title: qsTr("Quit Hearth Reader?")
        details: qsTr("Your place in each book is kept.")
        answers: [qsTr("Cancel"), qsTr("Quit")]
    }

    Question {
        about: Reading.SigningOut
        title: qsTr("Sign out of your server?")
        details: {
            if (root.reader.settings.isToldPlaces)
                return qsTr("Your comics stay on the server, and your place in each of them too. The downloads are removed.");
            return qsTr("Your comics stay on the server. Your place in each of them and the downloads are removed.");
        }
        answers: [qsTr("Cancel"), qsTr("Sign out")]
    }

    Question {
        readonly property var book: root.reader.edition, root.reader.bookAt(root.reader.series.focus)

        about: Reading.OfBook
        stacked: true
        title: Words.shortly(book.name)
        details: ""
        answers: {
            const mark = book.finished ? qsTr("Mark as unread") : qsTr("Mark as read");
            if (root.reader.series.copies === undefined)
                return [qsTr("Close"), mark];
            switch (book.copy) {
            case undefined:
                return [qsTr("Close"), mark,
                    //: Copies a book from its server.
                    qsTr("Download")];
            case "whole":
                return [qsTr("Close"), mark, qsTr("Remove the download")];
            case "failed":
                return [qsTr("Close"), mark, qsTr("Cancel the download"),
                    //: After the download of a book failed.
                    qsTr("Try again")];
            default:
                return [qsTr("Close"), mark, qsTr("Cancel the download")];
            }
        }
    }

    component Removal: Question {
        details: qsTr("To read away from home, download again.")
        answers: [
            qsTr("Cancel"),
            //: Removes the download.
            qsTr("Remove")]
    }

    Removal {
        about: Reading.RemovingSeries
        title: qsTr("Remove the download of %n book(s)?", "", root.reader.series.whole ?? 0)
    }

    Removal {
        readonly property var book: root.reader.edition, root.reader.bookAt(root.reader.series.focus)

        about: Reading.RemovingBook
        //: %1 is a book: "Volume 3".
        title: qsTr("Remove the download of “%1”?").arg(Words.shortly(book.name))
    }

    Question {
        about: Reading.Damaged
        title: qsTr("This book is damaged")
        details: qsTr("Its pages cannot be read.")
        answers: [qsTr("Close")]
    }

    Question {
        about: Reading.Unsupported
        title: qsTr("This book cannot be opened")
        details: qsTr("Its file is protected, or of a kind that is not supported. Convert it to CBZ on a computer.")
        answers: [qsTr("Close")]
    }

    Question {
        about: Reading.Unreachable
        title: qsTr("The comic server isn't answering.")
        details: qsTr("Check that it is turned on, and on the same network.")
        answers: [qsTr("Close")]
    }

    Question {
        about: Reading.Failed
        title: qsTr("This book cannot be opened")
        details: qsTr("Try again in a moment.")
        answers: [qsTr("Close")]
    }
}
