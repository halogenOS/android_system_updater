// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.PayloadLocation;
import custom.updater.Problem;

/** Where updaterd reports what happens to an open payload. */
oneway interface IPayloadListener {
    /** The payload is ready at `location`. */
    void onReady(in PayloadLocation location);
    /** A file of the payload failed to arrive `failedTries` times and updaterd fetches it again. */
    void onRetrying(in Problem problem, long failedTries);
    /**
     * updaterd downloaded `downloadedBytes` of the `totalDownloadBytes` bytes that the session downloads, each byte
     * counted once. Reports come after `onReady`, a few times a second at most; the first report and the one of the
     * whole download come at once.
     */
    void onProgress(long downloadedBytes, long totalDownloadBytes);
    /** updaterd cannot send the payload. Requests for the payload fail after this call. */
    void onFailed(in Problem problem);
}
