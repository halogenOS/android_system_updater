// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.HostAnswer;

/** A host that did not send the expected bytes, with the answer returned by the host. */
parcelable HostProblem {
    /**
     * The requested address, with its scheme, host, port and path only. updaterd leaves out the user information, query
     * and fragment because they can contain a secret.
     */
    @utf8InCpp String address;
    /** What the host returned. */
    HostAnswer answer;
}
