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
    /**
     * The distinct, lowercased, sorted host names of third-party stock firmware packages that
     * updaterd needs to download for this release. For the release offered by a check, hosts
     * needed only for files already held by the running slot are left out.
     */
    @utf8InCpp String[] stockFirmwareHosts;
}
