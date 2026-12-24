pragma Singleton

import QtQml
import Hearth.Design

// What the keys of the on-screen keyboard are called, but for the characters.
QtObject {
    // What a key reads; empty for one that shows an icon.
    function word(kind: int, symbols: bool): string {
        switch (kind) {
        case TextEntryView.PageKey:
            //: On the key of the on-screen keyboard that shows the letters again.
            return symbols ? qsTr("abc") : "#+=";
        case TextEntryView.SpaceKey:
            //: On the space bar of the on-screen keyboard.
            return qsTr("Space");
        case TextEntryView.DoneKey:
            //: On the key of the on-screen keyboard that accepts the text.
            return qsTr("Done");
        default:
            return "";
        }
    }

    function spokenName(kind: int, label: string, shift: int, symbols: bool, revealed: bool): string {
        switch (kind) {
        case TextEntryView.ArrangementKey:
            //: The spoken name of the key that changes where the letters of the on-screen keyboard stand. %1 is where they stand: "AZERTY".
            return qsTr("Keyboard layout: %1").arg(label);
        case TextEntryView.BackspaceKey:
            //: The spoken name of the key that erases the character before.
            return qsTr("Backspace");
        case TextEntryView.ShiftKey:
            if (shift === TextEntryView.ShiftLock)
                //: The spoken name of the Shift key while all letters are capitals.
                return qsTr("Shift, locked");
            if (shift === TextEntryView.ShiftOnce)
                //: The spoken name of the Shift key while the next letter is a capital.
                return qsTr("Shift, on");
            return qsTr("Shift");
        case TextEntryView.PageKey:
            //: The spoken names of the key that changes the page of the keyboard.
            return symbols ? qsTr("Letters") : qsTr("Symbols");
        case TextEntryView.LeftKey:
            //: The spoken name of the key that moves the caret in the text.
            return qsTr("Caret left");
        case TextEntryView.RightKey:
            //: The spoken name of the key that moves the caret in the text.
            return qsTr("Caret right");
        case TextEntryView.RevealKey:
            return revealed ? qsTr("Hide password") : qsTr("Show password");
        default:
            return word(kind, symbols);
        }
    }
}
