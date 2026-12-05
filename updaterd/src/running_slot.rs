// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The partitions of the running slot, opened by slotreaderd, which may open block devices that
//! updaterd may not.

use std::error::Error;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use binder::{ExceptionCode, Status, StatusCode, Strong};
use custom_runningslot::aidl::custom::runningslot::IRunningSlot::{
    BpRunningSlot, ERROR_INTERNAL, ERROR_NOT_OPENED, IRunningSlot,
};
use release::PartitionName;
use running_slot::PartitionOpener;

/// How long an open waits for servicemanager to start slotreaderd and hand out its service. The
/// pieces of the running slot come from other sources after it. libbinder gives a service as long
/// to appear in `getService`.
const LOOKUP_WAIT: Duration = Duration::from_secs(5);

/// Opens the partitions of the running slot through slotreaderd. It holds no connection between
/// two indexes, so that servicemanager ends slotreaderd once the index is done; the opened
/// descriptors stay open without it.
#[derive(Default)]
pub(crate) struct SlotReader {
    /// The lookup of the service that opens still use or that still runs. Opens at the same time
    /// share it, and an open after a lookup that never ends waits for that one instead of
    /// starting another thread.
    lookup: Mutex<Weak<Lookup>>,
}

impl SlotReader {
    /// The service of slotreaderd, which servicemanager starts when it does not run.
    fn connect(&self) -> Result<Strong<dyn IRunningSlot>, SlotReaderFailure> {
        self.join_or_start_lookup()?
            .wait(LOOKUP_WAIT)
            .ok_or(SlotReaderFailure::NotStarted(LOOKUP_WAIT))?
            .map_err(SlotReaderFailure::Unreachable)
    }

    fn join_or_start_lookup(&self) -> Result<Arc<Lookup>, SlotReaderFailure> {
        let mut running = self.lookup.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lookup) = running.upgrade() {
            return Ok(lookup);
        }
        let lookup = Arc::new(Lookup::default());
        let finished_by_thread = Arc::clone(&lookup);
        thread::Builder::new()
            .name("slot-lookup".to_owned())
            .spawn(move || {
                finished_by_thread.finish(binder::wait_for_interface::<dyn IRunningSlot>(
                    <BpRunningSlot as IRunningSlot>::get_descriptor(),
                ));
            })
            .map(drop)
            .map_err(SlotReaderFailure::LookupThread)?;
        *running = Arc::downgrade(&lookup);
        Ok(lookup)
    }
}

impl PartitionOpener for SlotReader {
    fn open(&self, partition: &PartitionName) -> io::Result<File> {
        self.connect()
            .map_err(io::Error::other)?
            .openPartition(partition.as_str())
            .map(|descriptor| File::from(OwnedFd::from(descriptor)))
            .map_err(|status| {
                if status.exception_code() != ExceptionCode::SERVICE_SPECIFIC {
                    return io::Error::other(SlotReaderFailure::Failed(status));
                }
                match status.service_specific_error() {
                    ERROR_NOT_OPENED => io::Error::from(io::ErrorKind::NotFound),
                    ERROR_INTERNAL => io::Error::other(SlotReaderFailure::Faulted(status)),
                    _ => io::Error::other(SlotReaderFailure::Failed(status)),
                }
            })
    }
}

/// What servicemanager answered to the lookup of the service of slotreaderd.
type LookupAnswer = Result<Strong<dyn IRunningSlot>, StatusCode>;

/// A lookup of the service of slotreaderd, finished by its own thread.
#[derive(Default)]
struct Lookup {
    found: Mutex<Option<LookupAnswer>>,
    finished: Condvar,
}

impl Lookup {
    fn finish(&self, found: LookupAnswer) {
        *lock(&self.found) = Some(found);
        self.finished.notify_all();
    }

    /// What the lookup found, once it finished within `bound`.
    fn wait(&self, bound: Duration) -> Option<LookupAnswer> {
        self.finished
            .wait_timeout_while(lock(&self.found), bound, |found| found.is_none())
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why slotreaderd did not answer a request with a partition or a refusal.
#[derive(Debug)]
enum SlotReaderFailure {
    /// The thread that looks up the service cannot start.
    LookupThread(io::Error),
    /// servicemanager did not hand out the service within the wait, as when slotreaderd cannot
    /// start or register it.
    NotStarted(Duration),
    /// servicemanager cannot start or reach slotreaderd.
    Unreachable(StatusCode),
    /// slotreaderd failed to open the partition for another reason than a missing or refused
    /// partition, as when the slot suffix cannot be read or the block device fails.
    Faulted(Status),
    /// The request failed with another status than an answer of slotreaderd.
    Failed(Status),
}

impl fmt::Display for SlotReaderFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LookupThread(_) => f.write_str("the lookup of slotreaderd cannot start"),
            Self::NotStarted(wait) => write!(
                f,
                "servicemanager did not hand out slotreaderd within {} seconds",
                wait.as_secs()
            ),
            Self::Unreachable(code) => write!(f, "slotreaderd cannot be reached: {code:?}"),
            Self::Faulted(_) => {
                f.write_str("slotreaderd failed to open the partition; its log has the cause")
            }
            Self::Failed(_) => f.write_str("the request to slotreaderd failed"),
        }
    }
}

impl Error for SlotReaderFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::LookupThread(source) => Some(source),
            Self::NotStarted(_) | Self::Unreachable(_) => None,
            Self::Faulted(status) | Self::Failed(status) => Some(status),
        }
    }
}
