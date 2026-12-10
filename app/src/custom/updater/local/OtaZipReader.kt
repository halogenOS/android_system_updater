// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.local

import custom.updater.release.ByteCount
import custom.updater.release.LocalPackageReason
import custom.updater.release.SystemBuild
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.channels.FileChannel
import java.time.DateTimeException
import java.time.Instant
import java.time.LocalDate
import java.time.format.DateTimeParseException
import java.util.Base64
import java.util.zip.CRC32
import java.util.zip.DataFormatException
import java.util.zip.Inflater

internal data class LocalPayloadProperties(
    val fileHashBase64: String,
    val metadataHashBase64: String,
    val metadataSize: ByteCount,
)

internal data class ParsedOtaZip(
    val payloadOffset: Long,
    val payloadSize: ByteCount,
    val properties: LocalPayloadProperties,
    val device: String,
    val postBuild: String?,
    val builtAt: Instant?,
    val securityPatch: LocalDate?,
)

internal sealed interface OtaZipResult {
    data class Valid(val parsed: ParsedOtaZip) : OtaZipResult

    data class Invalid(val reason: LocalPackageReason) : OtaZipResult
}

internal object OtaZipReader {
    /** PKWARE APPNOTE 4.3.16 (https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT, checked 2026-12-10). */
    private const val EOCD_MIN_SIZE = 22
    private const val EOCD_MAX_SEARCH_SIZE = 65_535L + EOCD_MIN_SIZE
    private const val EOCD_SIGNATURE = 0x06054b50

    /** PKWARE APPNOTE 4.3.14 & 4.3.15 (checked 2026-12-10): ZIP64 EOCD locator and record layout. */
    private const val ZIP64_LOCATOR_SIZE = 20L
    private const val ZIP64_LOCATOR_SIGNATURE = 0x07064b50
    private const val ZIP64_EOCD_MIN_SIZE = 56
    private const val ZIP64_EOCD_PREFIX_SIZE = 12L
    private const val ZIP64_EOCD_MIN_RECORD_SIZE = 44L
    private const val ZIP64_EOCD_SIGNATURE = 0x06064b50

    /** PKWARE APPNOTE 4.3.7, 4.3.12, 4.4.4, 4.4.5, 4.5.3 (checked 2026-12-10). */
    private const val CD_HEADER_SIZE = 46
    private const val CD_SIGNATURE = 0x02014b50
    private const val LFH_HEADER_SIZE = 30
    private const val LFH_SIGNATURE = 0x04034b50
    private const val ZIP64_EXTRA_ID = 0x0001
    private const val SENTINEL_16 = 0xFFFF
    private const val SENTINEL_32 = 0xFFFFFFFFL
    private const val FLAG_ENCRYPTED = 0x0001
    private const val FLAG_DATA_DESCRIPTOR = 0x0008
    private const val ZIP_METHOD_STORED = 0
    private const val ZIP_METHOD_DEFLATED = 8

    /** Technical memory guard cap for small text metadata entries read into memory from an untrusted archive. */
    private const val MAX_METADATA_ENTRY_BYTES = 64 * 1024L
    private const val INFLATE_CHUNK_BYTES = 4096
    private const val SHA256_BYTES = 32

    private const val ENTRY_PAYLOAD = "payload.bin"
    private const val ENTRY_PROPERTIES = "payload_properties.txt"
    private const val ENTRY_METADATA = "META-INF/com/android/metadata"
    private val TARGET_NAME_LENGTHS = setOf(ENTRY_PAYLOAD.length, ENTRY_PROPERTIES.length, ENTRY_METADATA.length)

    private const val PROP_FILE_HASH = "FILE_HASH"
    private const val PROP_FILE_SIZE = "FILE_SIZE"
    private const val PROP_METADATA_HASH = "METADATA_HASH"
    private const val PROP_METADATA_SIZE = "METADATA_SIZE"
    private val ALLOWED_PROPERTY_KEYS = setOf(PROP_FILE_HASH, PROP_FILE_SIZE, PROP_METADATA_HASH, PROP_METADATA_SIZE)

    private const val META_OTA_TYPE = "ota-type"
    private const val META_OTA_TYPE_AB = "AB"
    private const val META_PRE_DEVICE = "pre-device"
    private const val META_PRE_BUILD = "pre-build"
    private const val META_POST_BUILD = "post-build"
    private const val META_POST_TIMESTAMP = "post-timestamp"
    private const val META_POST_SECURITY_PATCH = "post-security-patch-level"

