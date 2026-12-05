// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import android.content.Context
import custom.updater.R
import custom.updater.release.BuildKind
import custom.updater.release.PublishedRelease
import custom.updater.release.ReleaseReading
import custom.updater.release.UpdateChannel
import custom.updater.release.Verdict

internal fun Context.waitingLine(channel: UpdateChannel): String = getString(
    when (channel) {
        UpdateChannel.TEST -> R.string.waiting_for_test
        UpdateChannel.RELEASE_CANDIDATE -> R.string.waiting_for_release_candidate
        UpdateChannel.RELEASE -> R.string.waiting_for_release
    },
)

internal fun Context.newestTitle(kind: BuildKind): String = getString(
    when (kind) {
        BuildKind.TEST -> R.string.newest_test
        BuildKind.RELEASE_CANDIDATE -> R.string.newest_release_candidate
        BuildKind.RELEASE -> R.string.newest_release
    },
)

internal fun Context.standingChip(release: PublishedRelease): String = getString(
    when (val reading = release.reading) {
        is ReleaseReading.Read -> when (reading.facts.verdict) {
            Verdict.NOT_NEWER -> R.string.standing_older
            Verdict.OFFERED -> error("the newest release is shown with a chip only when it is not offered")
            Verdict.OLDER_PATCH_LEVEL -> R.string.standing_older_patch
            Verdict.OLDER_PARTITION -> R.string.standing_older_part
            Verdict.OTHER_KEY -> R.string.standing_other_key
            Verdict.OLDER_FORMAT -> R.string.standing_older_format
            null -> R.string.standing_unreadable
        }
        ReleaseReading.NewerFormat -> R.string.standing_newer_format
        ReleaseReading.Invalid -> R.string.standing_unreadable
    },
)
