// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** A host sent a wait before the next request. */
parcelable RetryLater {
    /** The HTTP status of the answer. */
    int status;
    /** The seconds to wait, rounded up. */
    long retryAfterSeconds;
}
