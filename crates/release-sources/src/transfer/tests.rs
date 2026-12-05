// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::testing::{CountedRetries, HostedFile, MemoryHost, build_bytes};

const ADDRESS: &str = "https://files.example/image.img";

fn build_address() -> Url {
    Url::parse(ADDRESS).unwrap()
}

struct MemorySink {
    bytes: Vec<u8>,
    size: u64,
}

impl RangeSink for MemorySink {
    fn wanted(&self) -> Range<u64> {
        byte_io::to_len(self.bytes.len())..self.size
    }

    fn write(
        &mut self,
        bytes: Bytes,
    ) -> BoxFuture<'_, Result<(), FetchFailure<HostProblem, Difference>>> {
        self.bytes.extend_from_slice(&bytes);
        Box::pin(async { Ok(()) })
    }
}

async fn run_transfer(
    file: HostedFile,
    size: u64,
    received_before: usize,
) -> (
    Result<(), FetchFailure<HostProblem, Difference>>,
    Vec<u8>,
    Vec<u32>,
) {
    let mut sink = MemorySink {
        bytes: file.bytes[..received_before].to_vec(),
        size,
    };
    let host = MemoryHost::with([(ADDRESS, file)]);
    let retries = CountedRetries::default();
    let fetched = transfer_range(&*host, &build_address(), &mut sink, &retries).await;
    (fetched, sink.bytes, retries.tries())
}

async fn fetch(
    file: HostedFile,
    received_before: usize,
) -> (Result<(), FetchFailure<HostProblem, Difference>>, Vec<u32>) {
    let content = file.bytes.clone();
    let (fetched, received, retries) =
        run_transfer(file, byte_io::to_len(content.len()), received_before).await;
    if fetched.is_ok() {
        assert!(received == content, "the transferred bytes differ");
    }
    (fetched, retries)
}

#[tokio::test]
async fn a_file_arrives_whole() {
    let content = build_bytes(5000, 1);
    let (fetched, retries) = fetch(HostedFile::of(&content), 0).await;
    fetched.unwrap();
    assert_eq!(retries, Vec::<u32>::new());
}

#[tokio::test]
async fn a_broken_transfer_continues_after_the_bytes_that_arrived() {
    let content = build_bytes(5000, 2);
    let file = HostedFile {
        breaks_after: Some(2500),
        ..HostedFile::of(&content)
    };
    let (fetched, retries) = fetch(file, 0).await;
    fetched.unwrap();
    assert_eq!(retries, [1]);
}

#[tokio::test]
async fn a_fetch_resumes_from_an_offset() {
    let content = build_bytes(5000, 3);
    let (fetched, _) = fetch(HostedFile::of(&content), 1234).await;
    fetched.unwrap();
}

#[tokio::test]
async fn a_host_that_ignores_the_range_has_the_held_bytes_skipped() {
    let content = build_bytes(5000, 4);
    let file = HostedFile {
        ignores_range: true,
        ..HostedFile::of(&content)
    };
    let (fetched, _) = fetch(file, 1234).await;
    fetched.unwrap();
}

#[tokio::test]
async fn an_unavailable_host_is_retried_with_each_try_reported() {
    let content = build_bytes(500, 5);
    let file = HostedFile {
        unavailable: 2,
        ..HostedFile::of(&content)
    };
    let (fetched, retries) = fetch(file, 0).await;
    fetched.unwrap();
    assert_eq!(retries, [1, 2]);
}

#[tokio::test]
async fn a_missing_file_is_refused_without_retry() {
    let host = MemoryHost::with::<&str>([]);
    let mut sink = MemorySink {
        bytes: Vec::new(),
        size: 500,
    };
    let retries = CountedRetries::default();
    let fetched = transfer_range(&*host, &build_address(), &mut sink, &retries).await;
    assert!(matches!(
        fetched,
        Err(FetchFailure::Refused(HostProblem { failure, .. }))
            if failure.status() == Some(StatusCode::NOT_FOUND)
    ));
    assert_eq!(retries.tries(), Vec::<u32>::new());
}

#[tokio::test]
async fn a_file_shorter_than_listed_differs() {
    let listed = build_bytes(500, 7);
    let (fetched, _, _) = run_transfer(HostedFile::of(&listed[..300]), 500, 0).await;
    assert!(matches!(
        fetched,
        Err(FetchFailure::Differs(Difference::Host(HostDifference {
            kind: HostDifferenceKind::EndedEarly { received: 300 },
            ..
        })))
    ));
}

#[tokio::test]
async fn a_range_past_the_end_of_the_file_is_refused_as_a_range() {
    let (fetched, _, retries) = run_transfer(HostedFile::of(&build_bytes(300, 9)), 500, 300).await;
    assert!(matches!(fetched, Err(FetchFailure::RangeRefused(_))));
    assert_eq!(retries, Vec::<u32>::new());
}

#[tokio::test]
async fn a_document_longer_than_its_limit_stops_the_read() {
    let host = MemoryHost::with([(ADDRESS, HostedFile::of(&build_bytes(5000, 8)))]);
    let address = build_address();
    let request = HostRequest::file(&address);
    let read = |limit| read_document(&*host, request.clone(), limit);
    assert!(matches!(
        read(4999).await,
        Ok(Document::Longer { received }) if received > 4999
    ));
    assert!(matches!(
        read(5000).await,
        Ok(Document::Received { bytes, .. }) if bytes.len() == 5000
    ));
}