    private data class CentralDirectory(val offset: Long, val size: Long, val entryCount: Long)

    private sealed interface Zip64Lookup {
        data object NotPresent : Zip64Lookup

        data class Valid(val cd: CentralDirectory, val upperBound: Long) : Zip64Lookup

        data object Invalid : Zip64Lookup
    }

    private data class ZipEntryRecord(
        val nameBytes: ByteArray,
        val method: Int,
        val crc32: Long,
        val compressedSize: Long,
        val uncompressedSize: Long,
        val localHeaderOffset: Long,
    )

    private data class ZipTargets(
        val payload: ZipEntryRecord?,
        val properties: ZipEntryRecord?,
        val metadata: ZipEntryRecord?,
    )

    private data class OtaMetadata(
        val device: String,
        val postBuild: String?,
        val builtAt: Instant?,
        val securityPatch: LocalDate?,
    )

    private sealed interface MetadataResult {
        data class Valid(val metadata: OtaMetadata) : MetadataResult

        data class Invalid(val reason: LocalPackageReason) : MetadataResult
    }

    fun parse(channel: FileChannel, fileSize: Long, system: SystemBuild): OtaZipResult {
        if (fileSize < EOCD_MIN_SIZE) return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        val cd = findCentralDirectory(channel, fileSize)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        val entries = scanTargetEntries(channel, cd)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)

