// A line of action buttons in a settings form — alone, or after the field
// or the combo boxes they act on ("Quality [720p] Mode [Video] [Apply]").
//
// WHY. The rule of the forms (04.12.2026, Wehrwolfmann: buttons "neatly side
// by side, not scattered"): an action button stands at the START of the
// line — under the text it belongs to, or right after the last control of
// its line. Before this type the "Settings" tab had three placements at
// once: an `Item { Layout.fillWidth: true }` spacer in front of a button
// pinned it to the far edge ("Apply" of the file manager, "Apply" of
// YouTube), a text stretched over the row put the button wherever the text
// ended ("Restore the MATE applications", "Update yt-dlp"), and only some
// buttons sat at the start.
//
// The line is as wide as its content and never stretches: in a column it
// sits at the start of the line (mirrored for a right-to-left language by
// the layout itself), and a spacer in front of a button has nowhere to push
// it. A line whose field must stretch ("URL [..........] [Apply]") stays an
// ordinary RowLayout: there the button already follows the field.
//
// The robot checks the rule: `do = "align"`
// (tools/robot-scenarios/settings-buttons-left.toml).

import QtQuick
import QtQuick.Layouts

RowLayout {
    spacing: 8
    // A layout inside a layout fills the width by default — exactly what
    // must not happen here.
    Layout.fillWidth: false
}
