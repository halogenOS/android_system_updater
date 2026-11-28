// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;

use release::{InvalidText, OtaCertificate};
use update_core::CertificateDer;
use zip_records::{CentralEntry, EntryContentsError, ZipReadError, read_entries};

/// The end of the names of the entries that contain certificates, as `update_engine` reads them in
/// `system/update_engine/payload_consumer/certificate_parser_android.cc`.
const CERTIFICATE_SUFFIX: &[u8] = b"x509.pem";

pub(crate) fn read_certificates(
    otacerts_zip: &[u8],
) -> Result<Vec<CertificateDer>, CertificatesError> {
    read_entries(otacerts_zip)
        .map_err(CertificatesError::Archive)?
        .iter()
        .filter(|entry| entry.name.ends_with(CERTIFICATE_SUFFIX))
        .map(read_certificate)
        .collect()
}

fn read_certificate(entry: &CentralEntry<'_>) -> Result<CertificateDer, CertificatesError> {
    let name = String::from_utf8_lossy(entry.name).into_owned();
    let pem = match entry.contents() {
        Ok(pem) => pem,
        Err(source) => return Err(CertificatesError::Contents { name, source }),
    };
    let certificate: OtaCertificate = String::from_utf8_lossy(pem.as_bytes())
        .parse()
        .map_err(|source| CertificatesError::NotCertificate { name, source })?;
    Ok(CertificateDer(certificate.der().to_vec()))
}

/// Why the certificates of `otacerts.zip` cannot be read.
#[derive(Debug)]
pub enum CertificatesError {
    /// The bytes are not a zip archive.
    Archive(ZipReadError),
    /// The file of an entry cannot be read.
    Contents {
        /// The name of the entry.
        name: String,
        /// Why its file cannot be read.
        source: EntryContentsError,
    },
    /// An entry does not contain a PEM certificate.
    NotCertificate {
        /// The name of the entry.
        name: String,
        /// Why its text is not a PEM certificate.
        source: InvalidText,
    },
}

impl fmt::Display for CertificatesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(_) => {
                formatter.write_str("the archive of OTA certificates cannot be read")
            }
            Self::Contents { name, .. } => {
                write!(formatter, "the OTA certificate {name} cannot be read")
            }
            Self::NotCertificate { name, .. } => {
                write!(formatter, "{name} does not contain a PEM certificate")
            }
        }
    }
}

impl Error for CertificatesError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Archive(source) => Some(source),
            Self::Contents { source, .. } => Some(source),
            Self::NotCertificate { source, .. } => Some(source),
        }
    }
}

#[cfg(test)]
#[path = "certificates/tests.rs"]
mod tests;
