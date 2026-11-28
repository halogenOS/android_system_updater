// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;

use release::{BuildTime, PartitionName};
use update_metadata::HeaderError;

/// Why the signed metadata does not describe the payload listed by the release.
#[derive(Debug)]
pub enum PlanFault {
    /// The metadata file has another SHA-256 or size than the release lists.
    MetadataFileDiffers,
    /// The metadata file does not start with a payload header.
    Header(HeaderError),
    /// The header, the manifest and the metadata signature do not fill the metadata file, or the
    /// header and the manifest are not as long as the release lists.
    MetadataLayout,
    /// The signed manifest cannot be decoded.
    Manifest(prost::DecodeError),
    /// The signed build time differs from the build time listed by the release.
    TimestampDiffers {
        /// The build time in the signed manifest.
        signed: Option<i64>,
        /// The build time listed by the release.
        listed: i64,
    },
    /// The signed manifest updates a partition not listed by the release.
    PartitionNotListed {
        /// The name of the partition in the signed manifest.
        partition: String,
    },
    /// The signed manifest updates a partition more than once.
    PartitionUpdatedTwice {
        /// The partition updated more than once.
        partition: PartitionName,
    },
    /// The signed version of a partition differs from the build time listed for it by the release,
    /// which the verdict compares with the running image.
    PartitionTimeDiffers {
        /// The partition whose signed version differs.
        partition: PartitionName,
        /// The version in the signed manifest.
        signed: Option<String>,
        /// The build time listed by the release.
        listed: BuildTime,
    },
    /// The signed size or hash of a partition differs from the image listed for the partition.
    PartitionInfoDiffers {
        /// The partition whose signed size or hash differs.
        partition: PartitionName,
    },
    /// An operation of the signed manifest is not a slice of its image.
    Operation {
        /// The partition of the operation.
        partition: PartitionName,
        /// The index of the operation among those of its partition.
        index: usize,
        /// Why the operation is not a slice of its image.
        fault: OperationFault,
    },
    /// The operations of a partition do not cover its whole image.
    ImageNotCovered {
        /// The partition with the image not fully covered.
        partition: PartitionName,
        /// The bytes covered by the operations.
        covered: u64,
    },
    /// The release does not list a file for a payload image.
    ImageWithoutFile {
        /// The partition without a listed file.
        partition: PartitionName,
    },
    /// The release lists a payload image not updated by the signed manifest.
    PartitionNotSigned {
        /// The partition not updated by the signed manifest.
        partition: PartitionName,
    },
    /// The signatures do not follow the data of the images as the release lists them.
    SignaturesPlace {
        /// The offset of the signatures in the signed manifest.
        offset: Option<u64>,
        /// The size of the signatures in the signed manifest.
        size: Option<u64>,
        /// The length of the data of the images.
        data_len: u64,
        /// The length of the signatures listed by the release.
        signatures_len: u64,
    },
    /// The payload adds up to another size than the release lists.
    SizeDiffers {
        /// The size of the planned payload.
        planned: u64,
        /// The size listed by the release.
        listed: u64,
    },
    /// The images make `update_engine` wait for more retries than an `int` can represent.
    RetriesBeyondInt,
}

/// Why an operation of the signed manifest is not a slice of its image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationFault {
    /// The operation does not write its data as it is.
    NotReplace,
    /// The operation does not write one extent that follows the previous operation.
    Extents,
    /// The operation does not give the length of its data.
    Length,
    /// The data of the operation does not follow the data of the previous operation.
    DataOffset,
    /// The operation does not have a SHA-256 of its data.
    Hash,
}

impl fmt::Display for OperationFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotReplace => "it is not a replace operation",
            Self::Extents => "it does not write one extent after the previous operation",
            Self::Length => "it does not give the length of its data",
            Self::DataOffset => "its data does not follow the data of the previous operation",
            Self::Hash => "it does not have a SHA-256 of its data",
        })
    }
}

impl fmt::Display for PlanFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetadataFileDiffers => {
                f.write_str("the metadata file differs from the one the release lists")
            }
            Self::Header(_) => f.write_str("the metadata file does not have a payload header"),
            Self::MetadataLayout => {
                f.write_str("the metadata file is not laid out as the release lists")
            }
            Self::Manifest(_) => f.write_str("the signed manifest cannot be decoded"),
            Self::TimestampDiffers { signed, listed } => match signed {
                Some(signed) => write!(
                    f,
                    "the signed build time {signed} differs from the listed build time {listed}"
                ),
                None => write!(
                    f,
                    "the signed manifest does not have a build time, but the release lists {listed}"
                ),
            },
            Self::PartitionNotListed { partition } => write!(
                f,
                "the signed manifest updates {partition}, which the release does not list"
            ),
            Self::PartitionUpdatedTwice { partition } => {
                write!(f, "the signed manifest updates {partition} more than once")
            }
            Self::PartitionTimeDiffers {
                partition,
                signed,
                listed,
            } => match (signed, listed.seconds()) {
                (Some(signed), listed) => write!(
                    f,
                    "the signed version {signed} of {partition} differs from its listed build \
                     time {listed}"
                ),
                (None, listed) => write!(
                    f,
                    "the signed manifest does not have a version of {partition}, the release \
                     lists the \
                     build time {listed}"
                ),
            },
            Self::PartitionInfoDiffers { partition } => write!(
                f,
                "the signed size or hash of {partition} differs from the image listed for it"
            ),
            Self::Operation {
                partition,
                index,
                fault,
            } => write!(f, "operation {index} of {partition} is not usable: {fault}"),
            Self::ImageNotCovered { partition, covered } => write!(
                f,
                "the operations of {partition} cover {covered} bytes of the image"
            ),
            Self::ImageWithoutFile { partition } => write!(
                f,
                "the release does not list a file for the image of {partition}"
            ),
            Self::PartitionNotSigned { partition } => write!(
                f,
                "the release lists {partition}, which the signed manifest does not update"
            ),
            Self::SignaturesPlace { .. } => {
                f.write_str("the signatures do not follow the data as the release lists them")
            }
            Self::SizeDiffers { planned, listed } => write!(
                f,
                "the payload adds up to {planned} bytes, but the release lists {listed}"
            ),
            Self::RetriesBeyondInt => f.write_str(
                "the images make update_engine wait for more retries than an int can represent",
            ),
        }
    }
}

impl Error for PlanFault {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Header(source) => Some(source),
            Self::Manifest(source) => Some(source),
            Self::MetadataFileDiffers
            | Self::MetadataLayout
            | Self::TimestampDiffers { .. }
            | Self::PartitionNotListed { .. }
            | Self::PartitionUpdatedTwice { .. }
            | Self::PartitionTimeDiffers { .. }
            | Self::PartitionInfoDiffers { .. }
            | Self::Operation { .. }
            | Self::ImageNotCovered { .. }
            | Self::ImageWithoutFile { .. }
            | Self::PartitionNotSigned { .. }
            | Self::SignaturesPlace { .. }
            | Self::SizeDiffers { .. }
            | Self::RetriesBeyondInt => None,
        }
    }
}
