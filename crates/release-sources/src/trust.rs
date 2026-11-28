// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use openssl::error::ErrorStack;
use openssl::x509::X509;
use openssl::x509::store::{X509Store, X509StoreBuilder};

/// The Conscrypt APEX updates the first folder, which contains the certificate authorities
/// trusted by the platform. Android reads the second folder, in the system image, when the
/// first folder does not exist
/// (`external/conscrypt/platform/src/main/java/org/conscrypt/TrustedCertificateStore.java:106-111`).
const UPDATABLE_FOLDER: &str = "/apex/com.android.conscrypt/cacerts";
const SYSTEM_FOLDER: &str = "/system/etc/security/cacerts";

/// The certificate authorities trusted by the client for the certificates of hosts.
pub struct TrustRoots(pub(crate) X509Store);

/// Why the trusted certificate authorities cannot be read.
#[derive(Debug)]
pub enum TrustRootsFailure {
    /// The folder of the certificates cannot be listed.
    Folder {
        /// The folder that cannot be listed.
        folder: PathBuf,
        /// Why it cannot be listed.
        source: io::Error,
    },
    /// The folder does not have a certificate that can be read.
    NoCertificate {
        /// The folder without a readable certificate.
        folder: PathBuf,
    },
    /// The store of the certificates cannot be built.
    Store(TlsSetupFailure),
}

/// The TLS library cannot be set up.
#[derive(Debug)]
pub struct TlsSetupFailure(pub(crate) ErrorStack);

impl fmt::Display for TlsSetupFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the TLS library cannot be set up")
    }
}

impl Error for TlsSetupFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

impl fmt::Display for TrustRootsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder { folder, .. } => {
                write!(
                    f,
                    "the certificates in {} cannot be listed",
                    folder.display()
                )
            }
            Self::NoCertificate { folder } => {
                write!(
                    f,
                    "{} does not have a certificate that can be read",
                    folder.display()
                )
            }
            Self::Store(_) => f.write_str("the store of the trusted certificates cannot be built"),
        }
    }
}

impl Error for TrustRootsFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Folder { source, .. } => Some(source),
            Self::Store(source) => Some(source),
            Self::NoCertificate { .. } => None,
        }
    }
}

impl TrustRoots {
    /// The certificate authorities trusted by the platform. It blocks.
    ///
    /// # Errors
    ///
    /// Fails when the folder of the platform cannot be listed or does not have a certificate that
    /// can be read.
    pub fn of_platform() -> Result<Self, TrustRootsFailure> {
        let updatable = Path::new(UPDATABLE_FOLDER);
        Self::of_folder(if updatable.is_dir() {
            updatable
        } else {
            Path::new(SYSTEM_FOLDER)
        })
    }

    pub(crate) fn of_folder(folder: &Path) -> Result<Self, TrustRootsFailure> {
        let listing_failed = |source| TrustRootsFailure::Folder {
            folder: folder.to_owned(),
            source,
        };
        let store_failed = |stack| TrustRootsFailure::Store(TlsSetupFailure(stack));
        let mut store = X509StoreBuilder::new().map_err(store_failed)?;
        let mut added = 0_usize;
        for entry in fs::read_dir(folder).map_err(listing_failed)? {
            let path = entry.map_err(listing_failed)?.path();
            match fs::read(&path).map(|pem| X509::from_pem(&pem)) {
                Ok(Ok(certificate)) => {
                    store.add_cert(certificate).map_err(store_failed)?;
                    added += 1;
                }
                Ok(Err(unreadable)) => {
                    log::warn!("{} is not a certificate: {unreadable}", path.display());
                }
                Err(unreadable) => log::warn!("{} cannot be read: {unreadable}", path.display()),
            }
        }
        if added == 0 {
            return Err(TrustRootsFailure::NoCertificate {
                folder: folder.to_owned(),
            });
        }
        Ok(Self(store.build()))
    }
}

#[cfg(test)]
#[path = "trust/tests.rs"]
mod tests;
