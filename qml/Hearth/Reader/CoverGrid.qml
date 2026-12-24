import QtQuick
import Hearth.Design
import Hearth.Reader

// Covers in lines, from one margin to the other.
GridView {
    id: root

    required property Reader reader
    required property Metrics metrics
    // The one that has the focus.
    required property int place

    readonly property int columns: metrics.libraryColumns(width)
    readonly property real cardWidth: metrics.libraryTileWidth(width)

    leftMargin: metrics.marginX
    // Else a rounding could leave the last column out.
    rightMargin: 0
    topMargin: metrics.space4
    bottomMargin: metrics.space7 + metrics.space6
    cellWidth: cardWidth + metrics.libraryGap
    cellHeight: Math.round(1.42 * cardWidth) + metrics.space3 + 2 * metrics.captionLine + metrics.space5
    clip: true
    currentIndex: place
    // A new model sends the grid back to its start.
    onModelChanged: currentIndex = Qt.binding(() => root.place)
    highlightRangeMode: GridView.ApplyRange
    preferredHighlightBegin: metrics.space4
    preferredHighlightEnd: height - metrics.space7 - metrics.space6
    highlightMoveDuration: Tokens.durationSlow
    boundsBehavior: Flickable.StopAtBounds

    onColumnsChanged: reader.setColumns(columns)
    Component.onCompleted: reader.setColumns(columns)
}
