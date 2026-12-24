pragma Singleton

import QtQml

// The words for what `src/bridge/view.rs` names.
QtObject {
    // What a book is called in its series.
    function book(name: var): string {
        if (!name)
            return "";
        const place = numbered(name);
        if (place === "")
            return name.title;
        //: %1 is "Volume 3" or "Chapter 12", and %2 its own title.
        return name.title === "" ? place : qsTr("%1: %2").arg(place).arg(name.title);
    }

    // Where it stands in its series, for the little room under a cover.
    function shortly(name: var): string {
        return name ? numbered(name) || name.title : "";
    }

    function numbered(name: var): string {
        switch (name.kind) {
        case "volume":
            //: %1 is the number of a volume of comics.
            return qsTr("Volume %1").arg(name.number);
        case "chapter":
            //: %1 is the number of a chapter of a manga.
            return qsTr("Chapter %1").arg(name.number);
        default:
            return "";
        }
    }

    function onDrives(): string {
        //: Comics of a drive plugged into the console.
        return qsTr("On the USB drive");
    }

    function trouble(name: string): string {
        switch (name) {
        case "unreachable":
            return qsTr("Your comic server isn't answering.");
        case "refused":
            return qsTr("Your comic server asks you to sign in again.");
        case "failed":
            return qsTr("Something went wrong with your comics.");
        default:
            return "";
        }
    }
}
