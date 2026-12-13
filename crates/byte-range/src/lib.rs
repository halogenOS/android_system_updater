// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! The `Range` and `Content-Range` header fields of HTTP for one range of bytes, as RFC 9110
//! section 14 defines them (<https://www.rfc-editor.org/rfc/rfc9110#section-14>, checked
//! 2026-11-28). Every other form of the fields fails to parse.

#![forbid(unsafe_code)]

use std::ops::Range;

use http::HeaderValue;

/// The range unit of bytes. Its name is compared without regard to case (RFC 9110 section 14.1).
const BYTES_UNIT: &str = "bytes";

/// The `Accept-Ranges` value of a server that sends ranges of bytes (RFC 9110 section 14.3).
pub const ACCEPTED_RANGES: HeaderValue = HeaderValue::from_static(BYTES_UNIT);

/// A range of at least one byte, from its first to its last byte, as the header fields write it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ByteSpan {
    start: u64,
    end: u64,
}

impl ByteSpan {
    /// The span of `range`, none when `range` is empty.
    #[must_use]
    pub fn of(range: &Range<u64>) -> Option<Self> {
        (range.start < range.end).then_some(Self {
            start: range.start,
            end: range.end,
        })
    }

    /// The span from `first` through `last`, none when `last` is before `first` or is the last
    /// `u64`, because the end of the span would not fit in a `u64`.
    fn through(first: u64, last: u64) -> Option<Self> {
        Self::of(&(first..last.checked_add(1)?))
    }

    fn last(self) -> u64 {
        self.end - 1
    }

    /// The bytes of the span as a half-open range.
    #[must_use]
    pub fn range(self) -> Range<u64> {
        self.start..self.end
    }

    /// The `Range` field that requests the span: `bytes=first-last` (RFC 9110 section 14.2).
    #[must_use]
    pub fn build_range_field(self) -> HeaderValue {
        build_range_header_value(&format!("{BYTES_UNIT}={}-{}", self.start, self.last()))
    }

    /// The `Content-Range` field of a response that sends the span of a representation of `size`
    /// bytes: `bytes first-last/size` (RFC 9110 section 14.4).
    #[must_use]
    pub fn build_content_range_field(self, size: u64) -> HeaderValue {
        build_range_header_value(&format!(
            "{BYTES_UNIT} {}-{}/{size}",
            self.start,
            self.last()
        ))
    }

    /// The span sent by the `Content-Range` field of a 206 response, none when the field is
    /// not `bytes first-last/length` or `bytes first-last/*` with `first` at or before `last` and
    /// `last` before `length` (RFC 9110 section 14.4).
    #[must_use]
    pub fn parse_content_range(content_range: &HeaderValue) -> Option<Self> {
        Self::parse_content_range_with_length(content_range).map(|(span, _)| span)
    }

    /// The span and optional complete length sent by the `Content-Range` field of a 206 response,
    /// none when the field is not `bytes first-last/length` or `bytes first-last/*` with `first`
    /// at or before `last` and `last` before `length` (RFC 9110 section 14.4).
    #[must_use]
    pub fn parse_content_range_with_length(
        content_range: &HeaderValue,
    ) -> Option<(Self, Option<u64>)> {
        let (unit, response) = content_range.to_str().ok()?.split_once(' ')?;
        if !unit.eq_ignore_ascii_case(BYTES_UNIT) {
            return None;
        }
        let (included, length) = response.split_once('/')?;
        let (first, last) = included.split_once('-')?;
        let span = Self::through(parse_position(first)?, parse_position(last)?)?;
        let total = match length {
            "*" => None,
            length => {
                let total = parse_position(length)?;
                if span.end > total {
                    return None;
                }
                Some(total)
            }
        };
        Some((span, total))
    }
}

/// The `Content-Range` field of a 416 response for a representation of `size` bytes:
/// `bytes */size` (RFC 9110 section 14.4).
#[must_use]
pub fn build_unsatisfied_range_field(size: u64) -> HeaderValue {
    build_range_header_value(&format!("{BYTES_UNIT} */{size}"))
}

/// The bytes of a representation requested by the `Range` field of a request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestedRange {
    /// The request does not have a `Range` field.
    Whole,
    /// One range of bytes, its end moved to the end of the representation, as RFC 9110 section
    /// 14.1.2 defines the positions.
    Part(ByteSpan),
    /// The field is not exactly one `bytes=first-last` or `bytes=first-` range, or the range
    /// starts at or after the end of the representation.
    Unsatisfiable,
}

