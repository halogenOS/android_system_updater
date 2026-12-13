// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.Channel;
import custom.updater.CheckResult;
import custom.updater.ICheckListener;
import custom.updater.IPayload;
import custom.updater.IPayloadListener;
import custom.updater.IUrlInspectListener;
import custom.updater.IUrlInspection;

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
    /**
     * Starts inspecting the remote OTA ZIP at `url` using HTTPS byte-range requests and delivers
     * the outcome to `listener`. When `acceptedCertDer` is non-empty, that exact DER-encoded leaf
     * certificate is trusted strictly for the `(host, port)` origin of `url` for this inspection
     * only. Starting a new inspection cancels any earlier in-flight inspection. Dropping the
     * returned `IUrlInspection` handle or calling `cancel()` aborts the in-flight HTTPS request.
     */
    IUrlInspection inspectUrl(
            @utf8InCpp String url,
            in byte[] acceptedCertDer,
            IUrlInspectListener listener);
    /**
     * Opens the remote OTA ZIP at `url` and streams its `payload.bin` to `update_engine`, reporting
     * status to `listener`. When `acceptedCertDer` is non-empty, that exact DER-encoded leaf
     * certificate is trusted strictly for the `(host, port)` origin of `url` for this session only.
     * `expectedFileHash` must be the 32-byte SHA-256 of `payload.bin` returned by `inspectUrl`;
     * updaterd fails the session if the remote package changed. One payload is open at a time:
     * opening another closes this one. Fails with `ILLEGAL_ARGUMENT` when `expectedFileHash` is
     * not 32 bytes.
     */
    IPayload openUrlPayload(
            @utf8InCpp String url,
            in byte[] acceptedCertDer,
            in byte[] expectedFileHash,
            IPayloadListener listener);
}
