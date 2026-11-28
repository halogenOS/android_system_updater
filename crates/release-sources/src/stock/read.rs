// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{self, Write};
use std::ops::Range;
use std::rc::Rc;

use byte_file::{FileSource, PartialFile};
use byte_io::{ByteSource, READ_PIECE_LEN, SourceCursor, SourceError};
use image_archive::{ArchiveError, ImageArchive, ImageRanges};
use release::{ImagePath, PartitionName, StockPackage};
use sha256::Sha256Digest;
use stock_package::{CopyFileError, PackageError, PackageFiles, PartitionFiles};
use tokio::sync::oneshot;
use update_core::{FetchFailure, Piece, PieceSink, WriteRefused, walk_causes};

use super::stock_pieces::{ArchiveFileRead, ExtractedImage, StockPiece, StockRead};
use super::stored_firmware::{MissingRange, StoredFirmware};
use super::{Round, RoundTarget, StockProblem};
use crate::{Difference, HostProblem};

pub(super) fn read_round(
    firmware: &StoredFirmware,
    stock: &StockPiece,
    piece: &Piece,
    target: &mut RoundTarget,
) -> Result<Round, FetchFailure<HostProblem, Difference>> {
    read(firmware, stock, piece, target).or_else(|failure| match failure {
        ReadFailure::SinkRefused => Err(FetchFailure::WriteRefused),
        ReadFailure::Store(source) => Err(FetchFailure::Store(source)),
        ReadFailure::Unreadable(problem) => match find_absent_range(&problem) {
            Some(range) => Ok(Round::Missing(firmware.list_missing(&stock.files, range))),
            None => Err(FetchFailure::Differs(problem.into())),
        },
    })
}

fn find_absent_range(problem: &StockProblem) -> Option<Range<u64>> {
    walk_causes(problem).find_map(|cause| match cause.downcast_ref::<SourceError>() {
        Some(SourceError::Absent { range }) => Some(range.clone()),
        _ => None,
    })
}

fn read(
    firmware: &StoredFirmware,
    stock: &StockPiece,
    piece: &Piece,
    target: &mut RoundTarget,
) -> Result<Round, ReadFailure> {
    let view = FirmwareView::open(firmware, &stock.files).map_err(ReadFailure::Store)?;
    let mut resumed = ResumedSink {
        skipped: target.into.received(),
        into: &mut target.into,
    };
    let mut sink = WhileWanted {
        target: &mut resumed,
        wanted: &target.wanted,
    };
    match &stock.read {
        StockRead::PackageFile { partition, path } => {
            read_package_file(&view, partition, path, piece.sha256, &mut sink)
        }
        StockRead::ArchiveImage { partition } => read_archive_image(&view, partition, &mut sink),
        StockRead::ArchiveFile(file) => {
            read_archive_file(&view, file, piece.sha256, &target.wanted, &mut sink)
        }
    }
}

pub(super) struct FirmwareView<'a> {
    firmware: &'a StoredFirmware,
    files: &'a [StockPackage],
    bytes: Rc<dyn ByteSource>,
}

impl<'a> FirmwareView<'a> {
    pub(super) fn open(
        firmware: &'a StoredFirmware,
        files: &'a [StockPackage],
    ) -> io::Result<Self> {
        Ok(Self {
            firmware,
            files,
            bytes: Rc::new(firmware.open_view(files)?),
        })
    }

    fn list_missing(&self, range: Range<u64>) -> Vec<MissingRange> {
        self.firmware.list_missing(self.files, range)
    }

    fn open_cursors(&self) -> Vec<SourceCursor> {
        vec![SourceCursor::new(Rc::clone(&self.bytes))]
    }
}

fn read_package_file(
    view: &FirmwareView<'_>,
    partition: &PartitionName,
    path: &ImagePath,
    sha256: Sha256Digest,
    sink: &mut dyn Write,
) -> Result<Round, ReadFailure> {
    let mut package = PackageFiles::open(Rc::clone(&view.bytes)).map_err(wrap_package_error)?;
    let found = package
        .find_file(partition.as_str(), path.as_str())
        .map_err(wrap_package_error)?;
    let missing: Vec<_> = found
        .package_ranges()
        .iter()
        .flat_map(|range| view.list_missing(range.clone()))
        .collect();
    if !missing.is_empty() {
        return Ok(Round::Missing(missing));
    }
    let _copied_len_checked_by_the_sink = package
        .copy_found_file(&found, sha256, sink)
        .map_err(classify_copy_failure)?;
    Ok(Round::Done)
}

fn read_archive_image(
    view: &FirmwareView<'_>,
    partition: &PartitionName,
    sink: &mut dyn Write,
) -> Result<Round, ReadFailure> {
    let archive = ImageArchive::open(view.open_cursors()).map_err(wrap_archive_error)?;
    extract_image(view, &archive, partition, sink).map_err(|failure| match failure {
        ArchiveError::Write(_) => ReadFailure::SinkRefused,
        failure => wrap_archive_error(failure),
    })
}

