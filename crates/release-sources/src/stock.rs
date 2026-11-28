// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

mod read;
mod stock_pieces;
mod stored_firmware;

pub use stored_firmware::MissingRange;

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::FutureExt;
use futures::future::BoxFuture;
use image_archive::ArchiveError;
use release::{Release, StockPackage};
use sha256::Sha256Digest;
use stock_package::{CopyFileError, PackageError};
use tokio::sync::oneshot;
use update_core::{
    FetchFailure, Piece, PieceSink, PieceSource, PoisonTolerantMutex, RetryReport, run_blocking,
};

use crate::address::{AddressError, parse_address};
use crate::stock::read::read_round;
use crate::stock::stock_pieces::{ExtractedImage, StockPiece, StockUses, index_stock_pieces};
use crate::stock::stored_firmware::StoredFirmware;
use crate::{Difference, Host, HostProblem};

/// The pieces that a release uses from stock firmware. The source fetches only the ranges of
/// the firmware needed by the pieces and reads them in rounds on threads for blocking work:
/// each round reads up to the end of the stored ranges, and the source fetches the ranges
/// missing for that round before the next round. Once none of the pieces still needed by the
/// session uses a firmware file or an extracted image, the source deletes it.
pub struct StockArchives {
    host: Arc<dyn Host>,
    firmware: Arc<StoredFirmware>,
    pieces: BTreeMap<Piece, StockPiece>,
    uses: PoisonTolerantMutex<StockUses>,
}

enum Round {
    Done,
    Missing(Vec<MissingRange>),
}

impl StockArchives {
    /// The pieces of `release` in stock firmware, whose ranges are stored in `folder`.
    ///
    /// # Errors
    ///
    /// Fails when the address of a firmware file is not a URL.
    pub fn new(
        host: Arc<dyn Host>,
        folder: PathBuf,
        release: &Release,
    ) -> Result<Self, AddressError> {
        let pieces = index_stock_pieces(release, &folder);
        let addresses = pieces
            .values()
            .flat_map(|stock| stock.files.iter())
            .map(|file| Ok((file.sha256, parse_address(file.address.as_str())?)))
            .collect::<Result<BTreeMap<_, _>, AddressError>>()?;
        let mut uses = StockUses::default();
        for (piece, stock) in &pieces {
            uses.add(*piece, stock);
        }
        Ok(Self {
            host,
            firmware: Arc::new(StoredFirmware::new(folder, addresses)),
            pieces,
            uses: PoisonTolerantMutex::new(uses),
        })
    }

    async fn run_read_round(
        &self,
        piece: Piece,
        stock: &StockPiece,
        target: RoundTarget,
    ) -> (
        Result<Round, FetchFailure<HostProblem, Difference>>,
        RoundTarget,
    ) {
        let firmware = Arc::clone(&self.firmware);
        let stock = stock.clone();
        run_blocking(move || {
            let mut target = target;
            let round = read_round(&firmware, &stock, &piece, &mut target);
            (round, target)
        })
        .await
    }
}

/// Reads rounds with `round` until one is done, passing each round the `target` returned by the
/// round before, and fetches with `fetch_missing` the ranges missing for a round. When a round
/// again does not find the ranges fetched for it in the store, the loop ends, because it would
/// otherwise fetch those ranges forever.
async fn read_rounds<T, R, F>(
    mut target: T,
    mut round: impl FnMut(T) -> R,
    mut fetch_missing: impl FnMut(Vec<MissingRange>) -> F,
) -> Result<(), FetchFailure<HostProblem, Difference>>
where
    R: Future<Output = (Result<Round, FetchFailure<HostProblem, Difference>>, T)>,
    F: Future<Output = Result<(), FetchFailure<HostProblem, Difference>>>,
{
    let mut fetched: Option<Vec<MissingRange>> = None;
    loop {
        let (read, returned) = round(target).await;
        target = returned;
        match read? {
            Round::Done => return Ok(()),
            Round::Missing(ranges) if fetched.as_ref() == Some(&ranges) => {
                return Err(FetchFailure::Differs(
                    StockProblem::StillMissing { ranges }.into(),
                ));
            }
            Round::Missing(missing) => {
                fetch_missing(missing.clone()).await?;
                fetched = Some(missing);
            }
        }
    }
}

