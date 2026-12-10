// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.engine

import android.content.res.AssetFileDescriptor
import custom.updater.release.ByteCount
import java.io.Closeable

class PayloadSource(
    val url: String,
    val size: ByteCount,
    val fileHashBase64: String,
    val metadataSize: ByteCount,
    val authorization: String,
    val downloadRetries: Int,
) {
    override fun toString(): String = "PayloadSource(url=<hidden>, size=$size)"
}

class LocalPayloadSource(
    val assetFd: AssetFileDescriptor,
    val size: ByteCount,
    val fileHashBase64: String,
    val metadataHashBase64: String,
    val metadataSize: ByteCount,
) : Closeable {
    override fun close() = assetFd.close()

    override fun toString(): String = "LocalPayloadSource(size=$size)"
}

/**
 * The header fields that `UpdateEngine.applyPayload` takes, named as in system/update_engine/common/constants.h
 * (kPayloadPropertyFileHash and the ones after it), read 2026-12-05.
 */
internal val PayloadSource.engineHeaders: Array<String>
    get() = arrayOf(
        "FILE_HASH=$fileHashBase64",
        "FILE_SIZE=${size.bytes}",
        "METADATA_SIZE=${metadataSize.bytes}",
        "AUTHORIZATION=$authorization",
        "DOWNLOAD_RETRY=$downloadRetries",
    )

internal val LocalPayloadSource.engineHeaders: Array<String>
    get() = arrayOf(
        "FILE_HASH=$fileHashBase64",
        "FILE_SIZE=${size.bytes}",
        "METADATA_HASH=$metadataHashBase64",
        "METADATA_SIZE=${metadataSize.bytes}",
    )
