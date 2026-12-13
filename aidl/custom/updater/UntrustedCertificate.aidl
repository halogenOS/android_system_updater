// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

/** Details of an untrusted TLS server certificate presented during a direct URL request. */
parcelable UntrustedCertificate {
    /** The host that presented the certificate. */
    @utf8InCpp String host;
    /** The TCP port of the origin that presented the certificate. */
    int port;
    /** The DER-encoded X.509 certificate presented by the server. */
    byte[] der;
    /** The SHA-256 digest of `der`. */
    byte[] sha256;
    /** The formatted subject distinguished name. */
    @utf8InCpp String subject;
    /** The formatted issuer distinguished name. */
    @utf8InCpp String issuer;
    /** Subject Alternative Names (DNS names and IP addresses). */
    @utf8InCpp String[] sans;
    /** Validity start time formatted by OpenSSL. */
    @utf8InCpp String notBefore;
    /** Validity end time formatted by OpenSSL. */
    @utf8InCpp String notAfter;
    /** Whether OpenSSL reported a self-signed certificate. */
    boolean isSelfSigned;
    /** OpenSSL's verification error string. */
    @utf8InCpp String verifyError;
}
