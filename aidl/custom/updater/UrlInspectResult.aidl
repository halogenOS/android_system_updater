// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.Problem;
import custom.updater.RemotePackageFacts;
import custom.updater.UntrustedCertificate;
import custom.updater.UrlPackageInvalidReason;

/** What inspecting a remote OTA ZIP URL found. */
union UrlInspectResult {
    /** The remote package is a valid A/B OTA ZIP for this device. */
    RemotePackageFacts facts;
    /** The server presented a certificate that the platform does not trust. */
    UntrustedCertificate untrustedCertificate;
    /** The URL or remote package is invalid or incompatible. */
    UrlPackageInvalidReason invalid;
    /** A network, HTTP, or local fault kept updaterd from inspecting the URL. */
    Problem problem;
}
