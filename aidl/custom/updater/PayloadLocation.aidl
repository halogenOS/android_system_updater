// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Where `update_engine` reads a payload from, and the facts to check the payload against. */
parcelable PayloadLocation {
    /** The address to give `update_engine` as the payload. */
    @utf8InCpp String url;
    /** The size of the payload in bytes, as `FILE_SIZE` of `update_engine`. */
    long size;
    /** The SHA-256 of the payload. `FILE_HASH` of `update_engine` is its base64 text. */
    byte[] fileHash;
    /** The size of the metadata of the payload in bytes, as `METADATA_SIZE` of `update_engine`. */
    long metadataSize;
    /** The value of the Authorization header field of the requests, as `AUTHORIZATION` of `update_engine`. */
    @utf8InCpp String authorization;
    /** The number of retries of a stalled transfer, as `DOWNLOAD_RETRY` of `update_engine`. */
    int downloadRetries;
    /**
     * The bytes of the payload that updaterd downloads for this session, after the pieces that the phone already
     * stored or holds in the running slot; `totalDownloadBytes` of `IPayloadListener.onProgress`.
     */
    long downloadBytes;
    /**
     * The raw SHA-256 bytes of the payload metadata, empty when absent.
     * `METADATA_HASH` of `update_engine` is its base64 text.
     */
    byte[] metadataHash;
}
