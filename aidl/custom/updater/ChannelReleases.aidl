// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.ChannelRelease;

/** The releases in a channel for this device, as a check found them. */
parcelable ChannelReleases {
    /** The newest release in the channel, offered or not; none when the channel does not have one. */
    @nullable ChannelRelease newest;
    /** The newest release offered to this phone; none without an offered release. */
    @nullable ChannelRelease offered;
}
