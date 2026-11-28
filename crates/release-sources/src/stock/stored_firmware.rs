// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use byte_io::{ByteSource, RangeSet, SourceError, to_len};
use bytes::Bytes;
use futures::future::BoxFuture;
use image_archive::ranges_in_parts;
use release::{PartitionName, StockPackage};
use sha256::Sha256Digest;
use update_core::{FetchFailure, KeyedLocks, PoisonTolerantMutex, RetryReport, run_blocking};

use url::Url;

use crate::transfer::{RangeSink, transfer_range};
use crate::{Difference, Host, HostProblem};

/// Bytes of the firmware that are not stored yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingRange {
    /// The index of the file among the files of the firmware.
    pub file_index: usize,
    /// The missing bytes, as offsets in the file.
    pub range: Range<u64>,
}

pub(crate) struct StoredFirmware {
    folder: PathBuf,
    addresses: BTreeMap<Sha256Digest, Url>,
    stored: PoisonTolerantMutex<BTreeMap<Sha256Digest, RangeSet>>,
    /// The lock for each file, so that a round waits while another round fetches ranges of the
    /// same file.
    fetching: KeyedLocks<Sha256Digest>,
}

impl StoredFirmware {
    pub(crate) fn new(folder: PathBuf, addresses: BTreeMap<Sha256Digest, Url>) -> Self {
        Self {
            folder,
            addresses,
            stored: PoisonTolerantMutex::default(),
            fetching: KeyedLocks::default(),
        }
    }

    fn build_file_path(&self, file: &StockPackage) -> PathBuf {
        self.folder.join(format!("{}.part", file.sha256))
    }

    pub(crate) fn open_view(&self, files: &[StockPackage]) -> io::Result<StoredView> {
        fs::create_dir_all(&self.folder)?;
        let opened = files
            .iter()
            .map(|file| open_full_length(&self.build_file_path(file), file.size))
            .collect::<io::Result<_>>()?;
        Ok(StoredView {
            files: opened,
            lens: files.iter().map(|file| file.size).collect(),
            stored: self.stored.with(|stored| {
                files
                    .iter()
                    .map(|file| stored.get(&file.sha256).cloned().unwrap_or_default())
                    .collect()
            }),
        })
    }

    pub(crate) fn list_missing(
        &self,
        files: &[StockPackage],
        range: Range<u64>,
    ) -> Vec<MissingRange> {
        let lens: Vec<u64> = files.iter().map(|file| file.size).collect();
        ranges_in_parts(&lens, range)
            .flat_map(|(file_index, range)| {
                self.list_missing_in(&files[file_index], range)
                    .into_iter()
                    .map(move |range| MissingRange { file_index, range })
            })
            .collect()
    }

    fn list_missing_in(&self, file: &StockPackage, range: Range<u64>) -> Vec<Range<u64>> {
        self.stored.with(|stored| {
            stored.get(&file.sha256).map_or_else(
                || vec![range.clone()],
                |set| set.missing(range.clone()).collect(),
            )
        })
    }

