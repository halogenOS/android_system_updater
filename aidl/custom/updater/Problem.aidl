// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater;

import custom.updater.HostProblem;
import custom.updater.InvalidRelease;
import custom.updater.LocalFault;
import custom.updater.Reading;

/** Why updaterd cannot go on with a check or a payload. */
union Problem {
    /** A host is unreachable or sent a wait before the next request. */
    HostProblem unreachable;
    /** A host failed, and a later request may fail too. */
    HostProblem refused;
    /** Contacting a third-party stock firmware host requires user approval. The value is the host name. */
    @utf8InCpp String hostConsentRequired;
    /** A host sent other bytes than the release lists. */
    HostProblem differs;
    /** The stored bytes of a file differ from the file listed by the release. The value is the SHA-256 of the file. */
    byte[] pieceDiffers;
    /** The storage of the phone is full. The value is the number of bytes still to be stored for the update. */
    long storageNeeded;
    /** The release cannot be used as it is published. */
    InvalidRelease releaseInvalid;
    /** The release of this tag is not published for this device. The value is the tag. */
    @utf8InCpp String notPublished;
    /** The release is not offered to this phone. The value is what updaterd read of it. */
    Reading notOffered;
    /** updaterd cannot do its work on this phone. */
    LocalFault localFault;
}
