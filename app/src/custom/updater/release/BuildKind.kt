// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

enum class BuildKind {
    TEST,
    RELEASE_CANDIDATE,
    RELEASE;

    val narrowestChannel: UpdateChannel
        get() = UpdateChannel.entries.filter { this in it.offeredKinds }.minBy { it.offeredKinds.size }
}
