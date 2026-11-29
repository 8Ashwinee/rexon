// «About waywallen» in the Wallpaper Engine tab — OUR frame around the vendor
// page (`waywallen/ui/qml/page/AboutPage.qml`, not edited).
//
// The tab is the waywallen interface built into Rexon. On its own the vendor
// page says «waywallen», «hypengw», «Issues» and «Donate», and a person reads
// that as a part of Rexon and «Donate» as money for the Rexon author. The
// frame keeps everything the vendor shows and adds the context on top: the
// tab is built on waywallen by hypengw, its updates, bugs and support belong
// to its author, and Rexon bugs have their own button. The labels come from
// the core (`rexon_core::we_util`, `W.App.host*` / `W.App.rexonIssues*`), so
// they are translated by the Rexon catalogue, not by the vendored `.ts`.
//
// Opened by `PageHost.showAbout()` in the vendor `PagePopup` by URL — the same
// popup the vendor window uses, so the header, the «back» button and the size
// transition are the vendor ones.
import QtQuick
import QtQuick.Layouts
import Qcm.Material as MD
import waywallen.ui as W

MD.Page {
    id: root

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
        }
    }
}
