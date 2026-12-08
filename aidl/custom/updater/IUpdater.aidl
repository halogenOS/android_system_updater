// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.Channel;
import custom.updater.CheckResult;
import custom.updater.ICheckListener;
import custom.updater.IPayload;
import custom.updater.IPayloadListener;

/** Finds releases for this phone and sends the payloads of these releases to `update_engine`. */
interface IUpdater {
    /**
     * The newest release in `channel` for this device and the newest release offered to this phone. updaterd reports
     * each stage that the check reaches to `listener` while the check runs; a report can arrive after the result.
     * Fails with `ILLEGAL_ARGUMENT` for a channel unknown to this updaterd.
     */
    CheckResult check(Channel channel, ICheckListener listener);
    /**
     * Opens the payload of the release `tag` and reports on it to `listener`. One payload is open at a time:
     * opening another closes this one. updaterd leaves the payload open until the caller closes it or reports it
     * applied, or the process that opened the payload dies. When updaterd fails to open the payload, it reports the
     * failure to `listener` through `onFailed` and returns an `IPayload` that does nothing: `close` returns at
     * once, and `applied` fails with `ILLEGAL_STATE`.
     * Fails with `ILLEGAL_ARGUMENT` when `tag` is not a release tag.
     */
    IPayload openPayload(@utf8InCpp String tag, IPayloadListener listener);
}
