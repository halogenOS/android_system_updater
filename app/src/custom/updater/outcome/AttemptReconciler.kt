// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.outcome

import android.util.Log
import custom.updater.check.CheckState
import custom.updater.check.UpdateChecker
import custom.updater.engine.EngineStatus
import custom.updater.engine.UpdateEngineController
import custom.updater.record.InstallAttempt
import custom.updater.record.RecordStore
import custom.updater.record.UpdaterRecord
import custom.updater.release.InstallTarget
import custom.updater.release.SystemBuild
import custom.updater.schedule.AutomaticUpdates
import custom.updater.schedule.UpdateJobs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

interface AttemptEvents {
    fun onInstalled(target: InstallTarget)

    fun onRolledBack(attempt: InstallAttempt)
}

private data class Judgment(val outcome: AttemptOutcome, val engineStatus: EngineStatus?)

class AttemptReconciler(
    private val scope: CoroutineScope,
    private val records: RecordStore,
    private val engine: UpdateEngineController,
    private val checker: UpdateChecker,
    private val jobs: UpdateJobs,
    private val automatic: AutomaticUpdates,
    private val system: SystemBuild,
    private val events: AttemptEvents,
) {
    fun start() {
        scope.launch { judgments().collect(::settle) }
    }

    suspend fun settleAfterBoot() {
        val status = engine.awaitStatus()
        settle(judge(records.record.value, checker.state.value, status))
    }

    private fun judgments(): Flow<Judgment> =
        combine(records.record, engine.state, checker.state) { record, state, check -> judge(record, check, state?.status) }
            .distinctUntilChanged()

    private fun judge(record: UpdaterRecord, check: CheckState, status: EngineStatus?): Judgment =
        Judgment(judgeAttempt(record.attempt, readRunningFacts(check, system), status), status)

    private suspend fun settle(judgment: Judgment) {
        val status = judgment.engineStatus
        if (status != null && status != EngineStatus.UPDATED_NEED_REBOOT && records.record.value.scheduledNightRestart != null) {
            automatic.cancelRestartTonight()
        }
        when (val outcome = judgment.outcome) {
            is AttemptOutcome.Installed ->
                if (changeAttempt(outcome.attempt) { null }) events.onInstalled(outcome.attempt.target)
            is AttemptOutcome.OtherBuildRuns ->
                if (changeAttempt(outcome.attempt) { null }) {
                    Log.i(TAG, "a build other than ${outcome.attempt.target.displayName} and its start build runs, the attempt is dropped")
                }
            is AttemptOutcome.RolledBack ->
                if (!outcome.attempt.rolledBackNotified && changeAttempt(outcome.attempt) { it.copy(rolledBackNotified = true) }) {
                    events.onRolledBack(outcome.attempt)
                }
            is AttemptOutcome.Undetermined ->
                if (outcome.missing == MissingFact.RUNNING_RELEASE) jobs.scheduleCheckSoon()
            AttemptOutcome.NoAttempt, is AttemptOutcome.NotApplied, is AttemptOutcome.ReadyToRestart -> Unit
        }
    }

    private suspend fun changeAttempt(expected: InstallAttempt, change: (InstallAttempt) -> InstallAttempt?): Boolean {
        var changed = false
        records.update { record ->
            if (record.attempt == expected) {
                changed = true
                record.copy(attempt = change(expected))
            } else {
                record
            }
        }
        return changed
    }

    private companion object {
        const val TAG = "AttemptReconciler"
    }
}
