import QtQuick
import org.kde.kirigami as Kirigami
import Kante

/**
 * The last error, e.g. a batch that was not saved. It stays until it is closed; a lost
 * connection has its own message.
 */
Kirigami.InlineMessage {
    id: message
    required property var source   // the Store
    property bool here: true       // false: another place shows it

    type: Kirigami.MessageType.Error
    text: source.failure
    visible: here && source.failure !== "" && Hansei.problem === ""
    // Not showCloseButton: it writes `visible` and would hide every later error.
    actions: Kirigami.Action {
        text: i18n("Close")
        icon.name: "dialog-close"
        onTriggered: message.source.failure = ""
    }
    KanteMessageSkin { message: parent }
}
