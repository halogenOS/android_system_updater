// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.local

import android.content.Context
import android.content.res.AssetFileDescriptor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Log
import custom.updater.engine.LocalPayloadSource
import custom.updater.release.ByteCount
import custom.updater.release.InstallTarget
import custom.updater.release.LocalPackageReason
import custom.updater.release.SystemBuild
import java.io.IOException
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext

data class LocalOtaPackage(
    val uri: Uri,
    val target: InstallTarget.LocalPackage,
    val payloadOffset: Long,
    val fileHashBase64: String,
    val metadataHashBase64: String,
    val metadataSize: ByteCount,
)

sealed interface LocalOtaInspection {
    data class Ready(val ota: LocalOtaPackage) : LocalOtaInspection

    data class Invalid(val reason: LocalPackageReason) : LocalOtaInspection
}

sealed interface OpenedLocalPayload {
    data class Ready(val source: LocalPayloadSource) : OpenedLocalPayload

    data class Unusable(val reason: LocalPackageReason) : OpenedLocalPayload
}

class LocalOtaInspector(
    private val context: Context,
    private val system: SystemBuild,
    private val io: CoroutineDispatcher,
) {
    suspend fun inspect(uri: Uri): LocalOtaInspection = withContext(io) {
        val pfd = openReadOnly(uri) ?: return@withContext LocalOtaInspection.Invalid(LocalPackageReason.CANNOT_OPEN)
        ParcelFileDescriptor.AutoCloseInputStream(pfd).use { input ->
            checkSeekable(pfd)?.let { return@withContext LocalOtaInspection.Invalid(it) }
            val channel = input.channel
            val fileSize = try {
                channel.size()
            } catch (failure: IOException) {
                Log.w(TAG, "could not read size of local OTA package", failure)
                return@withContext LocalOtaInspection.Invalid(LocalPackageReason.CANNOT_OPEN)
            }
            val parsed = try {
                when (val result = OtaZipReader.parse(channel, fileSize, system)) {
                    is OtaZipResult.Valid -> result.parsed
                    is OtaZipResult.Invalid -> return@withContext LocalOtaInspection.Invalid(result.reason)
                }
            } catch (failure: IOException) {
                Log.w(TAG, "could not read local OTA package", failure)
                return@withContext LocalOtaInspection.Invalid(LocalPackageReason.CANNOT_OPEN)
            }

            val target = InstallTarget.LocalPackage(
                displayName = resolveDisplayName(uri, parsed.device, parsed.builtAt),
                device = parsed.device,
                postBuild = parsed.postBuild,
                builtAt = parsed.builtAt,
                securityPatch = parsed.securityPatch,
                payloadSize = parsed.payloadSize,
            )
            LocalOtaInspection.Ready(
                LocalOtaPackage(
                    uri = uri,
                    target = target,
                    payloadOffset = parsed.payloadOffset,
                    fileHashBase64 = parsed.properties.fileHashBase64,
                    metadataHashBase64 = parsed.properties.metadataHashBase64,
                    metadataSize = parsed.properties.metadataSize,
                ),
            )
        }
    }

    suspend fun <T> withOpenedPayload(
        ota: LocalOtaPackage,
        block: suspend (OpenedLocalPayload) -> T,
    ): T {
        val openedRef = AtomicReference<LocalPayloadSource?>(null)
        try {
            val opened = withContext(io) { openAndVerify(ota, openedRef) }
            return block(opened)
        } finally {
            openedRef.getAndSet(null)?.let { source ->
                try {
                    source.close()
                } catch (failure: IOException) {
                    Log.w(TAG, "could not close local OTA payload fd", failure)
                }
            }
        }
    }

    private fun openAndVerify(
        ota: LocalOtaPackage,
        openedRef: AtomicReference<LocalPayloadSource?>,
    ): OpenedLocalPayload {
        val pfd = openReadOnly(ota.uri) ?: return OpenedLocalPayload.Unusable(LocalPackageReason.CANNOT_OPEN)
        try {
            checkSeekable(pfd)?.let { reason ->
                closeQuietly(pfd)
                return OpenedLocalPayload.Unusable(reason)
            }
            val payloadSize = ota.target.payloadSize
            val matches = ParcelFileDescriptor.AutoCloseInputStream(ParcelFileDescriptor.dup(pfd.fileDescriptor)).use { input ->
                val channel = input.channel
                OtaZipReader.verifyMatches(
                    channel = channel,
                    fileSize = channel.size(),
                    expectedOffset = ota.payloadOffset,
                    expectedSize = payloadSize,
                    expectedFileHashBase64 = ota.fileHashBase64,
                )
            }
            if (!matches) {
                closeQuietly(pfd)
                return OpenedLocalPayload.Unusable(LocalPackageReason.PACKAGE_CHANGED)
            }
            val source = LocalPayloadSource(
                assetFd = AssetFileDescriptor(pfd, ota.payloadOffset, payloadSize.bytes),
                size = payloadSize,
                fileHashBase64 = ota.fileHashBase64,
                metadataHashBase64 = ota.metadataHashBase64,
                metadataSize = ota.metadataSize,
            )
            openedRef.set(source)
            return OpenedLocalPayload.Ready(source)
        } catch (failure: IOException) {
            Log.w(TAG, "could not re-verify local OTA package before apply", failure)
            closeQuietly(pfd)
            return OpenedLocalPayload.Unusable(LocalPackageReason.CANNOT_OPEN)
        } catch (failure: SecurityException) {
            Log.w(TAG, "permission refused re-verifying local OTA package", failure)
            closeQuietly(pfd)
            return OpenedLocalPayload.Unusable(LocalPackageReason.CANNOT_OPEN)
        } catch (failure: IllegalArgumentException) {
            Log.w(TAG, "invalid local OTA package descriptor", failure)
            closeQuietly(pfd)
            return OpenedLocalPayload.Unusable(LocalPackageReason.CANNOT_OPEN)
        }
    }

    private fun checkSeekable(pfd: ParcelFileDescriptor): LocalPackageReason? = try {
        Os.lseek(pfd.fileDescriptor, 0L, OsConstants.SEEK_CUR)
        null
    } catch (failure: ErrnoException) {
        if (failure.errno == OsConstants.ESPIPE) {
            LocalPackageReason.NOT_SEEKABLE
        } else {
            Log.w(TAG, "lseek failed on local OTA package (errno=${failure.errno})", failure)
            LocalPackageReason.CANNOT_OPEN
        }
    }

    private fun openReadOnly(uri: Uri): ParcelFileDescriptor? = try {
        context.contentResolver.openFileDescriptor(uri, "r")
    } catch (failure: IOException) {
        Log.w(TAG, "could not open local OTA URI", failure)
        null
    } catch (failure: SecurityException) {
        Log.w(TAG, "permission refused opening local OTA URI", failure)
        null
    } catch (failure: IllegalArgumentException) {
        Log.w(TAG, "invalid local OTA URI", failure)
        null
    }

    private fun closeQuietly(pfd: ParcelFileDescriptor) {
        try {
            pfd.close()
        } catch (failure: IOException) {
            Log.w(TAG, "could not close local OTA file descriptor", failure)
        }
    }

    private fun resolveDisplayName(uri: Uri, device: String, builtAt: Instant?): String {
        val queried = try {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (column >= 0 && cursor.moveToFirst() && !cursor.isNull(column)) cursor.getString(column) else null
            }
        } catch (failure: SecurityException) {
            Log.w(TAG, "permission refused querying display name for local OTA URI", failure)
            null
        } catch (failure: IllegalArgumentException) {
            Log.w(TAG, "invalid URI querying display name for local OTA URI", failure)
            null
        }
        return cleanPackageFilename(queried)
            ?: extractZipFilenameFromUri(uri)
            ?: builtAt?.let { "$device (${DateTimeFormatter.ISO_LOCAL_DATE.format(it.atZone(ZoneId.systemDefault()))})" }
            ?: uri.toString()
    }

    private companion object {
        const val TAG = "LocalOtaInspector"

        fun extractZipFilenameFromUri(uri: Uri): String? {
            val segment = uri.lastPathSegment?.takeIf(String::isNotBlank) ?: return null
            val leaf = when {
                uri.scheme.equals("content", ignoreCase = true) -> when {
                    '/' in segment -> segment.substringAfterLast('/')
                    ':' in segment && segment.substringBefore(':').none(Char::isWhitespace) ->
                        segment.substringAfter(':')
                    else -> segment
                }
                else -> segment.substringAfterLast('/')
            }.trim()
            if (!leaf.endsWith(".zip", ignoreCase = true)) return null
            return cleanPackageFilename(leaf)
        }

        fun cleanPackageFilename(raw: String?): String? {
            val trimmed = raw?.trim()?.takeIf(String::isNotEmpty) ?: return null
            val stem = if (trimmed.endsWith(".zip", ignoreCase = true)) {
                trimmed.dropLast(4).trim()
            } else {
                trimmed
            }
            return stem.takeIf {
                it.isNotEmpty() && it.none { ch ->
                    ch.isISOControl() || Character.getType(ch) == Character.FORMAT.toInt()
                }
            }
        }
    }
}
