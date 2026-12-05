// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** The kind of build of a release, written at the end of its tag. */
@Backing(type="byte")
enum BuildKind {
    /** A build for testing. */
    TEST,
    /** A build that becomes a release when its testing finds nothing that stops it. */
    RELEASE_CANDIDATE,
    /** A release. */
    RELEASE,
}
