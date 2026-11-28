// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Whether this phone may update to a readable release. */
@Backing(type="byte")
enum Verdict {
    /** This phone may update to the release. */
    OFFERED,
    /** The release was built at or before the running build. */
    NOT_NEWER,
    /** The release has an older security patch level than the running build. */
    OLDER_PATCH_LEVEL,
    /** An image of the release is older than the image running in the same partition. */
    OLDER_PARTITION,
    /** The running build does not have a certificate for the key that signs the payload. */
    OTHER_KEY,
    /** The release does not list a streamable payload. */
    OLDER_FORMAT,
}
