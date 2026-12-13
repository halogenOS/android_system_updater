// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** An in-flight remote URL inspection that can be cancelled. */
interface IUrlInspection {
    /** Cancels the inspection and stops any in-flight HTTPS request. */
    void cancel();
}
