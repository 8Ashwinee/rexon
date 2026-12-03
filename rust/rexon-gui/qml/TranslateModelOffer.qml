// The offer under an untranslated description or comment: «Translate from
// Portuguese? This needs a Mozilla translation model (MPL-2.0), 23 MB» with
// «Download», then the progress and «Cancel», or the reason and «Try again».
// The «without asking» check box sits right under it.
//
// Markup only: whether to offer, the words, the download and the memory of
// failures belong to the core (`translator_models`) through
// `TranslateModelActions` (rust/rexon-gui/src/translate_models_actions.rs).
// After the download the tab translates the text again by itself — the line
// just goes away.

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import org.rexon.gui 1.0

Rectangle {
    id: offerLine

    /// The open card: the offer belongs to it.
    property string itemId: ""
    /// Which text this line stands under: `description` or `comments`.
    property string place: "description"
    property var pal: ({})
    property var tone: null

    readonly property var t: JSON.parse(actions.texts())
    property var st: ({})

    function reload() {
        offerLine.st = JSON.parse(actions.offer(offerLine.itemId));
    }

    onItemIdChanged: reload()
    Component.onCompleted: reload()

    TranslateModelActions {
        id: actions
        objectName: "translateModelOffer"
        onOfferChanged: offerLine.reload()
    }

    visible: offerLine.st.pair !== undefined && offerLine.st.place === offerLine.place
    implicitHeight: visible ? body.implicitHeight + 16 : 0
    radius: 6
    color: offerLine.pal.bg_card !== undefined ? offerLine.pal.bg_card : "transparent"
    border.width: 1
    border.color: offerLine.pal.border !== undefined ? offerLine.pal.border : "#555555"

    ColumnLayout {
        id: body
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: 10
        y: 8
        spacing: 6

        RowLayout {
            Layout.fillWidth: true
            spacing: 10

            RexonText {
                objectName: "translateOfferText"
                Layout.fillWidth: true
                text: offerLine.st.phase === "busy"
                      ? (offerLine.t.progress || "").replace("%1", offerLine.st.percent)
                      : offerLine.st.phase === "failed" ? (offerLine.st.error || "")
                                                       : (offerLine.st.text || "")
                color: offerLine.pal.text_secondary
                wrapMode: Text.WordWrap
            }

            RexonButton {
                objectName: "translateOfferButton"
                pal: offerLine.pal
                tone: offerLine.tone
                text: offerLine.st.phase === "busy" ? (offerLine.t.cancel || "")
                      : offerLine.st.phase === "failed" ? (offerLine.t.retry || "")
                                                       : (offerLine.t.download || "")
                onClicked: {
                    if (offerLine.st.phase === "busy")
                        actions.cancel();
                    else
                        actions.download(offerLine.st.pair);
                }
            }
        }

        ProgressBar {
            Layout.fillWidth: true
            visible: offerLine.st.phase === "busy"
            from: 0
            to: 100
            value: offerLine.st.percent || 0
        }

        RexonCheckBox {
            id: autoBox
            objectName: "translateOfferAuto"
            pal: offerLine.pal
            text: offerLine.t.auto || ""
            checked: actions.autoEnabled()
            onToggled: {
                actions.setAuto(autoBox.checked);
                autoBox.checked = Qt.binding(function () { return actions.autoEnabled(); });
            }
        }
    }
}
