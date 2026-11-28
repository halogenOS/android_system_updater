// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** The payload of a release, sent to `update_engine` until it is closed or applied. */
interface IPayload {
    /**
     * Stops sending the payload. Requests for the payload fail after this call. updaterd does not delete the stored
     * pieces of the payload, so the next `openPayload` for the release continues from them.
     */
    void close();
    /**
     * Reports that `update_engine` applied the payload and waits for the reboot (`UPDATED_NEED_REBOOT`), to be
     * called before that reboot. updaterd stops sending the payload, writes the care map of the release for
     * `update_verifier` and deletes the stored pieces of the payload. Fails with a service-specific error with a
     * `LocalFault` as its code when the care map cannot be written, and with `ILLEGAL_STATE` when updaterd never
     * sent the payload or ended it before. updaterd closes the payload in every case.
     */
    void applied();
}
