// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::io;

use release::{BuildTimeError, InvalidText};
use update_core::RunningBuild;

use crate::certificates::{CertificatesError, read_certificates};
use crate::partition_times::PropertyBuildTimes;

const BUILD_DATE: &str = "ro.build.date.utc";
const DEVICE: &str = "ro.product.device";
const SECURITY_PATCH: &str = "ro.build.version.security_patch";

/// The system properties of the running build.
pub trait BuildProperties: Send + Sync + 'static {
    /// The value of property `name`, none when it is not set.
    ///
    /// # Errors
    ///
    /// Fails when the properties cannot be read.
    fn read_property(&self, name: &str) -> io::Result<Option<String>>;
}

/// Reads the running build from its properties and from the bytes of its `otacerts.zip`.
///
/// # Errors
///
/// Fails when a property cannot be read, when the device, the build time or the security patch
/// level is not set or malformed, and when the certificates cannot be read.
pub fn read_running_build<P: BuildProperties>(
    properties: P,
    otacerts_zip: &[u8],
) -> Result<RunningBuild, RunningBuildError> {
    let read = |name| {
        properties
            .read_property(name)
            .map_err(|source| RunningBuildError::PropertyUnreadable { name, source })?
            .ok_or(RunningBuildError::PropertyMissing(name))
    };
    Ok(RunningBuild {
        device: read(DEVICE)?
            .parse()
            .map_err(RunningBuildError::DeviceUnreadable)?,
        built_at: read(BUILD_DATE)?
            .parse()
            .map_err(RunningBuildError::BuildTimeUnreadable)?,
        security_patch: read(SECURITY_PATCH)?
            .parse()
            .map_err(RunningBuildError::PatchLevelUnreadable)?,
        certificates: read_certificates(otacerts_zip).map_err(RunningBuildError::Certificates)?,
        partitions: Box::new(PropertyBuildTimes(properties)),
    })
}

/// Why the running build cannot be read.
#[derive(Debug)]
pub enum RunningBuildError {
    /// The properties cannot be read.
    PropertyUnreadable {
        /// The property that was read.
        name: &'static str,
        /// Why the read failed.
        source: io::Error,
    },
    /// The property of this name is not set.
    PropertyMissing(&'static str),
    /// The device in `ro.product.device` is not a device name.
    DeviceUnreadable(InvalidText),
    /// The build time in `ro.build.date.utc` is not a build time.
    BuildTimeUnreadable(BuildTimeError),
    /// The security patch level in `ro.build.version.security_patch` is not a date.
    PatchLevelUnreadable(InvalidText),
    /// The certificates of `otacerts.zip` cannot be read.
    Certificates(CertificatesError),
}

impl fmt::Display for RunningBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PropertyUnreadable { name, .. } => {
                write!(formatter, "the property {name} cannot be read")
            }
            Self::PropertyMissing(name) => write!(formatter, "the property {name} is not set"),
            Self::DeviceUnreadable(_) => write!(formatter, "the device in {DEVICE} cannot be read"),
            Self::BuildTimeUnreadable(_) => {
                write!(formatter, "the build time in {BUILD_DATE} cannot be read")
            }
            Self::PatchLevelUnreadable(_) => write!(
                formatter,
                "the security patch level in {SECURITY_PATCH} cannot be read"
            ),
            Self::Certificates(_) => formatter.write_str("the OTA certificates cannot be read"),
        }
    }
}

impl Error for RunningBuildError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PropertyUnreadable { source, .. } => Some(source),
            Self::PropertyMissing(_) => None,
            Self::DeviceUnreadable(source) | Self::PatchLevelUnreadable(source) => Some(source),
            Self::BuildTimeUnreadable(source) => Some(source),
            Self::Certificates(source) => Some(source),
        }
    }
}

#[cfg(test)]
#[path = "build/tests.rs"]
mod tests;
