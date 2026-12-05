// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.notify

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import custom.updater.R
import custom.updater.install.InstallStep
import custom.updater.install.NetworkPauseReason
import custom.updater.problem.UpdateProblem
import custom.updater.record.InstallAttempt
import custom.updater.release.OfferedRelease
import custom.updater.text.formatProblem
import custom.updater.text.labelRes
import custom.updater.ui.UpdaterActivity

data class InstallProgressShown(val step: InstallStep, val percent: Int, val retrying: Boolean)

class UpdateNotifications(private val context: Context) {
    private enum class NotificationChannelKind(val id: String, val nameRes: Int, val importance: Int) {
        INSTALL_PROGRESS("install_progress", R.string.channel_install_progress, NotificationManager.IMPORTANCE_LOW),
        UPDATE_STATUS("update_status", R.string.channel_update_status, NotificationManager.IMPORTANCE_DEFAULT),
    }

    private enum class Shown(val id: Int) {
        INSTALL_PROGRESS(1),
        STATUS(2),
    }

    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        manager.createNotificationChannels(
            NotificationChannelKind.entries.map { NotificationChannel(it.id, context.getString(it.nameRes), it.importance) },
        )
    }

    val installProgressId: Int
        get() = Shown.INSTALL_PROGRESS.id

    fun buildInstallProgress(shown: InstallProgressShown?): Notification =
        builder(NotificationChannelKind.INSTALL_PROGRESS)
            .setContentTitle(context.getString(R.string.notification_installing))
            .setContentText(shown?.let(::describeProgress))
            .setProgress(PERCENT_MAX, shown?.percent ?: 0, shown == null || shown.step == InstallStep.CHECKING)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()

    fun showInstallProgress(shown: InstallProgressShown) =
        manager.notify(Shown.INSTALL_PROGRESS.id, buildInstallProgress(shown))

    fun showAvailable(release: OfferedRelease, installsTonight: Boolean) = showStatus(
        title = context.getString(R.string.state_available),
        text = context.getString(
            if (installsTonight) R.string.notification_available_tonight_text else R.string.notification_available_text,
            release.tag.text,
        ),
    )

    fun showReadyToRestart(release: OfferedRelease) = showStatus(
        title = context.getString(R.string.state_ready),
        text = context.getString(R.string.notification_ready_text, release.tag.text),
    )

    fun showInstalled(release: OfferedRelease) = showStatus(
        title = context.getString(R.string.notification_installed),
        text = context.getString(R.string.notification_installed_text, release.tag.text),
    )

    fun showRolledBack(attempt: InstallAttempt) = showStatus(
        title = context.getString(R.string.state_rolled_back),
        text = context.getString(R.string.rolled_back_line, attempt.from.name),
    )

    fun showPausedForNetwork(reason: NetworkPauseReason) = showStatus(
        title = context.getString(R.string.notification_paused),
        text = context.getString(
            when (reason) {
                NetworkPauseReason.NEEDS_UNMETERED_NETWORK -> R.string.notification_paused_wifi_text
                NetworkPauseReason.NEEDS_MOBILE_DATA_CONSENT -> R.string.notification_paused_mobile_data_text
            },
        ),
    )

    fun showStopped(problem: UpdateProblem) = showStatus(
        title = context.getString(R.string.install_stopped),
        text = context.formatProblem(problem),
    )

    fun clearStatus() = manager.cancel(Shown.STATUS.id)

    private fun showStatus(title: String, text: String) {
        manager.notify(
            Shown.STATUS.id,
            builder(NotificationChannelKind.UPDATE_STATUS)
                .setContentTitle(title)
                .setContentText(text)
                .setStyle(Notification.BigTextStyle().bigText(text))
                .setOnlyAlertOnce(true)
                .setAutoCancel(true)
                .build(),
        )
    }

    private fun describeProgress(shown: InstallProgressShown): String? = when {
        shown.retrying -> context.getString(R.string.retrying)
        shown.step == InstallStep.CHECKING -> null
        else -> context.getString(shown.step.labelRes(finished = false))
    }

    private fun builder(channel: NotificationChannelKind): Notification.Builder =
        Notification.Builder(context, channel.id)
            .setSmallIcon(R.drawable.ic_system_update)
            .setContentIntent(
                PendingIntent.getActivity(
                    context,
                    0,
                    Intent(context, UpdaterActivity::class.java),
                    PendingIntent.FLAG_IMMUTABLE,
                ),
            )

    private companion object {
        const val PERCENT_MAX = 100
    }
}
