// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Why a published release cannot be used as it is published. */
@Backing(type="byte")
enum InvalidRelease {
    /** The manifest of the release cannot be read, or an address in it is not a URL. */
    UNREADABLE,
    /** The release is published for another device than its manifest lists. */
    DEVICE_DIFFERS,
    /** The security patch level of the release cannot be read. */
    PATCH_LEVEL_UNREADABLE,
    /** A file of the release is longer than updaterd reads. */
    TOO_LARGE,
    /** The signed metadata of the payload does not describe the release. */
    METADATA_DIFFERS,
    /** The release does not list a place that has a file of the payload. */
    FILE_WITHOUT_SOURCE,
    /** An image of the payload differs from the hash in the signed metadata. */
    OPERATION_DIFFERS,
    /** updaterd cannot build an image of the payload from the files listed for it. */
    IMAGE_UNBUILDABLE,
    /** The stock firmware with files of the release cannot be read. */
    STOCK_FIRMWARE_UNREADABLE,
}
