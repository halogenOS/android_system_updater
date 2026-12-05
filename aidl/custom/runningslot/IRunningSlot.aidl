// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.runningslot;

/** Opens the partitions of the slot from which the phone booted, for reading. */
interface IRunningSlot {
    /**
     * The partition cannot be opened: it does not exist in the running slot, this service may not read it, or the
     * phone has no slots. The error does not tell which, so that it does not tell whether a hidden partition exists.
     */
    const int ERROR_NOT_OPENED = 1;

    /**
     * The service failed to open an existing partition that it may read, as when the slot suffix cannot be read or
     * the block device fails. The log of the service has the cause.
     */
    const int ERROR_INTERNAL = 2;

    /**
     * Opens `partition`, a partition name without slot suffix, of the running slot, read-only.
     * Throws ERROR_NOT_OPENED or ERROR_INTERNAL as a service-specific error, and EX_ILLEGAL_ARGUMENT for a name that
     * is no partition name.
     */
    ParcelFileDescriptor openPartition(@utf8InCpp String partition);
}
