// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Why updaterd cannot do its work on this phone. updaterd logs the cause. */
@Backing(type="byte")
enum LocalFault {
    /** The running build does not set a repository for published releases. */
    NO_RELEASE_REPOSITORY,
    /** The build properties of the running build cannot be read. */
    RUNNING_BUILD_UNREADABLE,
    /** The storage of updaterd cannot be read or written. */
    STORAGE_FAILS,
    /** updaterd cannot send the payload to `update_engine`. */
    SERVING_FAILS,
    /** The TLS library cannot be set up. */
    TLS_SETUP_FAILS,
    /** A copy of a release file on this phone, as in the running slot, cannot be read. */
    LOCAL_COPY_UNREADABLE,
    /** The keys with which the running build checks the signature of an update cannot be read. */
    UPDATE_KEYS_UNREADABLE,
    /** The certificate authorities trusted by the platform cannot be read. */
    TRUSTED_CERTIFICATES_UNREADABLE,
}
