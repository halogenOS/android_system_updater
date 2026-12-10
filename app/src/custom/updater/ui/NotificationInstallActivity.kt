// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import custom.updater.app.updater
import custom.updater.release.ReleaseTag

class NotificationInstallActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (intent.action == ACTION_INSTALL_OFFERED) {
            val tag = intent.getStringExtra(EXTRA_RELEASE_TAG)?.let(ReleaseTag::parse)
            if (tag != null) updater.requestInstallFromNotification(tag)
        }
        startActivity(
            Intent(this, UpdaterActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        finish()
    }

    companion object {
        private const val ACTION_INSTALL_OFFERED = "custom.updater.action.INSTALL_OFFERED"
        private const val EXTRA_RELEASE_TAG = "custom.updater.extra.RELEASE_TAG"

        fun createIntent(context: Context, tag: ReleaseTag): Intent =
            Intent(context, NotificationInstallActivity::class.java)
                .setAction(ACTION_INSTALL_OFFERED)
                .putExtra(EXTRA_RELEASE_TAG, tag.text)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}
