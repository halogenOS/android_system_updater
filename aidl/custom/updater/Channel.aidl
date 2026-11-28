// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/**
 * The channels of builds offered to a phone. Each channel offers one kind of build and every kind closer to a
 * release.
 */
@Backing(type="byte")
enum Channel {
    /** Test builds, release candidates and releases. */
    TEST,
    /** Release candidates and releases. */
    RELEASE_CANDIDATE,
    /** Releases only. */
    RELEASE,
}
