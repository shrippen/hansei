import QtQuick
import org.kde.kirigami as Kirigami
import Kante

/**
 * Errors, e.g. a batch that was not saved. They stay until they are closed; a lost
 * connection has its own message.
 */
Kirigami.InlineMessage {
    id: message
    required property var source   // the Store
    property bool here: true       // false: another place shows it

    type: Kirigami.MessageType.Error
    text: source.failures.join("\n")
    visible: here && source.failures.length > 0 && Hansei.problem === ""
    // Not showCloseButton: it writes `visible` and would hide every later error.
    actions: Kirigami.Action {
        text: i18n("Close")
        icon.name: "dialog-close"
        onTriggered: message.source.failures = []
    }
    KanteMessageSkin { message: parent }
}
