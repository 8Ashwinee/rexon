// «About waywallen» in the Wallpaper Engine tab — OUR frame around the vendor
// page (`waywallen/ui/qml/page/AboutPage.qml`, not edited).
//
// The tab is the waywallen interface built into Rexon. On its own the vendor
// page says «waywallen», «hypengw», «Issues» and «Donate», and a person reads
// that as a part of Rexon and «Donate» as money for the Rexon author. The
// frame adds the context on top: the tab is built on waywallen by hypengw,
// improvements and support for the author go to the project page (one link,
// through the shared ↗ question of `RexonLinkText`), and bugs go to Rexon —
// the built-in engine is part of the product (Wehrwolfmann, 29.11.2026): we fix
// them or hand the fix to the author. The vendor page keeps its logo, name,
// version, author and description; its link row (GitHub, Issues, Donate,
// Changelog) is hidden by the frame — see `hideVendorLinkRow`. The labels come
// from the core (`rexon_core::we_util`, `W.App.host*` / `W.App.rexonIssues*`),
// so they are translated by the Rexon catalogue, not by the vendored `.ts`.
//
// Opened by `PageHost.showAbout()` in the vendor `PagePopup` by URL — the same
// popup the vendor window uses, so the header, the «back» button and the size
// transition are the vendor ones.
import QtQuick
import QtQuick.Layouts
import Qcm.Material as MD
import waywallen.ui as W
import org.rexon.gui 1.0

MD.Page {
    id: root

    // REXON: hide the vendor link row without editing the vendor page. The
    // row is the only `Flow` of `AboutPage.qml` (`actionFlow`, inside a
    // wrapper `Item` of the content column, after an `MD.Divider`); ids of
    // another document are not reachable, so the frame finds it by type in
    // the built tree and hides the wrapper and that divider. An imperative
    // `visible = false` is safe there: neither item binds `visible`. The
    // shape is guarded by `we_util_parity.rs`
    // (`vendor_link_row_is_hidden_by_the_frame`).
    function hideVendorLinkRow(item) {
        const kids = item ? item.children : [];
        for (let i = 0; i < kids.length; ++i) {
            const kid = kids[i];
            if (kid instanceof Flow) {
                const wrapper = kid.parent;
                const column = wrapper ? wrapper.parent : null;
                if (!column)
                    return false;
                wrapper.visible = false;
                const siblings = column.children;
                for (let j = 1; j < siblings.length; ++j) {
                    if (siblings[j] === wrapper && siblings[j - 1] instanceof MD.Divider)
                        siblings[j - 1].visible = false;
                }
                return true;
            }
            if (root.hideVendorLinkRow(kid))
                return true;
        }
        return false;
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 24
            Layout.rightMargin: 24
            Layout.topMargin: 8
            spacing: 8

            MD.Text {
                id: m_note
                Layout.fillWidth: true
                // The wrapped line must not widen the popup beyond the vendor page.
                Layout.maximumWidth: Math.max(320, m_about.implicitWidth - 48)
                Layout.alignment: Qt.AlignHCenter
                visible: text.length > 0
                text: W.App.hostAboutNote
                typescale: MD.Token.typescale.body_medium
                color: MD.Token.color.on_surface_variant
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
            }

            // The one link to the author's project (markup from the core,
            // `we_util::host_project_note`); ↗ and the question before the
            // browser come from the shared component.
            RexonLinkText {
                id: m_project
                Layout.fillWidth: true
                Layout.maximumWidth: Math.max(320, m_about.implicitWidth - 48)
                Layout.alignment: Qt.AlignHCenter
                visible: html.length > 0
                html: W.App.hostProjectNote
                // The same type face and size as the note above.
                font: m_note.font
                color: MD.Token.color.on_surface_variant
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
            }

            // No tracker set — no button (`we_util::rexon_issues_url`).
            MD.Button {
                Layout.alignment: Qt.AlignHCenter
                visible: W.App.rexonIssuesUrl.length > 0
                text: W.App.rexonIssuesLabel
                mdState.type: MD.Enum.BtFilledTonal
                onClicked: W.App.openExternalLink(W.App.rexonIssuesUrl)
            }

            MD.Divider {
                Layout.fillWidth: true
                Layout.topMargin: 4
            }
        }

        W.AboutPage {
            id: m_about
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: implicitHeight
            // The frame draws the header and the background; the inner page
            // only its content.
            showHeader: false
            showBackground: false
            Component.onCompleted: {
                if (!root.hideVendorLinkRow(m_about))
                    console.warn("AboutWaywallenPage: vendor link row not found, left as is");
            }
        }
    }
}
