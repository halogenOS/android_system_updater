// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.RetryLater;

/** A refusal of a host over its rate limit. */
union RateLimit {
    /** The HTTP status of the refusal, sent without a wait. */
    int status;
    /** The HTTP status of the refusal, with the wait sent by the host. */
    RetryLater retryLater;
}
