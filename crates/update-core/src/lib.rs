// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! What updaterd judges and does with a release, without the network and without Android: which
//! release a phone is offered, the plan of its payload, and the stream of the payload from the
//! pieces that sources fetch into a store.

#![forbid(unsafe_code)]

mod care_map;
mod causes;
mod channel;
mod check;
mod check_progress;
mod download;
mod download_retries;
mod failure;
#[cfg(any(test, feature = "testing"))]
pub mod fake_build;
mod feed;
mod fetch;
mod keyed_locks;
mod offered;
mod piece;
mod plan;
mod poison_tolerant_mutex;
mod running_build;
mod session;
mod source;
mod stock_host;
mod store;
mod stream;
#[cfg(any(test, feature = "testing"))]
pub mod test_pieces;
#[cfg(test)]
mod testing;
mod verdict;
mod window;
mod work;

pub use care_map::care_map;
pub use causes::{join_causes, walk_causes};
pub use channel::{Channel, UnknownChannel};
pub use check::{
    CheckOutcome, JudgedRelease, OpenRefusal, ReadFailure, check, read_offered_release,
};
pub use check_progress::CheckProgress;
pub use download::DownloadProgress;
pub use download_retries::DEFAULT_DOWNLOAD_RETRIES;
pub use failure::{PieceFailure, SessionFailure};
pub use feed::{FeedBound, FeedFailure, PublishedRelease, ReleaseFeed};
pub use keyed_locks::KeyedLocks;
pub use offered::OfferedRelease;
pub use piece::{
    Piece, compute_download_size, compute_needed_download_size, compute_stock_firmware_hosts,
    try_needed_stock_firmware_hosts,
};
pub use plan::{OperationFault, PlanFault};
pub use poison_tolerant_mutex::PoisonTolerantMutex;
pub use running_build::{CertificateDer, PartitionBuildTimes, PartitionTimeError, RunningBuild};
pub use session::{PayloadFacts, Session, SessionListener, SessionRun};
pub use source::{FetchFailure, PieceSink, PieceSource, RetryReport};
pub use stock_host::StockHost;
pub use store::{PieceMismatch, PieceStore, WriteRefused};
pub use stream::{RangeOut, StreamStop};
pub use verdict::{InvalidRelease, NotOffered, Reading, ReleaseSummary, Verdict};
pub use work::run_blocking;
