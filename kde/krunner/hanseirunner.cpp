#include "hanseirunner.h"

#include <KLocalizedString>
#include <KNotification>

#include <QDir>
#include <QProcess>
#include <QRegularExpression>
#include <QStandardPaths>

using namespace Qt::StringLiterals;

namespace
{
constexpr auto trigger = "hansei:"_L1;
constexpr int minTask = 3; // shorter is still being typed

// binary finds the program hansei: $HANSEI_BIN, on PATH or in ~/.local/bin, which a session's
// PATH may lack.
QString binary()
{
    const QString env = qEnvironmentVariable("HANSEI_BIN");
    if (!env.isEmpty()) {
        return env;
    }
    const QString found = QStandardPaths::findExecutable(u"hansei"_s);
    return found.isEmpty() ? QStandardPaths::findExecutable(u"hansei"_s, {QDir::homePath() + u"/.local/bin"_s}) : found;
}

void notify(const QString &title, const QString &text)
{
    auto *n = new KNotification(u"krunnerTask"_s);
    n->setComponentName(u"hansei"_s);
    n->setTitle(title);
    n->setText(text.toHtmlEscaped());
    n->setIconName(u"io.github.shrippen.hansei"_s);
    n->sendEvent();
}
}

HanseiRunner::HanseiRunner(QObject *parent, const KPluginMetaData &data)
    : KRunner::AbstractRunner(parent, data)
{
    addSyntax(trigger + u" :q:"_s, i18n("Starts an AI task for your notes; you review every change"));
    // Not setTriggerWords: that one would miss "Hansei:".
    setMatchRegex(QRegularExpression(u"^\\s*"_s + trigger, QRegularExpression::CaseInsensitiveOption));
}

void HanseiRunner::match(KRunner::RunnerContext &context)
{
    const QString query = context.query().trimmed();
    if (!query.startsWith(trigger, Qt::CaseInsensitive)) {
        return;
    }
    const QString task = query.mid(trigger.size()).trimmed();
    if (task.size() < minTask) {
        return;
    }

    KRunner::QueryMatch match(this);
    match.setId(u"hansei-task"_s);
    match.setData(task);
    match.setText(i18n("Hansei: %1", task));
    match.setSubtext(i18n("Start an AI task"));
    match.setIconName(u"io.github.shrippen.hansei"_s);
    match.setCategoryRelevance(KRunner::QueryMatch::CategoryRelevance::Highest);
    match.setRelevance(1);
    context.addMatch(match);
}

void HanseiRunner::run(const KRunner::RunnerContext &, const KRunner::QueryMatch &match)
{
    const QString task = match.data().toString();
    const QString program = binary();
    if (program.isEmpty()) {
        notify(i18n("Task not started"), i18n("The program “hansei” was not found."));
        return;
    }

    // Without a parent: the answer has to be read even if KRunner drops the plugin meanwhile.
    auto *process = new QProcess;
    QObject::connect(process, &QProcess::finished, process, [process, task](int code, QProcess::ExitStatus status) {
        if (code == 0 && status == QProcess::NormalExit) {
            notify(i18n("Task started"), task);
        } else {
            notify(i18n("Task not started"), QString::fromUtf8(process->readAllStandardError()).trimmed());
        }
        process->deleteLater();
    });
    QObject::connect(process, &QProcess::errorOccurred, process, [process](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            notify(i18n("Task not started"), process->errorString());
            process->deleteLater();
        }
    });
    process->start(program, {u"auftrag"_s, u"--detach"_s, u"--"_s, task});
}

K_PLUGIN_CLASS_WITH_JSON(HanseiRunner, "hanseirunner.json")

#include "hanseirunner.moc"
