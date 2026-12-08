// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.HostFailure;
import custom.updater.RateLimit;
import custom.updater.RetryLater;

/** What a host returned for a request that did not receive the requested bytes. */
union HostAnswer {
    /** The HTTP status of the answer, other than the expected status. */
    int status;
    /** The host failed without a status to report. */
    HostFailure failure;
    /** An HTTP status other than the one expected, with the wait sent by the host. */
    RetryLater retryLater;
    /** The host refused the request over its rate limit. */
    RateLimit rateLimited;
}
