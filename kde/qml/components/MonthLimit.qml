import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import Kante

/** Most the AI may cost in a month; paid runs are refused from there on. */
ColumnLayout {
    id: limit

    required property var store
    required property var settings
    signal changed(real value)

    spacing: Kirigami.Units.gridUnit
    Layout.fillWidth: true

    RowLayout {
        Layout.fillWidth: true
        QQC2.Label {
            text: i18n("Monthly limit for AI costs (empty: none)")
            wrapMode: Text.Wrap
            Layout.fillWidth: true
        }
        QQC2.TextField {
            text: limit.settings.monthLimit ? String(limit.settings.monthLimit).replace(".", Qt.locale().decimalPoint) : ""
            placeholderText: i18n("none")
            // Empty has to count as an answer; a DoubleValidator would wait for more.
            validator: RegularExpressionValidator { regularExpression: /([0-9]+([.,][0-9]*)?)?/ }
            horizontalAlignment: Text.AlignRight
            Layout.preferredWidth: Kirigami.Units.gridUnit * 6
            onActiveFocusChanged: limit.store.typing = activeFocus
            onEditingFinished: limit.changed(Number(text.replace(",", ".")) || 0)
            KanteFieldSkin { control: parent }
        }
    }
    QQC2.Label {
        text: i18n("Counted from the prices above. Without a price a run is not counted; the limit holds for each currency.")
        font: Kirigami.Theme.smallFont
        color: KanteStyle.mutedTextColor
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
}
