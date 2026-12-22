import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import Kante

/** Turns the look for new releases on and off; hidden where the build or the environment rules it out. */
ColumnLayout {
    id: update

    required property var settings
    signal changed(bool on)

    visible: settings.updateOffered === true
    spacing: Kirigami.Units.smallSpacing
    Layout.fillWidth: true

    QQC2.Switch {
        text: i18n("Look for a new version once a day")
        checked: update.settings.updateCheck === true
        onToggled: update.changed(checked)
        KanteCheckSkin { control: parent; shape: KanteCheckSkin.Shape.Switch }
    }
    QQC2.Label {
        text: i18n("Reads one public file from shrippen.github.io. Nothing is sent along and nothing is installed.")
        font: Kirigami.Theme.smallFont
        color: KanteStyle.mutedTextColor
        wrapMode: Text.Wrap
        Layout.fillWidth: true
    }
}
