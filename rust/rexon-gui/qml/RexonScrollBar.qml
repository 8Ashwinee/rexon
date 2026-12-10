// Scroll bar for Rexon QML tabs in the application's standard skin.
// The reason for a separate type is the same as for RexonButton: the Basic
// style draws a thin grey handle that shows only while scrolling, and on a
// dark skin it is next to invisible (the install log window, 29.11.2026).
// The rule is the one of the widget skin (`ui_base::scrollbar_qss`): the
// handle is visible at rest, brighter on hover and press, its colour base is
// the skin's `scrollbar` (white on dark skins, black on light ones).
//
// Every scroll bar of our QML is this one: `ScrollBar.vertical: RexonScrollBar {}`
// (a guard test in lib.rs refuses a bare `ScrollBar {}` and a ScrollView without it).

import QtQuick
import QtQuick.Controls

ScrollBar {
    id: control

    /// Skin palette; without it the dark skin's white is used.
    property var pal: null

    readonly property string base: control.pal && control.pal.scrollbar
                                   ? String(control.pal.scrollbar) : "255,255,255"
    readonly property bool needed: control.size < 1.0 && control.policy !== ScrollBar.AlwaysOff

    function tone(alpha) {
        const p = control.base.split(",");
        return Qt.rgba(Number(p[0]) / 255, Number(p[1]) / 255, Number(p[2]) / 255, alpha);
    }

    minimumSize: 0.06
    padding: 2
    // Shown whenever the content does not fit, not only while it moves: the
    // Basic style's own states fade the handle out at rest, so they go.
    visible: control.needed
    states: []
    transitions: []

    contentItem: Rectangle {
        implicitWidth: 8
        implicitHeight: 8
        radius: 4
        color: control.pressed ? control.tone(0.9)
             : control.hovered ? control.tone(0.75)
             : control.tone(0.55)
    }

    background: Rectangle {
        implicitWidth: 12
        implicitHeight: 12
        radius: 6
        color: control.tone(0.10)
    }
}
