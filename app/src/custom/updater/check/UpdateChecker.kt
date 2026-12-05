// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.check

import android.util.Log
import custom.updater.daemon.CheckOutcome
import custom.updater.daemon.UpdaterDaemon
import custom.updater.problem.UpdateProblem
import custom.updater.problem.technicalSummary
import custom.updater.record.RecordStore
import custom.updater.release.ChannelReport
import custom.updater.release.UpdateChannel
import java.time.Instant
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

data class CheckFailure(val channel: UpdateChannel, val problem: UpdateProblem)

data class CheckState(
    val report: ChannelReport? = null,
    val failure: CheckFailure? = null,
    val running: Boolean = false,
)

class UpdateChecker(private val records: RecordStore, private val daemon: UpdaterDaemon) {
    private val checkLock = Mutex()
    private val mutableState = MutableStateFlow(CheckState())

    val state: StateFlow<CheckState> = mutableState.asStateFlow()

    suspend fun check(): CheckState = checkLock.withLock {
        mutableState.update { it.copy(running = true) }
        try {
            checkChosenChannel()
        } finally {
            mutableState.update { it.copy(running = false) }
        }
        mutableState.value
    }

    private suspend fun checkChosenChannel() {
        val record = records.record.value
        when (val outcome = daemon.check(record.channel)) {
            is CheckOutcome.Found -> {
                val inferred = outcome.report.runningTag?.kind?.narrowestChannel
                var adopted = false
                records.update {
                    adopted = it.chosenChannel == null && inferred != null
                    it.copy(lastCheckedAt = Instant.now(), chosenChannel = it.chosenChannel ?: inferred)
                }
                mutableState.update { it.copy(report = outcome.report, failure = null) }
                if (adopted && inferred != outcome.report.channel) checkChosenChannel()
            }
            is CheckOutcome.Failed -> {
                Log.e(TAG, "the check of ${record.channel} failed: ${outcome.problem.technicalSummary}")
                mutableState.update { it.copy(failure = CheckFailure(record.channel, outcome.problem)) }
            }
        }
    }

    private companion object {
        const val TAG = "UpdateChecker"
    }
}
