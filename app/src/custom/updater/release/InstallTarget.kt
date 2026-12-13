// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

import java.time.Instant
import java.time.LocalDate

enum class LocalPackageReason {
    CANNOT_OPEN,
    NOT_SEEKABLE,
    INVALID_URL,
    RANGE_NOT_SUPPORTED,
    INVALID_ARCHIVE,
    MISSING_PAYLOAD,
    PAYLOAD_COMPRESSED,
    MISSING_PROPERTIES,
    MISSING_METADATA,
    INCOMPLETE_METADATA,
    NOT_AB_PACKAGE,
    DEVICE_DIFFERS,
    BUILD_DIFFERS,
    OLDER_THAN_RUNNING,
    PACKAGE_CHANGED,
}

fun validatePackageCompatibility(
    preBuild: String?,
    builtAt: Instant?,
    system: SystemBuild,
): LocalPackageReason? {
    val requiredBase = preBuild?.takeIf(String::isNotBlank)
    if (requiredBase != null && requiredBase.split('|').none { it.trim() == system.fingerprint }) {
        return LocalPackageReason.BUILD_DIFFERS
    }
    if (system.isUserBuild && builtAt == null) {
        return LocalPackageReason.INCOMPLETE_METADATA
    }
    if (system.isUserBuild && builtAt != null && builtAt.epochSecond < system.builtAt.epochSecond) {
        return LocalPackageReason.OLDER_THAN_RUNNING
    }
    return null
}

sealed interface InstallTarget {
    val displayName: String
    val kind: BuildKind?
    val notes: String?

    val publishedTag: ReleaseTag?
        get() = (this as? Published)?.release?.tag

    fun matchesRelease(tag: ReleaseTag): Boolean = publishedTag == tag

    data class Published(val release: OfferedRelease) : InstallTarget {
        override val displayName: String
            get() = release.tag.text

        override val kind: BuildKind
            get() = release.tag.kind

        override val notes: String
            get() = release.notes
    }

    data class LocalPackage(
        override val displayName: String,
        val device: String?,
        val postBuild: String?,
        val builtAt: Instant?,
        val securityPatch: LocalDate?,
        val payloadSize: ByteCount,
    ) : InstallTarget {
        override val kind: BuildKind?
            get() = null

        override val notes: String?
            get() = null
    }

    data class RemotePackage(
        override val displayName: String,
        val host: String,
        val device: String?,
        val postBuild: String?,
        val builtAt: Instant?,
        val securityPatch: LocalDate?,
        val payloadSize: ByteCount,
    ) : InstallTarget {
        override val kind: BuildKind?
            get() = null

        override val notes: String?
            get() = null
    }
}