impl RequestedRange {
    /// The bytes requested by the `Range` field `field` of a representation of `size` bytes.
    #[must_use]
    pub fn of(field: Option<&HeaderValue>, size: u64) -> Self {
        let Some(field) = field else {
            return Self::Whole;
        };
        parse_span_in(field, size).map_or(Self::Unsatisfiable, Self::Part)
    }
}

fn parse_span_in(range_field: &HeaderValue, size: u64) -> Option<ByteSpan> {
    let (unit, range) = range_field.to_str().ok()?.split_once('=')?;
    if !unit.eq_ignore_ascii_case(BYTES_UNIT) {
        return None;
    }
    let (first, last) = range.split_once('-')?;
    let first = parse_position(first)?;
    let last_of_size = size.checked_sub(1)?;
    let last = match last {
        "" => last_of_size,
        last => parse_position(last)?.min(last_of_size),
    };
    ByteSpan::through(first, last)
}

/// A position is one or more decimal digits (RFC 9110 section 14.1.1). One past the largest
/// `u64` fails to parse.
fn parse_position(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn build_range_header_value(text: &str) -> HeaderValue {
    HeaderValue::from_str(text).expect("a range unit, digits and separators make a header value")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_requested_range(field: &str) -> RequestedRange {
        RequestedRange::of(Some(&HeaderValue::from_str(field).unwrap()), 100)
    }

    fn build_part_range(range: Range<u64>) -> RequestedRange {
        RequestedRange::Part(ByteSpan::of(&range).unwrap())
    }

    #[test]
    fn a_closed_range_is_asked_through_its_last_byte() {
        assert_eq!(
            parse_requested_range("bytes=10-19"),
            build_part_range(10..20)
        );
        assert_eq!(
            ByteSpan::of(&(10..20)).unwrap().build_range_field(),
            "bytes=10-19"
        );
    }

    #[test]
    fn an_open_range_runs_to_the_end() {
        assert_eq!(
            parse_requested_range("bytes=10-"),
            build_part_range(10..100)
        );
    }

    #[test]
    fn a_range_past_the_end_is_clamped_to_the_end() {
        assert_eq!(
            parse_requested_range("bytes=90-500"),
            build_part_range(90..100)
        );
    }

    #[test]
    fn the_range_unit_is_read_without_regard_to_case() {
        assert_eq!(
            parse_requested_range("Bytes=10-19"),
            build_part_range(10..20)
        );
    }

    #[test]
    fn a_range_starting_at_the_end_is_unsatisfiable() {
        assert_eq!(
            parse_requested_range("bytes=100-"),
            RequestedRange::Unsatisfiable
        );
        assert_eq!(
            RequestedRange::of(Some(&HeaderValue::from_static("bytes=0-")), 0),
            RequestedRange::Unsatisfiable
        );
    }

    #[test]
    fn every_other_range_form_is_unsatisfiable() {
        for field in [
            "bytes=-10",
            "bytes=0-1,5-6",
            "bytes=0-1,x",
            "bytes=20-10",
            "bytes=+1-2",
            "bytes= 1-2",
            "bytes=18446744073709551616-",
            "items=0-1",
        ] {
            assert_eq!(
                parse_requested_range(field),
                RequestedRange::Unsatisfiable,
                "{field}"
            );
        }
    }

    #[test]
    fn a_request_without_a_range_asks_for_the_whole_representation() {
        assert_eq!(RequestedRange::of(None, 100), RequestedRange::Whole);
    }

    #[test]
    fn an_empty_range_has_no_span() {
        assert_eq!(ByteSpan::of(&(5..5)), None);
    }

    #[test]
    fn a_content_range_reads_back_as_the_span_it_was_written_from() {
        let span = ByteSpan::of(&(90..100)).unwrap();
        let field = span.build_content_range_field(100);
        assert_eq!(field, "bytes 90-99/100");
        assert_eq!(ByteSpan::parse_content_range(&field), Some(span));
        assert_eq!(
            ByteSpan::parse_content_range(&HeaderValue::from_static("bytes 90-99/*")),
            Some(span)
        );
        assert_eq!(build_unsatisfied_range_field(100), "bytes */100");
    }

    #[test]
    fn a_content_range_of_another_form_is_not_read() {
        for field in [
            "bytes 90-100/100",
            "bytes 20-10/100",
            "bytes */100",
            "bytes 1-2",
            "bytes=1-2/100",
            "items 1-2/100",
            "bytes +1-2/100",
            "bytes 0-18446744073709551615/*",
        ] {
            assert_eq!(
                ByteSpan::parse_content_range(&HeaderValue::from_str(field).unwrap()),
                None,
                "{field}"
            );
        }
    }
}
