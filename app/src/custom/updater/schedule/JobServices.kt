// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import android.app.job.JobParameters
import android.app.job.JobService
import custom.updater.app.Updater
import custom.updater.app.updater
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.launch

abstract class UpdaterJobService : JobService() {
    private val activeWork = mutableMapOf<Int, Job>()

    protected abstract suspend fun Updater.run(): Boolean

    override fun onStartJob(params: JobParameters): Boolean {
        val updater = updater
        val work = updater.scope.launch(start = CoroutineStart.LAZY) {
            try {
                val retry = updater.run()
                jobFinished(params, retry)
            } finally {
                activeWork.remove(params.jobId, coroutineContext.job)
            }
        }
        activeWork.put(params.jobId, work)?.cancel()
        work.start()
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        activeWork.remove(params.jobId)?.cancel()
        return true
    }
}

class UpdateCheckJobService : UpdaterJobService() {
    override suspend fun Updater.run(): Boolean = automatic.runScheduledCheck()
}

class ReconcileCheckJobService : UpdaterJobService() {
    override suspend fun Updater.run(): Boolean = automatic.runReconcileCheck()
}

class NightInstallJobService : UpdaterJobService() {
    override suspend fun Updater.run(): Boolean = automatic.runNightInstall()
}

class NightRestartJobService : UpdaterJobService() {
    override suspend fun Updater.run(): Boolean = automatic.runNightRestart()
}
