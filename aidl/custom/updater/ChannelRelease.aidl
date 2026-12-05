// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.BuildKind;
import custom.updater.Reading;

/** A release in a channel for this device. */
parcelable ChannelRelease {
    /** The tag of the release, as `openPayload` expects it. */
    @utf8InCpp String tag;
    /** The kind of build of the release, as its tag names it. */
    BuildKind kind;
    /** The time of publication in milliseconds since 1970-01-01 UTC. */
    long publishedAtMillis;
    /** The notes published with the release. */
    @utf8InCpp String notes;
    /** What updaterd read of the manifest of the release. */
    Reading reading;
}