fn read_archive_file(
    view: &FirmwareView<'_>,
    file: &ArchiveFileRead,
    sha256: Sha256Digest,
    wanted: &oneshot::Sender<()>,
    sink: &mut dyn Write,
) -> Result<Round, ReadFailure> {
    let image = &file.image;
    if let missing @ Round::Missing(_) = store_extracted_image(view, image, wanted)? {
        return Ok(missing);
    }
    let source = FileSource::open(&image.path).map_err(ReadFailure::Store)?;
    let mut image_files =
        PartitionFiles::open(image.partition.as_str(), Rc::new(source), READ_PIECE_LEN)
            .map_err(wrap_package_error)?;
    let _copied_len_checked_by_the_sink = image_files
        .copy_file(file.path.as_str(), sha256, sink)
        .map_err(classify_copy_failure)?;
    Ok(Round::Done)
}

pub(super) fn store_extracted_image(
    view: &FirmwareView<'_>,
    image: &ExtractedImage,
    wanted: &oneshot::Sender<()>,
) -> Result<Round, ReadFailure> {
    image.extracted_len.with(|extracted_len| {
        if image.path.exists() {
            Ok(Round::Done)
        } else {
            write_extracted_image(view, image, extracted_len, wanted)
        }
    })
}

fn write_extracted_image(
    view: &FirmwareView<'_>,
    image: &ExtractedImage,
    extracted_len: &mut Option<u64>,
    wanted: &oneshot::Sender<()>,
) -> Result<Round, ReadFailure> {
    let archive = ImageArchive::open(view.open_cursors()).map_err(wrap_archive_error)?;
    let len = archive
        .image_len(image.partition.as_str())
        .map_err(wrap_archive_error)?;
    *extracted_len = Some(len);
    let mut file = PartialFile::create(&image.path).map_err(ReadFailure::Store)?;
    let mut target = WhileWanted {
        target: &mut file,
        wanted,
    };
    let round =
        extract_image(view, &archive, &image.partition, &mut target).map_err(|failure| {
            match failure {
                _ if wanted.is_closed() => ReadFailure::SinkRefused,
                ArchiveError::Write(source) => ReadFailure::Store(source),
                failure => wrap_archive_error(failure),
            }
        })?;
    match round {
        Round::Done => file.commit(),
        Round::Missing(_) => file.discard(),
    }
    .map_err(ReadFailure::Store)?;
    Ok(round)
}

fn extract_image(
    view: &FirmwareView<'_>,
    archive: &ImageArchive,
    partition: &PartitionName,
    sink: &mut dyn Write,
) -> Result<Round, ArchiveError> {
    let block = match archive.image_ranges(partition.as_str())? {
        ImageRanges::FromBlockStart(walk) => walk.range(),
        ImageRanges::ToBlockEnd(search) => search.range(),
    };
    let missing = view.list_missing(block);
    if !missing.is_empty() {
        return Ok(Round::Missing(missing));
    }
    let mut progress_shown_by_the_written_bytes = |_decoded| {};
    let _extracted_len_checked_by_the_sink = archive.extract_image(
        view.open_cursors(),
        partition.as_str(),
        sink,
        &mut progress_shown_by_the_written_bytes,
    )?;
    Ok(Round::Done)
}

fn wrap_package_error(failure: PackageError) -> ReadFailure {
    ReadFailure::Unreadable(StockProblem::Package(failure))
}

fn wrap_archive_error(failure: ArchiveError) -> ReadFailure {
    ReadFailure::Unreadable(StockProblem::Archive(failure))
}

fn classify_copy_failure(failure: CopyFileError) -> ReadFailure {
    match failure {
        CopyFileError::Sink(_) => ReadFailure::SinkRefused,
        failure @ CopyFileError::Package(_) => ReadFailure::Unreadable(StockProblem::Copy(failure)),
    }
}

struct ResumedSink<'a> {
    into: &'a mut PieceSink,
    skipped: u64,
}

impl Write for ResumedSink<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let already_stored = byte_io::clamp_len(self.skipped, bytes.len());
        self.skipped -= byte_io::to_len(already_stored);
        if already_stored < bytes.len() {
            self.into
                .blocking_write(&bytes[already_stored..])
                .map_err(|WriteRefused| io::Error::from(io::ErrorKind::BrokenPipe))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct WhileWanted<'w, W> {
    target: W,
    wanted: &'w oneshot::Sender<()>,
}

impl<W: Write> Write for WhileWanted<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.wanted.is_closed() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.target.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.target.flush()
    }
}

pub(super) enum ReadFailure {
    SinkRefused,
    Store(io::Error),
    Unreadable(StockProblem),
}
