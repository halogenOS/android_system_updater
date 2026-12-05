// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The bytes of a range of the payload, operation by operation. Every operation is checked
//! against the hash of the signed manifest before its first byte goes out.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io::{self, Write};
use std::ops::Range;
use std::pin::pin;
use std::rc::Rc;

use byte_file::FileSource;
use byte_io::{ByteSource, clamp_len};
use futures::SinkExt;
use futures::channel::oneshot;
use futures::executor::block_on;
use futures::future::{self, Either};
use image_build::build_stored_image;
use release::BuiltImage;

use crate::fetch::Restarts;
use crate::piece::ImageInput;
use crate::plan::{PlannedImage, Segment};
use crate::session::Prepared;
use crate::window::{ImageRequest, RequestEnd, Through, UnusableRead, WindowMessage, WindowReply};
use crate::{Piece, Session, SessionFailure, walk_causes};

/// Why a stream ended before the end of its range. `E` is the failure of the receiver of the
/// bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamStop<E> {
    /// The receiver of the bytes failed.
    Out(E),
    /// The session has not planned the payload yet.
    NotReady,
    /// A newer stream moved the window past the bytes of this one, or requested the same image.
    Superseded,
    /// The session failed and reported why to the listener.
    SessionFailed,
    /// The session is closed.
    SessionClosed,
}

impl<E> fmt::Display for StreamStop<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Out(_) => "the receiver of the bytes failed",
            Self::NotReady => "the payload is not planned yet",
            Self::Superseded => "a newer request moved the window past these bytes",
            Self::SessionFailed => "the session failed",
            Self::SessionClosed => "the session is closed",
        })
    }
}

impl<E: Error + 'static> Error for StreamStop<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Out(source) => Some(source),
            Self::NotReady | Self::Superseded | Self::SessionFailed | Self::SessionClosed => None,
        }
    }
}

/// Where a stream sends the bytes of its range.
pub trait RangeOut {
    /// Why the receiver cannot receive more bytes.
    type Failure: Clone + fmt::Debug + Send + Sync + 'static;

    /// Sends `bytes` after the bytes sent before. It blocks.
    ///
    /// # Errors
    ///
    /// Fails once the receiver cannot receive more bytes.
    fn send(&mut self, bytes: Vec<u8>) -> Result<(), Self::Failure>;

    /// Ends once the receiver cannot receive more bytes, with the reason.
    fn wait_until_left(&self) -> impl Future<Output = Self::Failure>;
}

impl<P: Send + Sync + 'static, D: Send + Sync + 'static> Session<P, D> {
    /// Sends the bytes of `range` of the payload to `out`, waiting for pieces as they arrive. It
    /// blocks, so it runs on a thread of its own.
    ///
    /// # Errors
    ///
    /// Stops when `out` fails, before the session is ready, when a newer stream supersedes this
    /// one, and when the session fails or closes.
    pub fn write_range<O: RangeOut>(
        &self,
        range: Range<u64>,
        out: &mut O,
    ) -> Result<(), StreamStop<O::Failure>> {
        let prepared = self.shared.prepared.get().ok_or(StreamStop::NotReady)?;
        let plan = &prepared.plan;
        let mut offset = range.start;
        while offset < range.end {
            offset = match plan.segment_at(offset) {
                Segment::Metadata => {
                    self.wait(0, Through::Nothing, out)?;
                    let end = range.end.min(plan.metadata_len());
                    send_slice(&prepared.metadata, 0, offset..end, out).map_err(StreamStop::Out)?;
                    end
                }
                Segment::Image(index) => {
                    self.write_image(prepared, index, offset..range.end, out)?
                }
                Segment::Signatures => {
                    send_slice(
                        plan.signatures(),
                        plan.signatures_start(),
                        offset..range.end,
                        out,
                    )
                    .map_err(StreamStop::Out)?;
                    range.end
                }
            };
        }
        Ok(())
    }

    fn write_image<O: RangeOut>(
        &self,
        prepared: &Prepared,
        index: usize,
        range: Range<u64>,
        out: &mut O,
    ) -> Result<u64, StreamStop<O::Failure>> {
        let image = &prepared.plan.images()[index];
        let part = ImageRange {
            image,
            index,
            first_operation: image.operation_at(range.start - image.start),
            range,
        };
        match &image.input {
            ImageInput::Streamed(piece) | ImageInput::Waited(piece) => {
                self.write_read(&part, *piece, out)?;
            }
            ImageInput::Built { image: built, .. } => {
                self.wait(index, Through::Whole, out)?;
                self.write_built(&part, built, out)?;
            }
        }
        Ok(part.range.end.min(image.end()))
    }

