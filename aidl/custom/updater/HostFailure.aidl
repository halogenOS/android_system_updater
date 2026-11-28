// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** How a host failed without a status to report. */
@Backing(type="byte")
enum HostFailure {
    /** The connection to the host failed, or broke before the response ended. */
    NO_CONNECTION,
    /** updaterd rejected the response, as for a certificate of the host that it does not trust. */
    CLIENT_REFUSED,
    /** The host sent fewer bytes than the file contains. */
    ENDED_EARLY,
    /** The host sent other bytes than the release lists. */
    OTHER_BYTES,
    /** The host sent a range that does not start where the request expected, or ends after it. */
    OTHER_RANGE,
    /** The host sent a document that does not parse. */
    UNREADABLE,
}
