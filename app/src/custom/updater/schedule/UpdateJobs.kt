// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log
import custom.updater.record.CheckSchedule
import custom.updater.record.MobileDataPolicy
import java.time.ZonedDateTime

private enum class UpdateJob(val id: Int, val service: Class<out JobService>) {
    CHECK(1, UpdateCheckJobService::class.java),
    NIGHT_INSTALL(2, NightInstallJobService::class.java),
    NIGHT_RESTART(3, NightRestartJobService::class.java),
    CHECK_SOON(4, ReconcileCheckJobService::class.java),
}

class UpdateJobs(private val context: Context, private val scheduler: JobScheduler) {
    fun scheduleChecks(enabled: Boolean, schedule: CheckSchedule) {
        if (!enabled) {
            scheduler.cancel(UpdateJob.CHECK.id)
            return
        }
        val interval = schedule.interval
        if (scheduler.getPendingJob(UpdateJob.CHECK.id)?.intervalMillis == interval.toMillis()) return
        val scheduled = schedule(
            UpdateJob.CHECK.builder()
                .setPeriodic(interval.toMillis())
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY),
        )
        if (!scheduled) Log.w(TAG, "the checks every $interval wait until the app starts again")
    }

    fun scheduleCheckSoon() {
        if (scheduler.getPendingJob(UpdateJob.CHECK_SOON.id) != null) return
        val scheduled = schedule(UpdateJob.CHECK_SOON.builder().setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY))
        if (!scheduled) Log.w(TAG, "the outcome of the last install waits for the next check")
    }

    fun scheduleNightInstall(policy: MobileDataPolicy): Boolean {
        val network = when (policy) {
            MobileDataPolicy.ALWAYS -> JobInfo.NETWORK_TYPE_ANY
            MobileDataPolicy.ASK, MobileDataPolicy.NEVER -> JobInfo.NETWORK_TYPE_UNMETERED
        }
        return schedule(
            UpdateJob.NIGHT_INSTALL.builder()
                .setMinimumLatency(NightSpan.INSTALL.delayFrom(ZonedDateTime.now()).toMillis())
                .setRequiresCharging(true)
                .setRequiredNetworkType(network),
        )
    }

    fun cancelNightInstall() = scheduler.cancel(UpdateJob.NIGHT_INSTALL.id)

    val nightInstallPending: Boolean
        get() = scheduler.getPendingJob(UpdateJob.NIGHT_INSTALL.id) != null

    fun scheduleNightRestart(): Boolean = schedule(
        UpdateJob.NIGHT_RESTART.builder()
            .setMinimumLatency(NightSpan.RESTART.delayFrom(ZonedDateTime.now()).toMillis())
            .setRequiresCharging(true)
            .setRequiresDeviceIdle(true),
    )

    fun cancelNightRestart() = scheduler.cancel(UpdateJob.NIGHT_RESTART.id)

    private fun UpdateJob.builder(): JobInfo.Builder =
        JobInfo.Builder(id, ComponentName(context, service)).setPersisted(true)

    private fun schedule(builder: JobInfo.Builder): Boolean {
        val job = builder.build()
        val scheduled = scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS
        if (!scheduled) Log.e(TAG, "JobScheduler refused the job ${job.id}")
        return scheduled
    }

    private companion object {
        const val TAG = "UpdateJobs"
    }
}
