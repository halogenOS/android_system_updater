// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Where updaterd reports each stage that a check reaches, while the check runs. */
oneway interface ICheckListener {
    /** updaterd reads page `page`, from 1, of the list of published releases from `host`. */
    void onListingReleases(@utf8InCpp String host, int page);
    /** updaterd reads the manifest of the release `tag`. */
    void onReadingRelease(@utf8InCpp String tag);
    /**
     * updaterd reads and hashes the partitions of the running slot for the pieces of the offered release that they
     * hold: `indexedPartitions` of `totalPartitions` are done.
     */
    void onIndexingRunningSlot(int indexedPartitions, int totalPartitions);
}
