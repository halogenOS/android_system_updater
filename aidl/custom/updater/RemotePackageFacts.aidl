// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Facts read from a remote OTA ZIP archive over HTTPS Range requests. */
parcelable RemotePackageFacts {
    /** Human-friendly package display name derived from the URL filename, build date, or host. */
    @utf8InCpp String displayName;
    /** The host (with `:port` when non-443) serving the remote package. */
    @utf8InCpp String host;
    /** The target device codename validated against the running build. */
    @utf8InCpp String device;
    /** Required base build fingerprint(s) for incremental OTAs; none for full OTAs. */
    @nullable @utf8InCpp String preBuild;
    /** Target build fingerprint from `post-build`; none when absent. */
    @nullable @utf8InCpp String postBuild;
    /** Build timestamp in epoch seconds from `post-timestamp`; valid only when `hasBuiltAt` is true. */
    long builtAtSeconds = 0;
    /** Whether `builtAtSeconds` was present in package metadata. */
    boolean hasBuiltAt;
    /** Security patch level (YYYY-MM-DD) from `post-security-patch-level`; none when absent. */
    @nullable @utf8InCpp String securityPatchLevel;
    /** The size of `payload.bin` in bytes. */
    long payloadSize;
    /** The SHA-256 of `payload.bin`. */
    byte[] fileHash;
    /** The SHA-256 of the payload metadata. */
    byte[] metadataHash;
    /** The size of the payload metadata in bytes. */
    long metadataSize;
}