impl PieceSource<HostProblem, Difference> for StockArchives {
    fn holds(&self, piece: &Piece) -> bool {
        self.pieces.contains_key(piece)
    }

    fn fetch<'a>(
        &'a self,
        piece: &'a Piece,
        into: PieceSink,
        retries: &'a dyn RetryReport<HostProblem>,
    ) -> BoxFuture<'a, Result<(), FetchFailure<HostProblem, Difference>>> {
        async move {
            let stock = self
                .pieces
                .get(piece)
                .ok_or_else(|| FetchFailure::Differs(StockProblem::NotStock.into()))?;
            self.uses.with(|uses| uses.add(*piece, stock));
            let (wanted, _fetch_wants_the_round) = oneshot::channel::<()>();
            read_rounds(
                RoundTarget { into, wanted },
                |target| self.run_read_round(*piece, stock, target),
                |missing| {
                    self.firmware
                        .fetch_missing(&*self.host, &stock.files, missing, retries)
                },
            )
            .await
        }
        .boxed()
    }

    fn compute_scratch_needed(&self, pieces: &[Piece]) -> u64 {
        let stocks: Vec<&StockPiece> = pieces
            .iter()
            .filter_map(|piece| self.pieces.get(piece))
            .collect();
        let files: BTreeMap<Sha256Digest, &StockPackage> = stocks
            .iter()
            .flat_map(|stock| stock.files.iter())
            .map(|file| (file.sha256, file))
            .collect();
        let images: BTreeMap<&Path, &ExtractedImage> = stocks
            .iter()
            .filter_map(|stock| stock.extracted_image())
            .map(|image| (image.path.as_path(), image))
            .collect();
        let images_len: u64 = images
            .into_values()
            .filter(|image| !image.path.exists())
            .filter_map(|image| image.extracted_len.with(|len| *len))
            .sum();
        self.firmware.compute_missing_len(files.into_values()) + images_len
    }

    fn delete_files_of_passed_piece(&self, piece: &Piece) -> io::Result<()> {
        let Some(stock) = self.pieces.get(piece) else {
            return Ok(());
        };
        let (files, image) = self.uses.with(|uses| uses.remove(piece, stock));
        self.firmware.delete(&files)?;
        image.map_or(Ok(()), |image| byte_file::remove_if_present(&image.path))
    }
}

struct RoundTarget {
    into: PieceSink,
    wanted: oneshot::Sender<()>,
}

/// Why the bytes of a stock firmware cannot be read.
#[derive(Debug)]
pub enum StockProblem {
    /// The stock OTA package cannot be read.
    Package(PackageError),
    /// The file cannot be copied from the stock firmware.
    Copy(CopyFileError),
    /// The stock image archive cannot be read.
    Archive(ArchiveError),
    /// The piece does not come from stock firmware.
    NotStock,
    /// Ranges of the firmware are still not stored after they were fetched.
    StillMissing {
        /// The bytes still missing after the fetch.
        ranges: Vec<MissingRange>,
    },
}

impl fmt::Display for StockProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Package(_) => "the stock OTA package cannot be read",
            Self::Copy(_) => "the file cannot be copied from the stock firmware",
            Self::Archive(_) => "the stock image archive cannot be read",
            Self::NotStock => "the piece does not come from stock firmware",
            Self::StillMissing { .. } => {
                "a range of the stock firmware is still not stored after it was fetched"
            }
        })
    }
}

impl Error for StockProblem {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Package(source) => Some(source),
            Self::Copy(source) => Some(source),
            Self::Archive(source) => Some(source),
            Self::NotStock | Self::StillMissing { .. } => None,
        }
    }
}

#[cfg(test)]
#[path = "stock/tests.rs"]
mod tests;
