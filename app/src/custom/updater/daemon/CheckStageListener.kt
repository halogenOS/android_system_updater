// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.daemon

import android.util.Log
import custom.updater.ICheckListener

/** Turns the stages that updaterd reports on binder threads into check stages, dropping reports that make no sense. */
internal class CheckStageListener(private val deliver: (CheckStage) -> Unit) : ICheckListener.Stub() {
    override fun onListingReleases(host: String, page: Int) {
        val stage = CheckStage.ListingReleases.of(host, page)
        if (stage != null) {
            deliver(stage)
        } else {
            Log.w(TAG, "updaterd reported page $page of the releases of the host \"$host\", which names no page")
        }
    }

    override fun onReadingRelease(tag: String) {
        parseTag(tag)?.let { deliver(CheckStage.ReadingRelease(it)) }
    }

    override fun onIndexingRunningSlot(indexedPartitions: Int, totalPartitions: Int) {
        val stage = CheckStage.IndexingRunningSlot.of(indexed = indexedPartitions, total = totalPartitions)
        if (stage != null) {
            deliver(stage)
        } else {
            Log.w(TAG, "updaterd reported $indexedPartitions of $totalPartitions partitions as read")
        }
    }

    private companion object {
        const val TAG = "CheckStageListener"
    }
}
