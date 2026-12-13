// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

import java.time.Instant
import java.time.LocalDate

enum class Verdict {
    OFFERED,
    NOT_NEWER,
    OLDER_PATCH_LEVEL,
    OLDER_PARTITION,
    OTHER_KEY,
    OLDER_FORMAT,
}

enum class InvalidReason {
    UNREADABLE,
    DEVICE_DIFFERS,
    PATCH_LEVEL_UNREADABLE,
    TOO_LARGE,
    METADATA_DIFFERS,
    FILE_WITHOUT_SOURCE,
    OPERATION_DIFFERS,
    IMAGE_UNBUILDABLE,
    STOCK_FIRMWARE_UNREADABLE,
}

data class ReleaseFacts(
    val securityPatch: LocalDate?,
    val fullSize: ByteCount,
    val downloadSize: ByteCount,
    val verdict: Verdict?,
    val stockFirmwareHosts: List<StockHost>,
)

sealed interface ReleaseReading {
    data class Read(val facts: ReleaseFacts) : ReleaseReading

    data object NewerFormat : ReleaseReading

    data object Invalid : ReleaseReading
}

data class PublishedRelease(
    val tag: ReleaseTag,
    val publishedAt: Instant,
    val notes: String,
    val reading: ReleaseReading,
) {
    val offered: OfferedRelease?
        get() = (reading as? ReleaseReading.Read)?.facts
            ?.takeIf { it.verdict == Verdict.OFFERED }
            ?.let { facts ->
                OfferedRelease(
                    tag = tag,
                    publishedAt = publishedAt,
                    notes = notes,
                    securityPatch = facts.securityPatch,
                    fullSize = facts.fullSize,
                    downloadSize = facts.downloadSize,
                    stockFirmwareHosts = facts.stockFirmwareHosts,
                )
            }
}

data class OfferedRelease(
    val tag: ReleaseTag,
    val publishedAt: Instant,
    val notes: String,
    val securityPatch: LocalDate?,
    val fullSize: ByteCount,
    val downloadSize: ByteCount,
    val stockFirmwareHosts: List<StockHost>,
) {
    val downloadsOnlyChanges: Boolean
        get() = downloadSize < fullSize
}

data class ChannelReport(
    val channel: UpdateChannel,
    val newest: PublishedRelease?,
    val offered: OfferedRelease?,
    val runningTag: ReleaseTag?,
)
