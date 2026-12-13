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
     * Opens the payload of the release `tag` and reports on it to `listener`. `allowedStockHosts` lists the
     * third-party stock firmware host names that the user has consented to download from; updaterd refuses
     * to contact any stock firmware host absent from this list, including on redirects. One payload is open at a time:
     * opening another closes this one. updaterd leaves the payload open until the caller closes it or reports it
     * applied, or the process that opened the payload dies. When updaterd fails to open the payload, it reports the
     * failure to `listener` through `onFailed` and returns an `IPayload` that does nothing: `close` returns at
     * once, and `applied` fails with `ILLEGAL_STATE`.
     * Fails with `ILLEGAL_ARGUMENT` when `tag` is not a release tag.
     */
    IPayload openPayload(
            @utf8InCpp String tag,
            in @utf8InCpp String[] allowedStockHosts,
            IPayloadListener listener);
    /**
     * Reports that `update_engine` applied the release `tag` outside an open payload session.
     * updaterd closes any open payload, reads only the release manifest without contacting stock
     * firmware hosts, writes the care map of the release for `update_verifier`, and deletes the
     * stored pieces. Fails with `ILLEGAL_ARGUMENT` when `tag` is not a release tag, with a
     * service-specific error with a `LocalFault` as its code on a local failure, and with
     * `ILLEGAL_STATE` when the release manifest cannot be read or is not offered.
     */
    void reportApplied(@utf8InCpp String tag);
}
