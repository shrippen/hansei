#pragma once

#include <KRunner/AbstractRunner>

/**
 * Starts an AI task from KRunner: "hansei: Replace old host names".
 *
 *   KRunner ── Enter ──▶ hansei auftrag --detach -- TEXT ──▶ hansei daemon
 *
 * The command starts the daemon if none runs, under systemd in a unit of its own, and ends at
 * once: the task goes on without KRunner.
 */
class HanseiRunner : public KRunner::AbstractRunner
{
    Q_OBJECT

public:
    HanseiRunner(QObject *parent, const KPluginMetaData &data);

    void match(KRunner::RunnerContext &context) override;
    void run(const KRunner::RunnerContext &context, const KRunner::QueryMatch &match) override;
};
