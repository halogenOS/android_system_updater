// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

import java.time.Instant

data class RunningBuild(
    val name: String,
    val builtAt: Instant,
    val slotSuffix: String? = null,
)

data class SystemBuild(
    val displayName: String,
    val builtAt: Instant,
    val device: String,
    val fingerprint: String,
    val isUserBuild: Boolean,
    val slotSuffix: String?,
    val supportsInAppUpdates: Boolean,
) {
    fun named(runningTag: ReleaseTag?): RunningBuild = RunningBuild(
        name = runningTag?.text ?: displayName,
        builtAt = builtAt,
        slotSuffix = slotSuffix,
    )
}
