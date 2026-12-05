// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.boot

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import custom.updater.app.updater
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

class BootCompletedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val updater = context.updater
        val result = goAsync()
        updater.scope.launch {
            try {
                if (withTimeoutOrNull(SETTLE_LIMIT) { updater.reconciler.settleAfterBoot() } == null) {
                    Log.w(TAG, "update_engine did not report in time, the outcome settles once it does")
                }
            } finally {
                result.finish()
            }
        }
    }

    private companion object {
        const val TAG = "BootCompletedReceiver"

        /**
         * Product choice: below the 10 s of a foreground broadcast (ActivityManagerService BROADCAST_FG_TIMEOUT, read
         * 2026-12-05), so the receiver never runs into the timeout of any broadcast queue.
         */
        val SETTLE_LIMIT = 8.seconds
    }
}