    fn write_read<O: RangeOut>(
        &self,
        part: &ImageRange<'_>,
        piece: Piece,
        out: &mut O,
    ) -> Result<(), StreamStop<O::Failure>> {
        let ImageRange {
            image,
            index,
            first_operation: first,
            ref range,
        } = *part;
        for (operation_index, operation) in (first..).zip(&image.operations[first..]) {
            if image.start_of(operation) >= range.end {
                break;
            }
            let mut restarts = self.wait_for_bytes(index, operation.end(), out)?;
            let bytes = loop {
                let stored = self
                    .shared
                    .context
                    .store
                    .holds(&piece)
                    .map_err(|source| self.fail_unreadable(piece, source))?;
                match self.read_operation(image, piece, operation_index) {
                    Ok(bytes) if operation.matches(&bytes) => break bytes,
                    Ok(_) if stored => {
                        return Err(self.fail_operation_differs(image, operation_index));
                    }
                    Err(source) if stored => return Err(self.fail_unreadable(piece, source)),
                    _arriving_bytes_may_change => {
                        restarts = self.ask(out, |reply| {
                            WindowMessage::Unusable(UnusableRead {
                                image: index,
                                piece,
                                operation: operation.offset..operation.end(),
                                restarts,
                                reply,
                            })
                        })?;
                    }
                }
            };
            send_slice(&bytes, image.start_of(operation), range.clone(), out)
                .map_err(StreamStop::Out)?;
        }
        Ok(())
    }

    fn read_operation(
        &self,
        image: &PlannedImage,
        piece: Piece,
        operation: usize,
    ) -> io::Result<Vec<u8>> {
        let planned = &image.operations[operation];
        self.shared
            .context
            .store
            .read_exactly(&piece.sha256, planned.offset, planned.len)
    }

