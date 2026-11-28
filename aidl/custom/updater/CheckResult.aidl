// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.ChannelReleases;
import custom.updater.Problem;

/** What a check of a channel found. */
union CheckResult {
    /** The releases in the channel. */
    ChannelReleases releases;
    /** Why the releases in the channel cannot be read. */
    Problem problem;
}
