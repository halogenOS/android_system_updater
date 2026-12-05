// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

enum class UpdateChannel(val offeredKinds: Set<BuildKind>) {
    TEST(setOf(BuildKind.TEST, BuildKind.RELEASE_CANDIDATE, BuildKind.RELEASE)),
    RELEASE_CANDIDATE(setOf(BuildKind.RELEASE_CANDIDATE, BuildKind.RELEASE)),
    RELEASE(setOf(BuildKind.RELEASE)),
}