    fn write_built<O: RangeOut>(
        &self,
        part: &ImageRange<'_>,
        built: &BuiltImage,
        out: &mut O,
    ) -> Result<(), StreamStop<O::Failure>> {
        let ImageRange {
            image,
            first_operation: first,
            ref range,
            ..
        } = *part;
        let files = image
            .input
            .pieces()
            .iter()
            .map(|piece| {
                let opened: Rc<dyn ByteSource> = Rc::new(self.open_piece(*piece)?);
                Ok((piece.sha256, opened))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut cutter = OperationCutter {
            image,
            next: first,
            bytes: Vec::new(),
            range: range.clone(),
            out,
        };
        let start = image.operations[first].offset;
        let made = build_stored_image(start, built, &files, &mut cutter, &mut |_made_up_to| {});
        let Err(source) = made else {
            return Ok(());
        };
        let stop =
            walk_causes(&source).find_map(|cause| cause.downcast_ref::<CutterStop<O::Failure>>());
        match stop {
            Some(CutterStop::RangeSent) => Ok(()),
            Some(CutterStop::Out(failure)) => Err(StreamStop::Out(failure.clone())),
            Some(CutterStop::Differs(operation)) => {
                Err(self.fail_operation_differs(image, *operation))
            }
            None => Err(self.fail(SessionFailure::Build {
                partition: image.partition.clone(),
                source,
            })),
        }
    }

    fn open_piece<E>(&self, piece: Piece) -> Result<FileSource, StreamStop<E>> {
        self.shared
            .context
            .store
            .open_piece(&piece.sha256)
            .map_err(|source| self.fail_unreadable(piece, source))
    }

    fn fail_operation_differs<E>(&self, image: &PlannedImage, operation: usize) -> StreamStop<E> {
        self.fail(SessionFailure::OperationDiffers {
            partition: image.partition.clone(),
            operation,
        })
    }

    fn fail_unreadable<E>(&self, piece: Piece, source: io::Error) -> StreamStop<E> {
        self.fail(SessionFailure::PieceUnreadable { piece, source })
    }

    fn fail<E>(&self, failure: SessionFailure<P, D>) -> StreamStop<E> {
        match block_on(
            self.shared
                .requests
                .clone()
                .send(WindowMessage::Fail(failure)),
        ) {
            Ok(()) => StreamStop::SessionFailed,
            Err(_window_gone) => StreamStop::SessionClosed,
        }
    }

    fn wait<O: RangeOut>(
        &self,
        image: usize,
        through: Through,
        out: &O,
    ) -> Result<(), StreamStop<O::Failure>> {
        self.want(image, through, out)
            .map(|_restarts_read_only_by_byte_waits| ())
    }

    fn wait_for_bytes<O: RangeOut>(
        &self,
        image: usize,
        end: u64,
        out: &O,
    ) -> Result<Option<Restarts>, StreamStop<O::Failure>> {
        self.want(image, Through::Bytes(end), out)
    }

    fn want<O: RangeOut>(
        &self,
        image: usize,
        through: Through,
        out: &O,
    ) -> Result<Option<Restarts>, StreamStop<O::Failure>> {
        self.ask(out, |reply| {
            WindowMessage::Want(ImageRequest {
                image,
                through,
                reply,
            })
        })
    }

    fn ask<O: RangeOut>(
        &self,
        out: &O,
        message: impl FnOnce(WindowReply) -> WindowMessage<P, D>,
    ) -> Result<Option<Restarts>, StreamStop<O::Failure>> {
        let (reply, answer) = oneshot::channel();
        block_on(async {
            self.shared
                .requests
                .clone()
                .send(message(reply))
                .await
                .map_err(|_window_gone| StreamStop::SessionClosed)?;
            match future::select(answer, pin!(out.wait_until_left())).await {
                Either::Left((Ok(Ok(restarts)), _)) => Ok(restarts),
                Either::Left((Ok(Err(RequestEnd::Superseded)), _)) => Err(StreamStop::Superseded),
                Either::Left((Ok(Err(RequestEnd::SessionFailed)), _)) => {
                    Err(StreamStop::SessionFailed)
                }
                Either::Left((Err(oneshot::Canceled), _)) => Err(StreamStop::SessionClosed),
                Either::Right((left, _)) => Err(StreamStop::Out(left)),
            }
        })
    }
}

struct ImageRange<'a> {
    image: &'a PlannedImage,
    index: usize,
    first_operation: usize,
    range: Range<u64>,
}

fn send_slice<O: RangeOut>(
    bytes: &[u8],
    start: u64,
    range: Range<u64>,
    out: &mut O,
) -> Result<(), O::Failure> {
    let from = clamp_len(range.start.saturating_sub(start), bytes.len());
    let to = clamp_len(range.end.saturating_sub(start), bytes.len());
    if from >= to {
        return Ok(());
    }
    out.send(bytes[from..to].to_vec())
}

#[derive(Debug)]
enum CutterStop<E> {
    RangeSent,
    Out(E),
    Differs(usize),
}

impl<E> fmt::Display for CutterStop<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RangeSent => f.write_str("the stream has sent its whole range"),
            Self::Out(_) => f.write_str("the receiver of the bytes failed"),
            Self::Differs(operation) => {
                write!(f, "operation {operation} differs from the signed hash")
            }
        }
    }
}

impl<E: fmt::Debug> Error for CutterStop<E> {}

struct OperationCutter<'a, O: RangeOut> {
    image: &'a PlannedImage,
    next: usize,
    bytes: Vec<u8>,
    range: Range<u64>,
    out: &'a mut O,
}

impl<O: RangeOut> OperationCutter<'_, O> {
    fn send_whole_operations(&mut self) -> Result<(), CutterStop<O::Failure>> {
        while let Some(operation) = self.image.operations.get(self.next) {
            let len = clamp_len(operation.len, usize::MAX);
            if self.bytes.len() < len {
                return Ok(());
            }
            let rest = self.bytes.split_off(len);
            let bytes = std::mem::replace(&mut self.bytes, rest);
            if !operation.matches(&bytes) {
                return Err(CutterStop::Differs(self.next));
            }
            let start = self.image.start_of(operation);
            send_slice(&bytes, start, self.range.clone(), self.out).map_err(CutterStop::Out)?;
            self.next += 1;
            if start + operation.len >= self.range.end {
                return Err(CutterStop::RangeSent);
            }
        }
        Ok(())
    }
}

impl<O: RangeOut> Write for OperationCutter<'_, O> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        self.send_whole_operations().map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "stream/tests.rs"]
mod tests;
