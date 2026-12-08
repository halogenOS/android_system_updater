// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.daemon

import custom.updater.release.ReleaseTag

/** The stage that a running check has reached, in the order a check reaches them. */
sealed interface CheckStage {
    data object Connecting : CheckStage

    data class ListingReleases private constructor(val host: String, val page: Int) : CheckStage {
        init {
            require(isListing(host, page)) { "page $page of $host is no page of a release list" }
        }

        companion object {
            /** The stage, or null when [host] is blank or [page] does not count from 1. */
            fun of(host: String, page: Int): ListingReleases? =
                if (isListing(host, page)) ListingReleases(host, page) else null

            private fun isListing(host: String, page: Int): Boolean = host.isNotBlank() && page >= 1
        }
    }

    data class ReadingRelease(val tag: ReleaseTag) : CheckStage

    data class IndexingRunningSlot private constructor(val indexed: Int, val total: Int) : CheckStage {
        init {
            require(isProgress(indexed, total)) { "$indexed of $total partitions is no progress" }
        }

        companion object {
            /** The stage, or null when [indexed] lies outside 0 to [total]. */
            fun of(indexed: Int, total: Int): IndexingRunningSlot? =
                if (isProgress(indexed, total)) IndexingRunningSlot(indexed, total) else null

            private fun isProgress(indexed: Int, total: Int): Boolean = indexed in 0..total
        }
    }
}
