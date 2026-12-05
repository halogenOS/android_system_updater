// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! slotreaderd opens the partitions of the slot from which the phone booted, read-only, and
//! hands their descriptors to updaterd, which reads from them the pieces of a release that the
//! running slot holds. servicemanager starts it when updaterd requests its service, and it ends
//! once updaterd has stopped using the service. It runs as root without any capability, so the
//! owner permission of the block devices lets it open them, and the security policy limits
//! which ones.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use binder::{
    BinderFeatures, ExceptionCode, Interface, ParcelFileDescriptor, ProcessState, Status,
};
use custom_runningslot::aidl::custom::runningslot::IRunningSlot::{
    BnRunningSlot, BpRunningSlot, ERROR_INTERNAL, ERROR_NOT_OPENED, IRunningSlot,
};
use log::LevelFilter;
use release::{InvalidText, PartitionName};
use rustutils::android::system_properties::{self, PropertyWatcherError};

/// The suffix of the partitions of the slot from which the phone booted, as the bootloader
/// passes it.
const SLOT_SUFFIX: &str = "ro.boot.slot_suffix";

/// The folder of the block devices of dynamic partitions, by name with slot suffix.
const MAPPER_FOLDER: &str = "/dev/block/mapper";

/// The folder of the block devices of physical partitions, by name with slot suffix.
const BY_NAME_FOLDER: &str = "/dev/block/by-name";

fn main() -> ExitCode {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("slotreaderd")
            .with_max_level(LevelFilter::Info),
    );
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(status) => {
            log::error!("slotreaderd cannot register its service: {status:?}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), binder::StatusCode> {
    let binder = BnRunningSlot::new_binder(RunningSlotService, BinderFeatures::default());
    binder::register_lazy_service(
        <BpRunningSlot as IRunningSlot>::get_descriptor(),
        binder.as_binder(),
    )?;
    ProcessState::start_thread_pool();
    ProcessState::join_thread_pool();
    Ok(())
}

struct RunningSlotService;

impl Interface for RunningSlotService {}

impl IRunningSlot for RunningSlotService {
    fn openPartition(&self, partition: &str) -> binder::Result<ParcelFileDescriptor> {
        let partition: PartitionName = partition.parse().map_err(|_not_a_partition_name| {
            Status::new_exception(ExceptionCode::ILLEGAL_ARGUMENT, None)
        })?;
        open_running_partition(&partition)
            .map(ParcelFileDescriptor::new)
            .map_err(|failure| {
                if failure.is_refusal() {
                    log::warn!(
                        "the {partition} partition of the running slot is not opened: {failure}"
                    );
                    Status::new_service_specific_error(ERROR_NOT_OPENED, None)
                } else {
                    log::error!(
                        "the {partition} partition of the running slot cannot be opened: {failure}"
                    );
                    Status::new_service_specific_error(ERROR_INTERNAL, None)
                }
            })
    }
}

/// Opens the block device of `partition` in the running slot, read-only: the device-mapper
/// device when the partition is dynamic, the physical partition otherwise.
fn open_running_partition(partition: &PartitionName) -> Result<File, OpenFailure> {
    let slot_suffix = system_properties::read(SLOT_SUFFIX)
        .map_err(OpenFailure::SlotSuffixUnreadable)?
        .filter(|suffix| !suffix.is_empty())
        .ok_or(OpenFailure::NotSlotted)?;
    let device: PartitionName = format!("{partition}{slot_suffix}")
        .parse()
        .map_err(OpenFailure::SlotSuffixInvalid)?;
    let mapped = Path::new(MAPPER_FOLDER).join(device.as_str());
    let path = if mapped.exists() {
        mapped
    } else {
        Path::new(BY_NAME_FOLDER).join(device.as_str())
    };
    File::open(&path).map_err(|error| OpenFailure::Open { path, error })
}

/// Why slotreaderd does not open a partition of the running slot.
#[derive(Debug)]
enum OpenFailure {
    /// The slot suffix cannot be read.
    SlotSuffixUnreadable(PropertyWatcherError),
    /// The phone has no slots, so updaterd has no running slot to read.
    NotSlotted,
    /// The slot suffix makes a name that is no partition name, which would lead out of the
    /// folders of the block devices.
    SlotSuffixInvalid(InvalidText),
    /// The block device cannot be opened, as when the partition does not exist.
    Open { path: PathBuf, error: io::Error },
}

impl OpenFailure {
    /// Whether the partition is missing or refused to slotreaderd, rather than slotreaderd
    /// failing. A missing and a refused partition are both refusals, so that a refusal does not
    /// tell whether a hidden partition exists.
    fn is_refusal(&self) -> bool {
        match self {
            Self::NotSlotted => true,
            Self::Open { error, .. } => matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ),
            Self::SlotSuffixUnreadable(_) | Self::SlotSuffixInvalid(_) => false,
        }
    }
}

impl fmt::Display for OpenFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlotSuffixUnreadable(error) => write!(f, "{SLOT_SUFFIX} cannot be read: {error}"),
            Self::NotSlotted => write!(f, "{SLOT_SUFFIX} is not set, so the phone has no slots"),
            Self::SlotSuffixInvalid(invalid) => write!(f, "{SLOT_SUFFIX} is invalid: {invalid}"),
            Self::Open { path, error } => write!(f, "{} cannot be opened: {error}", path.display()),
        }
    }
}