    pub(crate) fn compute_missing_len<'f>(
        &self,
        files: impl IntoIterator<Item = &'f StockPackage>,
    ) -> u64 {
        files
            .into_iter()
            .flat_map(|file| self.list_missing_in(file, 0..file.size))
            .map(|missing| missing.end - missing.start)
            .sum()
    }

    pub(crate) async fn fetch_missing(
        &self,
        host: &dyn Host,
        files: &[StockPackage],
        missing: Vec<MissingRange>,
        retries: &dyn RetryReport<HostProblem>,
    ) -> Result<(), FetchFailure<HostProblem, Difference>> {
        for MissingRange { file_index, range } in missing {
            let file = &files[file_index];
            let _fetching_this_file = self.fetching.lock(file.sha256).await;
            for missing in self.list_missing_in(file, range) {
                self.fetch_range(host, file, missing, retries).await?;
            }
        }
        Ok(())
    }

    async fn fetch_range(
        &self,
        host: &dyn Host,
        file: &StockPackage,
        range: Range<u64>,
        retries: &dyn RetryReport<HostProblem>,
    ) -> Result<(), FetchFailure<HostProblem, Difference>> {
        let address = &self.addresses[&file.sha256];
        let path = self.build_file_path(file);
        let size = file.size;
        let opened = run_blocking(move || open_full_length(&path, size)).await;
        let mut sink = RangeInFile {
            file: Arc::new(opened.map_err(FetchFailure::Store)?),
            range,
            written: 0,
            len: size,
        };
        transfer_range(host, address, &mut sink, retries).await?;
        let written = sink.range.start..sink.range.start + sink.written;
        self.stored
            .with(|stored| stored.entry(file.sha256).or_default().insert(written));
        Ok(())
    }

    pub(crate) fn delete(&self, files: &[StockPackage]) -> io::Result<()> {
        for file in files {
            let _forgotten = self.stored.with(|stored| stored.remove(&file.sha256));
            byte_file::remove_if_present(&self.build_file_path(file))?;
        }
        Ok(())
    }
}

pub(crate) fn build_image_path(
    folder: &Path,
    parts: &[StockPackage],
    partition: &PartitionName,
) -> PathBuf {
    let digests: String = parts.iter().map(|part| part.sha256.to_string()).collect();
    let archive = Sha256Digest::of(digests.as_bytes());
    folder.join(format!("{archive}-{partition}.img"))
}

fn open_full_length(path: &Path, len: u64) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    if file.metadata()?.len() != len {
        file.set_len(len)?;
    }
    Ok(file)
}

pub(crate) struct StoredView {
    files: Vec<File>,
    lens: Vec<u64>,
    stored: Vec<RangeSet>,
}

impl ByteSource for StoredView {
    fn len(&self) -> u64 {
        self.lens.iter().sum()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        self.ensure_range(offset, to_len(buf.len()))?;
        let range = offset..offset + to_len(buf.len());
        let parts: Vec<_> = ranges_in_parts(&self.lens, range.clone()).collect();
        if parts
            .iter()
            .any(|(part, range)| self.stored[*part].missing(range.clone()).next().is_some())
        {
            return Err(SourceError::Absent { range });
        }
        let mut at = 0;
        for (part, range) in parts {
            let len = byte_io::clamp_len(range.end - range.start, buf.len());
            self.files[part]
                .read_exact_at(&mut buf[at..at + len], range.start)
                .map_err(SourceError::Io)?;
            at += len;
        }
        Ok(())
    }

    fn read_up_to(&self, offset: u64, len: u64) -> Result<Vec<u8>, SourceError> {
        let mut bytes =
            vec![0; byte_io::clamp_len(len.min(self.len().saturating_sub(offset)), usize::MAX)];
        self.read_at(offset, &mut bytes)?;
        Ok(bytes)
    }
}

struct RangeInFile {
    file: Arc<File>,
    range: Range<u64>,
    written: u64,
    len: u64,
}

impl RangeSink for RangeInFile {
    fn wanted(&self) -> Range<u64> {
        self.range.start + self.written..self.range.end
    }

    fn accepts_whole_file(&self) -> bool {
        true
    }

    fn restart_from_byte_0(&mut self) {
        self.range = 0..self.len;
        self.written = 0;
    }

    fn write(
        &mut self,
        bytes: Bytes,
    ) -> BoxFuture<'_, Result<(), FetchFailure<HostProblem, Difference>>> {
        let file = Arc::clone(&self.file);
        let at = self.range.start + self.written;
        Box::pin(async move {
            let len = to_len(bytes.len());
            run_blocking(move || file.write_all_at(&bytes, at))
                .await
                .map_err(FetchFailure::Store)?;
            self.written += len;
            Ok(())
        })
    }
}
