// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.remote

import custom.updater.problem.UpdateProblem
import custom.updater.release.ByteCount
import custom.updater.release.InstallTarget
import custom.updater.release.LocalPackageReason
import custom.updater.release.SystemBuild
import custom.updater.release.validatePackageCompatibility

class UntrustedCertificateInfo(
    val host: String,
    val port: Int,
    val der: ByteArray,
    val sha256: ByteArray,
    val subject: String,
    val issuer: String,
    val sans: List<String>,
    val notBefore: String,
    val notAfter: String,
    val isSelfSigned: Boolean,
    val verifyError: String,
) {
    init {
        require(port in MIN_PORT..MAX_PORT) { "certificate origin port must be in $MIN_PORT..$MAX_PORT" }
        require(der.isNotEmpty()) { "untrusted certificate DER must not be empty" }
        require(sha256.size == SHA256_BYTES) { "certificate SHA-256 must be $SHA256_BYTES bytes" }
    }

    val originLabel: String
        get() {
            val formattedHost = if (':' in host && !host.startsWith('[')) "[$host]" else host
            return "$formattedHost:$port"
        }

    val sha256Fingerprint: String
        get() = sha256.joinToString(separator = ":") { "%02X".format(it) }

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is UntrustedCertificateInfo) return false
        return host == other.host &&
            port == other.port &&
            der.contentEquals(other.der) &&
            sha256.contentEquals(other.sha256) &&
            subject == other.subject &&
            issuer == other.issuer &&
            sans == other.sans &&
            notBefore == other.notBefore &&
            notAfter == other.notAfter &&
            isSelfSigned == other.isSelfSigned &&
            verifyError == other.verifyError
    }

    override fun hashCode(): Int {
        var result = host.hashCode()
        result = 31 * result + port
        result = 31 * result + der.contentHashCode()
        result = 31 * result + sha256.contentHashCode()
        result = 31 * result + subject.hashCode()
        result = 31 * result + issuer.hashCode()
        result = 31 * result + sans.hashCode()
        result = 31 * result + notBefore.hashCode()
        result = 31 * result + notAfter.hashCode()
        result = 31 * result + isSelfSigned.hashCode()
        result = 31 * result + verifyError.hashCode()
        return result
    }

    override fun toString(): String =
        "UntrustedCertificateInfo(origin=$originLabel, sha256=$sha256Fingerprint, isSelfSigned=$isSelfSigned)"

    private companion object {
        const val MIN_PORT = 1
        const val MAX_PORT = 65535
        const val SHA256_BYTES = 32
    }
}

class RemoteOtaPackage(
    val url: String,
    val acceptedCertDer: ByteArray?,
    val target: InstallTarget.RemotePackage,
    val fileHash: ByteArray,
    val fileHashBase64: String,
    val metadataHashBase64: String,
    val metadataSize: ByteCount,
    val preBuild: String?,
) {
    init {
        require(fileHash.size == SHA256_BYTES) { "payload file hash must be $SHA256_BYTES bytes" }
    }

    val usedCustomCertificate: Boolean
        get() = acceptedCertDer != null && acceptedCertDer.isNotEmpty()

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is RemoteOtaPackage) return false
        return url == other.url &&
            acceptedCertDer.contentEqualsNullable(other.acceptedCertDer) &&
            target == other.target &&
            fileHash.contentEquals(other.fileHash) &&
            fileHashBase64 == other.fileHashBase64 &&
            metadataHashBase64 == other.metadataHashBase64 &&
            metadataSize == other.metadataSize &&
            preBuild == other.preBuild
    }

    override fun hashCode(): Int {
        var result = url.hashCode()
        result = 31 * result + (acceptedCertDer?.contentHashCode() ?: 0)
        result = 31 * result + target.hashCode()
        result = 31 * result + fileHash.contentHashCode()
        result = 31 * result + fileHashBase64.hashCode()
        result = 31 * result + metadataHashBase64.hashCode()
        result = 31 * result + metadataSize.hashCode()
        result = 31 * result + (preBuild?.hashCode() ?: 0)
        return result
    }

    override fun toString(): String =
        "RemoteOtaPackage(url=<hidden>, target=$target, usedCustomCertificate=$usedCustomCertificate)"

    private companion object {
        const val SHA256_BYTES = 32
    }
}

sealed interface UrlInspectOutcome {
    data class Ready(val ota: RemoteOtaPackage) : UrlInspectOutcome

    data class UntrustedCertificate(val url: String, val certificate: UntrustedCertificateInfo) : UrlInspectOutcome {
        override fun toString(): String = "UntrustedCertificate(url=<hidden>, certificate=$certificate)"
    }

    data class Invalid(val reason: LocalPackageReason) : UrlInspectOutcome

    data class Failed(val problem: UpdateProblem) : UrlInspectOutcome
}

fun RemoteOtaPackage.validateForSystem(system: SystemBuild): LocalPackageReason? =
    validatePackageCompatibility(preBuild = preBuild, builtAt = target.builtAt, system = system)

private fun ByteArray?.contentEqualsNullable(other: ByteArray?): Boolean = when {
    this === other -> true
    this == null || other == null -> false
    else -> contentEquals(other)
}
