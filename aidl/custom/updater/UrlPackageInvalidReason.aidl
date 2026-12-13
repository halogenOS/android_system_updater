// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Why a remote OTA package URL cannot be used. */
@Backing(type="byte")
enum UrlPackageInvalidReason {
    /** The URL is malformed or does not use HTTPS. */
    INVALID_URL,
    /** The server does not support HTTP byte-range requests. */
    RANGE_NOT_SUPPORTED,
    /** The file is not a valid ZIP archive or its metadata cannot be parsed. */
    INVALID_ARCHIVE,
    /** The ZIP archive does not contain `payload.bin`. */
    MISSING_PAYLOAD,
    /** `payload.bin` inside the ZIP is compressed and cannot be streamed directly. */
    PAYLOAD_COMPRESSED,
    /** The ZIP archive does not contain `payload_properties.txt`. */
    MISSING_PROPERTIES,
    /** The ZIP archive does not contain `META-INF/com/android/metadata`. */
    MISSING_METADATA,
    /** `META-INF/com/android/metadata` is missing required device or build fields. */
    INCOMPLETE_METADATA,
    /** The package is not an A/B OTA update. */
    NOT_AB_PACKAGE,
    /** The package is for a different device than the running build. */
    DEVICE_DIFFERS,
    /** The remote file changed while it was being inspected. */
    PACKAGE_CHANGED,
}
