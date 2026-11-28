// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io;

use release::{BuildTime, BuildTimeError, PartitionName, PatchLevel, ReleaseName};

/// What the verdicts read of the build that runs on the phone.
pub struct RunningBuild {
    /// The codename of the device.
    pub device: ReleaseName,
    /// The time the running build was built.
    pub built_at: BuildTime,
    /// The security patch level of the running build.
    pub security_patch: PatchLevel,
    /// The build times of the running images of the partitions.
    pub partitions: Box<dyn PartitionBuildTimes>,
    /// The certificates against which `update_engine` checks the signature of a payload.
    pub certificates: Vec<CertificateDer>,
}

/// The build times of the running images of the partitions.
pub trait PartitionBuildTimes: Send + Sync {
    /// The build time of the running image of `partition`, none when the build does not record
    /// one.
    ///
    /// # Errors
    ///
    /// Fails when the recorded build time cannot be read, or is not a build time.
    fn built_at(&self, partition: &PartitionName) -> Result<Option<BuildTime>, PartitionTimeError>;
}

impl PartitionBuildTimes for BTreeMap<PartitionName, BuildTime> {
    fn built_at(&self, partition: &PartitionName) -> Result<Option<BuildTime>, PartitionTimeError> {
        Ok(self.get(partition).copied())
    }
}

/// Why the build time of a running partition cannot be read.
#[derive(Debug)]
pub enum PartitionTimeError {
    /// The record of the build time cannot be read.
    Unreadable {
        /// The partition whose build time was read.
        partition: PartitionName,
        /// Why the read failed.
        source: io::Error,
    },
    /// The recorded build time is not a build time.
    Malformed {
        /// The partition whose build time was read.
        partition: PartitionName,
        /// Why the record is not a build time.
        source: BuildTimeError,
    },
}

impl fmt::Display for PartitionTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { partition, .. } => write!(
                f,
                "the build time of the running {partition} partition cannot be read"
            ),
            Self::Malformed { partition, .. } => write!(
                f,
                "the recorded build time of the running {partition} partition is not a build time"
            ),
        }
    }
}

impl Error for PartitionTimeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            Self::Malformed { source, .. } => Some(source),
        }
    }
}

/// The DER bytes of an X.509 certificate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateDer(pub Vec<u8>);
