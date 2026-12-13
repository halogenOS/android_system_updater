// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.UrlInspectResult;

/** Where updaterd reports the outcome of a remote URL inspection. */
oneway interface IUrlInspectListener {
    /** Reports the inspection `result`. */
    void onResult(in UrlInspectResult result);
    /** Reports that the inspection was cancelled before completing. */
    void onCancelled();
}
