// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.Verdict;

/** What updaterd read in the manifest of a release. */
parcelable ReleaseFacts {
    /** The security patch level of the release, YYYY-MM-DD, as Android writes it. */
    @utf8InCpp String securityPatchLevel;
    /** The bytes of all files of the payload, each file counted once. */
    long fullSize;
    /**
     * The bytes to download when the phone has not stored any of the payload, each file counted once. For the release
     * offered by a check, the files that the running slot holds are left out; for every other release it equals
     * `fullSize`.
     */
    long downloadSize;
    /** Whether this phone may update to the release. */
    Verdict verdict;
}
