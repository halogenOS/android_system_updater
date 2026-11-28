// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.InvalidRelease;
import custom.updater.ReleaseFacts;

/** What updaterd made of the manifest of a release. */
union Reading {
    /** The manifest was read. */
    ReleaseFacts read;
    /** The manifest is in this format, newer than this updaterd reads. */
    long newerFormat;
    /** The release cannot be used as it is published. */
    InvalidRelease invalid;
}