        val payloadEntry = entries.payload
            ?: return OtaZipResult.Invalid(LocalPackageReason.MISSING_PAYLOAD)
        if (payloadEntry.method != ZIP_METHOD_STORED) {
            return OtaZipResult.Invalid(LocalPackageReason.PAYLOAD_COMPRESSED)
        }
        val payloadSize = payloadEntry.uncompressedSize
        if (payloadSize <= 0L || payloadEntry.compressedSize != payloadSize) {
            return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        }
        val payloadOffset = resolveDataOffset(channel, cd.offset, payloadEntry)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)

        val propertiesEntry = entries.properties
            ?: return OtaZipResult.Invalid(LocalPackageReason.MISSING_PROPERTIES)
        val propertiesBytes = readSmallEntry(channel, cd.offset, propertiesEntry)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        val properties = parsePayloadProperties(propertiesBytes.decodeToString(), payloadSize)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)

        val metadataEntry = entries.metadata
            ?: return OtaZipResult.Invalid(LocalPackageReason.MISSING_METADATA)
        val metadataBytes = readSmallEntry(channel, cd.offset, metadataEntry)
            ?: return OtaZipResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        val metadata = when (val parsed = parseMetadata(metadataBytes.decodeToString(), system)) {
            is MetadataResult.Valid -> parsed.metadata
            is MetadataResult.Invalid -> return OtaZipResult.Invalid(parsed.reason)
        }

        return OtaZipResult.Valid(
            ParsedOtaZip(
                payloadOffset = payloadOffset,
                payloadSize = ByteCount(payloadSize),
                properties = properties,
                device = metadata.device,
                postBuild = metadata.postBuild,
                builtAt = metadata.builtAt,
                securityPatch = metadata.securityPatch,
            ),
        )
    }

    fun verifyMatches(
        channel: FileChannel,
        fileSize: Long,
        expectedOffset: Long,
        expectedSize: ByteCount,
        expectedFileHashBase64: String,
    ): Boolean {
        if (fileSize < EOCD_MIN_SIZE) return false
        val cd = findCentralDirectory(channel, fileSize) ?: return false
        val entries = scanTargetEntries(channel, cd) ?: return false
        val payloadEntry = entries.payload ?: return false
        if (payloadEntry.method != ZIP_METHOD_STORED) return false
        if (payloadEntry.uncompressedSize != expectedSize.bytes || payloadEntry.compressedSize != expectedSize.bytes) {
            return false
        }
        val payloadOffset = resolveDataOffset(channel, cd.offset, payloadEntry) ?: return false
        if (payloadOffset != expectedOffset) return false
        val propertiesEntry = entries.properties ?: return false
        val propertiesBytes = readSmallEntry(channel, cd.offset, propertiesEntry) ?: return false
        val properties = parsePayloadProperties(propertiesBytes.decodeToString(), expectedSize.bytes) ?: return false
        return properties.fileHashBase64 == expectedFileHashBase64
    }

    private fun findCentralDirectory(channel: FileChannel, fileSize: Long): CentralDirectory? {
        val tailSize = minOf(fileSize, EOCD_MAX_SEARCH_SIZE).toInt()
        val tailStart = fileSize - tailSize
        val tail = readLittleEndian(channel, tailStart, tailSize) ?: return null

        var eocdPos = -1
        for (pos in (tailSize - EOCD_MIN_SIZE) downTo 0) {
            if (tail.getInt(pos) == EOCD_SIGNATURE) {
                val commentLen = tail.u16(pos + 20)
                if (pos + EOCD_MIN_SIZE + commentLen == tailSize) {
                    eocdPos = pos
                    break
                }
            }
        }
        if (eocdPos < 0) return null

        val eocdOffset = tailStart + eocdPos
        val diskNo = tail.u16(eocdPos + 4)
        val cdDiskNo = tail.u16(eocdPos + 6)
        val entriesOnDisk32 = tail.u16(eocdPos + 8)
        val totalEntries32 = tail.u16(eocdPos + 10)
        val cdSize32 = tail.u32(eocdPos + 12)
        val cdOffset32 = tail.u32(eocdPos + 16)
        val needsZip64 = diskNo == SENTINEL_16 ||
            cdDiskNo == SENTINEL_16 ||
            entriesOnDisk32 == SENTINEL_16 ||
            totalEntries32 == SENTINEL_16 ||
            cdSize32 == SENTINEL_32 ||
            cdOffset32 == SENTINEL_32

        val locatorOffset = eocdOffset - ZIP64_LOCATOR_SIZE
        val zip64 = if (locatorOffset >= 0L) {
            readZip64CentralDirectory(channel, locatorOffset)
        } else {
            Zip64Lookup.NotPresent
        }

        val cd: CentralDirectory
        val cdUpperBound: Long
        when (zip64) {
            Zip64Lookup.Invalid -> return null
            is Zip64Lookup.Valid -> {
                if ((diskNo != 0 && diskNo != SENTINEL_16) || (cdDiskNo != 0 && cdDiskNo != SENTINEL_16)) {
                    return null
                }
                if (entriesOnDisk32 != SENTINEL_16 && entriesOnDisk32.toLong() != zip64.cd.entryCount) return null
                if (totalEntries32 != SENTINEL_16 && totalEntries32.toLong() != zip64.cd.entryCount) return null
                if (cdSize32 != SENTINEL_32 && cdSize32 != zip64.cd.size) return null
                if (cdOffset32 != SENTINEL_32 && cdOffset32 != zip64.cd.offset) return null
                cd = zip64.cd
                cdUpperBound = zip64.upperBound
            }
            Zip64Lookup.NotPresent -> {
                if (needsZip64 || diskNo != 0 || cdDiskNo != 0 || entriesOnDisk32 != totalEntries32) return null
                cd = CentralDirectory(offset = cdOffset32, size = cdSize32, entryCount = totalEntries32.toLong())
                cdUpperBound = eocdOffset
            }
        }
        if (cd.entryCount < 0L || cd.size < 0L || cd.offset < 0L || cd.offset > cdUpperBound || cd.size > cdUpperBound - cd.offset) {
            return null
        }
        return cd
    }

    private fun readZip64CentralDirectory(channel: FileChannel, locatorOffset: Long): Zip64Lookup {
        val locator = readLittleEndian(channel, locatorOffset, ZIP64_LOCATOR_SIZE.toInt())
            ?: return Zip64Lookup.Invalid
        if (locator.getInt(0) != ZIP64_LOCATOR_SIGNATURE) return Zip64Lookup.NotPresent

        val diskWithZip64Eocd = locator.u32(4)
        val zip64Offset = locator.getLong(8)
        val totalDisks = locator.u32(16)
        if (diskWithZip64Eocd != 0L || totalDisks != 1L) return Zip64Lookup.Invalid
        if (zip64Offset < 0L || zip64Offset > locatorOffset - ZIP64_EOCD_MIN_SIZE) return Zip64Lookup.Invalid

        val record = readLittleEndian(channel, zip64Offset, ZIP64_EOCD_MIN_SIZE) ?: return Zip64Lookup.Invalid
        if (record.getInt(0) != ZIP64_EOCD_SIGNATURE) return Zip64Lookup.Invalid
        val recordSize = record.getLong(4)
        if (recordSize < ZIP64_EOCD_MIN_RECORD_SIZE || recordSize > locatorOffset - zip64Offset - ZIP64_EOCD_PREFIX_SIZE) {
            return Zip64Lookup.Invalid
        }
        val diskNo = record.u32(16)
        val cdDiskNo = record.u32(20)
        if (diskNo != 0L || cdDiskNo != 0L) return Zip64Lookup.Invalid

        val entriesOnDisk = record.getLong(24)
        val totalEntries = record.getLong(32)
        if (entriesOnDisk != totalEntries) return Zip64Lookup.Invalid

        return Zip64Lookup.Valid(
            cd = CentralDirectory(
                offset = record.getLong(48),
                size = record.getLong(40),
                entryCount = totalEntries,
            ),
            upperBound = zip64Offset,
        )
    }

    private fun scanTargetEntries(channel: FileChannel, cd: CentralDirectory): ZipTargets? {
        var payload: ZipEntryRecord? = null
        var properties: ZipEntryRecord? = null
        var metadata: ZipEntryRecord? = null
        val cdEnd = cd.offset + cd.size
        var pos = cd.offset
        var index = 0L

        while (index < cd.entryCount) {
            if (pos > cdEnd - CD_HEADER_SIZE) return null
            val header = readLittleEndian(channel, pos, CD_HEADER_SIZE) ?: return null
            if (header.getInt(0) != CD_SIGNATURE) return null

            val nameLen = header.u16(28)
            val extraLen = header.u16(30)
            val commentLen = header.u16(32)
            val variableLen = nameLen.toLong() + extraLen.toLong() + commentLen.toLong()
            if (variableLen > cdEnd - pos - CD_HEADER_SIZE) return null

            if (nameLen in TARGET_NAME_LENGTHS) {
                val nameBytes = readBytes(channel, pos + CD_HEADER_SIZE, nameLen) ?: return null
                val name = nameBytes.decodeToString()
                if (name == ENTRY_PAYLOAD || name == ENTRY_PROPERTIES || name == ENTRY_METADATA) {
                    val record = parseEntryRecord(channel, header, nameBytes, pos + CD_HEADER_SIZE + nameLen, extraLen)
                        ?: return null
                    when (name) {
                        ENTRY_PAYLOAD -> {
                            if (payload != null) return null
                            payload = record
                        }
                        ENTRY_PROPERTIES -> {
                            if (properties != null) return null
                            properties = record
                        }
                        ENTRY_METADATA -> {
                            if (metadata != null) return null
                            metadata = record
                        }
                    }
                }
            }
            pos += CD_HEADER_SIZE + variableLen
            index++
        }
        if (pos != cdEnd) return null
        return ZipTargets(payload = payload, properties = properties, metadata = metadata)
    }

    private fun parseEntryRecord(
        channel: FileChannel,
        header: ByteBuffer,
        nameBytes: ByteArray,
        extraOffset: Long,
        extraLen: Int,
    ): ZipEntryRecord? {
        val flags = header.u16(8)
        if ((flags and FLAG_ENCRYPTED) != 0) return null
        val method = header.u16(10)
        val crc32 = header.u32(16)
        var compressedSize = header.u32(20)
        var uncompressedSize = header.u32(24)
        var localHeaderOffset = header.u32(42)

        val needUncompressed = uncompressedSize == SENTINEL_32
        val needCompressed = compressedSize == SENTINEL_32
        val needOffset = localHeaderOffset == SENTINEL_32
        if (needUncompressed || needCompressed || needOffset) {
            val extra = readLittleEndian(channel, extraOffset, extraLen) ?: return null
            var cursor = 0
            var foundZip64 = false
            while (cursor + 4 <= extraLen) {
                val fieldId = extra.u16(cursor)
                val fieldSize = extra.u16(cursor + 2)
                cursor += 4
                if (fieldSize > extraLen - cursor) return null
                if (fieldId == ZIP64_EXTRA_ID) {
                    var fieldPos = cursor
                    val fieldEnd = cursor + fieldSize
                    if (needUncompressed) {
                        if (fieldPos + 8 > fieldEnd) return null
                        uncompressedSize = extra.getLong(fieldPos)
                        fieldPos += 8
                    }
                    if (needCompressed) {
                        if (fieldPos + 8 > fieldEnd) return null
                        compressedSize = extra.getLong(fieldPos)
                        fieldPos += 8
                    }
                    if (needOffset) {
                        if (fieldPos + 8 > fieldEnd) return null
                        localHeaderOffset = extra.getLong(fieldPos)
                    }
                    foundZip64 = true
                    break
                }
                cursor += fieldSize
            }
            if (!foundZip64) return null
        }

        if (compressedSize < 0L || uncompressedSize < 0L || localHeaderOffset < 0L) return null
        return ZipEntryRecord(
            nameBytes = nameBytes,
            method = method,
            crc32 = crc32,
            compressedSize = compressedSize,
            uncompressedSize = uncompressedSize,
            localHeaderOffset = localHeaderOffset,
        )
    }

    private fun resolveDataOffset(
        channel: FileChannel,
        upperBound: Long,
        entry: ZipEntryRecord,
    ): Long? {
        if (entry.localHeaderOffset < 0L || entry.localHeaderOffset > upperBound - LFH_HEADER_SIZE) return null
        val lfh = readLittleEndian(channel, entry.localHeaderOffset, LFH_HEADER_SIZE) ?: return null
        if (lfh.getInt(0) != LFH_SIGNATURE) return null
        val localFlags = lfh.u16(6)
        if ((localFlags and FLAG_ENCRYPTED) != 0) return null
        val localMethod = lfh.u16(8)
        if (localMethod != entry.method) return null
        if ((localFlags and FLAG_DATA_DESCRIPTOR) == 0) {
            val localCompressed = lfh.u32(18)
            val localUncompressed = lfh.u32(22)
            if (localCompressed != SENTINEL_32 && localCompressed != entry.compressedSize) return null
            if (localUncompressed != SENTINEL_32 && localUncompressed != entry.uncompressedSize) return null
        }
        val localNameLen = lfh.u16(26)
        val localExtraLen = lfh.u16(28).toLong()
        if (localNameLen != entry.nameBytes.size) return null
        val headerBytes = LFH_HEADER_SIZE + localNameLen.toLong() + localExtraLen
        if (headerBytes > upperBound - entry.localHeaderOffset) return null
        val localName = readBytes(channel, entry.localHeaderOffset + LFH_HEADER_SIZE, localNameLen) ?: return null
        if (!localName.contentEquals(entry.nameBytes)) return null
        val dataOffset = entry.localHeaderOffset + headerBytes
        if (entry.compressedSize < 0L || entry.compressedSize > upperBound - dataOffset) return null
        return dataOffset
    }

    private fun readSmallEntry(channel: FileChannel, upperBound: Long, entry: ZipEntryRecord): ByteArray? {
        if (entry.uncompressedSize > MAX_METADATA_ENTRY_BYTES) return null
        val dataOffset = resolveDataOffset(channel, upperBound, entry) ?: return null
        val bytes = when (entry.method) {
            ZIP_METHOD_STORED -> {
                if (entry.compressedSize != entry.uncompressedSize) return null
                readBytes(channel, dataOffset, entry.uncompressedSize.toInt())
            }
            ZIP_METHOD_DEFLATED -> {
                if (entry.compressedSize > MAX_METADATA_ENTRY_BYTES * 2) return null
                val compressed = readBytes(channel, dataOffset, entry.compressedSize.toInt()) ?: return null
                inflateBounded(compressed, MAX_METADATA_ENTRY_BYTES.toInt())
            }
            else -> null
        } ?: return null
        if (bytes.size.toLong() != entry.uncompressedSize) return null
        val crc = CRC32().apply { update(bytes) }.value
        if (crc != entry.crc32) return null
        return bytes
    }

    private fun inflateBounded(compressed: ByteArray, maxOutputBytes: Int): ByteArray? {
        val inflater = Inflater(true)
        try {
            inflater.setInput(compressed)
            val out = ByteArrayOutputStream()
            val chunk = ByteArray(INFLATE_CHUNK_BYTES)
            while (!inflater.finished()) {
                val count = inflater.inflate(chunk)
                if (count > 0) {
                    if (out.size() + count > maxOutputBytes) return null
                    out.write(chunk, 0, count)
                } else if (inflater.needsInput() || inflater.needsDictionary()) {
                    return null
                }
            }
            return out.toByteArray()
        } catch (_: DataFormatException) {
            return null
        } finally {
            inflater.end()
        }
    }

    private fun parsePayloadProperties(text: String, expectedPayloadSize: Long): LocalPayloadProperties? {
        val map = HashMap<String, String>()
        for (rawLine in text.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            val sep = line.indexOf('=')
            if (sep <= 0) return null
            val key = line.substring(0, sep)
            if (key !in ALLOWED_PROPERTY_KEYS || key in map) return null
            map[key] = line.substring(sep + 1)
        }
        val fileHash = map[PROP_FILE_HASH]?.takeIf(::isValidSha256Base64) ?: return null
        val fileSize = map[PROP_FILE_SIZE]?.toLongOrNull() ?: return null
        val metadataHash = map[PROP_METADATA_HASH]?.takeIf(::isValidSha256Base64) ?: return null
        val metadataSize = map[PROP_METADATA_SIZE]?.toLongOrNull() ?: return null
        if (fileSize != expectedPayloadSize || metadataSize <= 0L) return null
        return LocalPayloadProperties(
            fileHashBase64 = fileHash,
            metadataHashBase64 = metadataHash,
            metadataSize = ByteCount(metadataSize),
        )
    }

    private fun isValidSha256Base64(text: String): Boolean = try {
        val decoded = Base64.getDecoder().decode(text)
        decoded.size == SHA256_BYTES && Base64.getEncoder().encodeToString(decoded) == text
    } catch (_: IllegalArgumentException) {
        false
    }

    private fun parseMetadata(text: String, system: SystemBuild): MetadataResult {
        val props = HashMap<String, String>()
        for (rawLine in text.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty()) continue
            val sep = line.indexOf('=')
            if (sep <= 0) return MetadataResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
            val key = line.substring(0, sep)
            if (key in props) return MetadataResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
            props[key] = line.substring(sep + 1)
        }
        if (props[META_OTA_TYPE] != META_OTA_TYPE_AB) {
            return MetadataResult.Invalid(LocalPackageReason.NOT_AB_PACKAGE)
        }
        val preDevice = props[META_PRE_DEVICE]?.takeIf(String::isNotBlank)
            ?: return MetadataResult.Invalid(LocalPackageReason.MISSING_METADATA)
        if (preDevice.split('|', ',').none { it.trim() == system.device }) {
            return MetadataResult.Invalid(LocalPackageReason.DEVICE_DIFFERS)
        }
        val preBuild = props[META_PRE_BUILD]?.takeIf(String::isNotBlank)
        if (preBuild != null && preBuild.split('|').none { it.trim() == system.fingerprint }) {
            return MetadataResult.Invalid(LocalPackageReason.BUILD_DIFFERS)
        }
        val postBuild = props[META_POST_BUILD]?.takeIf(String::isNotBlank)
        val rawTimestamp = props[META_POST_TIMESTAMP]
        val builtAt = if (rawTimestamp != null) {
            rawTimestamp.toLongOrNull()?.let(::parseEpochSeconds)
                ?: return MetadataResult.Invalid(LocalPackageReason.INVALID_ARCHIVE)
        } else if (system.isUserBuild) {
            return MetadataResult.Invalid(LocalPackageReason.MISSING_METADATA)
        } else {
            null
        }
        if (system.isUserBuild && builtAt != null && builtAt.epochSecond < system.builtAt.epochSecond) {
            return MetadataResult.Invalid(LocalPackageReason.OLDER_THAN_RUNNING)
        }
        val securityPatch = props[META_POST_SECURITY_PATCH]?.let(::parsePatchDate)
        return MetadataResult.Valid(
            OtaMetadata(
                device = system.device,
                postBuild = postBuild,
                builtAt = builtAt,
                securityPatch = securityPatch,
            ),
        )
    }

    private fun parseEpochSeconds(seconds: Long): Instant? = try {
        Instant.ofEpochSecond(seconds)
    } catch (_: DateTimeException) {
        null
    }

    private fun parsePatchDate(text: String): LocalDate? = try {
        LocalDate.parse(text)
    } catch (_: DateTimeParseException) {
        null
    }

    private fun readLittleEndian(channel: FileChannel, position: Long, length: Int): ByteBuffer? =
        readBytes(channel, position, length)?.let { ByteBuffer.wrap(it).order(ByteOrder.LITTLE_ENDIAN) }

    private fun readBytes(channel: FileChannel, position: Long, length: Int): ByteArray? {
        if (length < 0) return null
        val bytes = ByteArray(length)
        val buffer = ByteBuffer.wrap(bytes)
        var offset = position
        while (buffer.hasRemaining()) {
            val read = channel.read(buffer, offset)
            if (read <= 0) return null
            offset += read
        }
        return bytes
    }

    private fun ByteBuffer.u16(offset: Int): Int = getShort(offset).toInt() and 0xFFFF

    private fun ByteBuffer.u32(offset: Int): Long = getInt(offset).toLong() and 0xFFFFFFFFL
}
