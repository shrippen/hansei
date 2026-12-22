import QtQuick
import QtQuick.Layouts
import Kante

/** A newer release exists: its page, and a cross that hides the hint until the next one. */
KanteCallout {
    id: hint

    required property var store
    readonly property var release: store.home.update || null

    visible: !!release
    title: release ? i18n("Hansei %1 is out", release.version) : ""
    text: i18n("You use version %1.", store.status.version || "")
    dismissible: true
    autoHide: false // the core remembers it; the next release shows again
    onDismissed: store.call("dismissUpdate", { version: release.version }, () => store.refreshHome())
    Layout.fillWidth: true

    KanteToolButton {
        text: i18n("Open release page")
        icon.name: "internet-services"
        onClicked: Qt.openUrlExternally(hint.release.url)
    }
}
