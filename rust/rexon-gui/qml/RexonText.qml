// Text for Rexon QML tabs with alignment that is also correct for
// right-to-left languages.
//
// Why a type of our own: a `Text` without explicit alignment takes it from
// the string ITSELF, not from the window layout. With an Arabic interface,
// a string without Arabic letters ("Rexon", "KDE Plasma", a number) aligns
// left in a plain `Text`, while its Arabic neighbour aligns right, and the
// column comes out ragged. Mirroring (`LayoutMirroring`, enabled on the
// window root) flips only EXPLICITLY set alignment: an explicit `AlignLeft`
// becomes `AlignRight` for any string in a right-to-left language and stays
// left in a left-to-right one. Verified by running with `-reverse` on
// offscreen, 06.11.2026: `effectiveHorizontalAlignment` of a `Text` with
// Latin text is left, of this type it is right; `AlignHCenter` and other
// explicit values work as in `Text`.
//
// Without a set width, single-line text takes exactly its own line, and
// alignment has no effect — its space is given by anchors and layouts,
// which mirror themselves.
//
// Where the layout is physical (window buttons, screen layout), mirroring
// is switched off with a local `LayoutMirroring.enabled: false` — then
// `AlignLeft` here stays left too.

import QtQuick
import QtQuick.Layouts

Text {
    horizontalAlignment: Text.AlignLeft
    // Reading width (29.11.2026): a wrapped, left-aligned paragraph stretched
    // by a layout stops at 800 pixels — about 100 characters of the UI font,
    // the upper end of a comfortable line; on a 1920 screen explanations ran
    // 220 characters per line. Single-line (elided) labels and centred text
    // keep the full width: capping a centred line would shift it off centre.
    // A caller's own `Layout.maximumWidth` wins.
    Layout.maximumWidth: Layout.fillWidth && wrapMode !== Text.NoWrap
                         && horizontalAlignment === Text.AlignLeft
                         ? 800 : Number.POSITIVE_INFINITY
    // A plain `Text` is not published to assistive technology at all: a
    // screen reader (and the accessibility robot, `rexon-a11y-robot`) did not
    // see card titles, status lines or hints. Published as static text with
    // the shown words as the name (markup removed).
    Accessible.role: Accessible.StaticText
    Accessible.name: text.indexOf("<") >= 0 ? text.replace(/<[^>]*>/g, "") : text
}
