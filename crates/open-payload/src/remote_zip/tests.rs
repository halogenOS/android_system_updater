// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{Cursor, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use byte_range::{ByteSpan, RequestedRange};
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::{FutureExt, stream};
use http::header::{AUTHORIZATION, CONTENT_RANGE, ETAG, RANGE};
use http::{HeaderMap, HeaderValue, Request, StatusCode};
use http_body_util::{BodyExt, Empty};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use payload_server::PayloadServer;
use release_sources::{Host, HostRequest, HostResponse, RequestFailure};
use sha256::Sha256Digest;
use tempfile::TempDir;
use tokio::runtime::Builder;
use tokio::sync::Notify;
use transfer_retry::TransferFailure;
use update_core::DownloadProgress;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::*;
use crate::care_map_file::read_care_map_in;

const REMOTE_URL: &str = "https://ota.example.com/d/secret-token/update.zip";
const CARE_MAP: &[u8] = b"system\n0,16\n";

fn build_ota_zip(payload: &[u8], care_map: Option<&[u8]>) -> (Vec<u8>, Sha256Digest, Sha256Digest) {
    let file_hash = Sha256Digest::of(payload);
    let metadata_hash = Sha256Digest::of(b"remote-ota-metadata");
    let properties = format!(
        "FILE_HASH={}\nFILE_SIZE={}\nMETADATA_HASH={}\nMETADATA_SIZE=16\n",
        STANDARD.encode(file_hash.as_bytes()),
        payload.len(),
        STANDARD.encode(metadata_hash.as_bytes()),
    );
    let metadata =
        "ota-type=AB\npre-device=panther\npost-build=vendor/test/1\npost-timestamp=1760000000\n";
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        writer
            .start_file(
                "payload.bin",
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(payload).unwrap();
        writer
            .start_file(
                "payload_properties.txt",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(properties.as_bytes()).unwrap();
        writer
            .start_file(
                "META-INF/com/android/metadata",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(metadata.as_bytes()).unwrap();
        if let Some(care_map) = care_map {
            writer
                .start_file(
                    "care_map.pb",
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .unwrap();
            writer.write_all(care_map).unwrap();
        }
        let _finished = writer.finish().unwrap();
    }
    (cursor.into_inner(), file_hash, metadata_hash)
}

#[derive(Debug)]
enum Heard {
    Ready(PayloadLocation),
    Retrying(u32),
    Progress(DownloadProgress),
    Failed(Problem),
}

struct RecordingListener(mpsc::Sender<Heard>);

impl PayloadListener for RecordingListener {
    fn on_ready(&self, location: &PayloadLocation) {
        let _closed = self.0.send(Heard::Ready(location.clone()));
    }

    fn on_retrying(&self, _problem: &Problem, failed_tries: u32) {
        let _closed = self.0.send(Heard::Retrying(failed_tries));
    }

    fn on_progress(&self, progress: DownloadProgress) {
        let _closed = self.0.send(Heard::Progress(progress));
    }

    fn on_failed(&self, problem: &Problem) {
        let _closed = self.0.send(Heard::Failed(clone_problem_for_test(problem)));
    }
}

fn clone_problem_for_test(problem: &Problem) -> Problem {
    match problem {
        Problem::HostDiffers(fault) => Problem::HostDiffers(HostFault {
            address: fault.address.clone(),
            answer: fault.answer,
        }),
        Problem::Unreachable(fault) => Problem::Unreachable(HostFault {
            address: fault.address.clone(),
            answer: fault.answer,
        }),
        Problem::Refused(fault) => Problem::Refused(HostFault {
            address: fault.address.clone(),
            answer: fault.answer,
        }),
        Problem::ReleaseInvalid(invalid) => Problem::ReleaseInvalid(*invalid),
        Problem::LocalFault(fault) => Problem::LocalFault(*fault),
        _ => Problem::LocalFault(LocalFault::ServingFails),
    }
}

struct ScriptedRangeHost {
    zip_bytes: Arc<Vec<u8>>,
    etag: Arc<Mutex<Option<String>>>,
    etag_sequence: Arc<Mutex<std::collections::VecDeque<Option<String>>>>,
    reported_total_override: Arc<Mutex<Option<u64>>>,
    max_chunk_bytes: Arc<Mutex<Option<u64>>>,
    faults_armed: Arc<AtomicBool>,
    drop_once_after_bytes: Option<usize>,
    dropped_once: Arc<AtomicBool>,
    stall_after_first_chunk: Option<Arc<Notify>>,
    stream_dropped: Arc<AtomicBool>,
}

impl ScriptedRangeHost {
    fn new(zip_bytes: Vec<u8>) -> Self {
        Self {
            zip_bytes: Arc::new(zip_bytes),
            etag: Arc::new(Mutex::new(Some("\"v1\"".to_owned()))),
            etag_sequence: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            reported_total_override: Arc::new(Mutex::new(None)),
            max_chunk_bytes: Arc::new(Mutex::new(None)),
            faults_armed: Arc::new(AtomicBool::new(false)),
            drop_once_after_bytes: None,
            dropped_once: Arc::new(AtomicBool::new(false)),
            stall_after_first_chunk: None,
            stream_dropped: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct DropSignal(Arc<AtomicBool>);

impl Drop for DropSignal {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Host for ScriptedRangeHost {
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        let zip_bytes = Arc::clone(&self.zip_bytes);
        let etag = self.etag.lock().unwrap().clone();
        let etag_sequence = Arc::clone(&self.etag_sequence);
        let reported_total_override = *self.reported_total_override.lock().unwrap();
        let max_chunk_bytes = *self.max_chunk_bytes.lock().unwrap();
        let faults_armed = Arc::clone(&self.faults_armed);
        let drop_once_after = self.drop_once_after_bytes;
        let dropped_once = Arc::clone(&self.dropped_once);
        let stall = self.stall_after_first_chunk.clone();
        let stream_dropped = Arc::clone(&self.stream_dropped);
        async move {
            let total = u64::try_from(zip_bytes.len()).unwrap();
            let reported_total = reported_total_override.unwrap_or(total);
            let mut headers = HeaderMap::new();
            let active_etag = if faults_armed.load(Ordering::SeqCst) {
                etag_sequence.lock().unwrap().pop_front().unwrap_or(etag)
            } else {
                etag
            };
            if let Some(tag) = active_etag {
                let _previous = headers.insert(ETAG, HeaderValue::from_str(&tag).unwrap());
            }
            let range_header = request
                .range
                .as_ref()
                .and_then(ByteSpan::of)
                .map(ByteSpan::build_range_field);
            let RequestedRange::Part(span) = RequestedRange::of(range_header.as_ref(), total)
            else {
                return Ok(HostResponse {
                    status: StatusCode::RANGE_NOT_SATISFIABLE,
                    headers,
                    body: stream::empty().boxed(),
                });
            };
            let full_range = span.range();
            let capped_end = if faults_armed.load(Ordering::SeqCst)
                && let Some(max_chunk) = max_chunk_bytes
            {
                full_range
                    .end
                    .min(full_range.start.saturating_add(max_chunk))
            } else {
                full_range.end
            };
            let sent_span = ByteSpan::of(&(full_range.start..capped_end)).unwrap();
            let _previous = headers.insert(
                CONTENT_RANGE,
                sent_span.build_content_range_field(reported_total),
            );
            let range = sent_span.range();
            let start = usize::try_from(range.start).unwrap();
            let end = usize::try_from(range.end).unwrap();
            let slice = zip_bytes[start..end].to_vec();

            if faults_armed.load(Ordering::SeqCst) {
                if let Some(stall_notify) = stall {
                    let guard = DropSignal(stream_dropped);
                    let first = Bytes::from(slice[..slice.len().min(64)].to_vec());
                    let body =
                        stream::unfold(Some((first, stall_notify, guard)), |state| async move {
                            let (chunk, notify, guard) = state?;
                            if !chunk.is_empty() {
                                return Some((Ok(chunk), Some((Bytes::new(), notify, guard))));
                            }
                            notify.notified().await;
                            drop(guard);
                            None
                        })
                        .boxed();
                    return Ok(HostResponse {
                        status: StatusCode::PARTIAL_CONTENT,
                        headers,
                        body,
                    });
                }
                if let Some(split_at) = drop_once_after
                    && !dropped_once.swap(true, Ordering::SeqCst)
                {
                    let part = Bytes::from(slice[..split_at.min(slice.len())].to_vec());
                    let body = stream::iter([Ok(part), Err(TransferFailure::Connection)]).boxed();
                    return Ok(HostResponse {
                        status: StatusCode::PARTIAL_CONTENT,
                        headers,
                        body,
                    });
                }
            }

            Ok(HostResponse {
                status: StatusCode::PARTIAL_CONTENT,
                headers,
                body: stream::once(async move { Ok(Bytes::from(slice)) }).boxed(),
            })
        }
        .boxed()
    }
}

fn open_test_remote(
    runtime: &tokio::runtime::Runtime,
    server: &Arc<PayloadServer<ServedBody>>,
    care_map_folder: &std::path::Path,
    host: Arc<dyn Host>,
    expected_file_hash: Sha256Digest,
) -> (OpenPayload, mpsc::Receiver<Heard>) {
    let (sent, heard) = mpsc::channel();
    let work_runtime = runtime.handle().clone();
    let server = Arc::clone(server);
    let care_map_folder = care_map_folder.to_path_buf();
    let payload = open_payload_with_task(runtime.handle().clone(), move |ends| async move {
        let work = RemoteUrlWork {
            runtime: work_runtime,
            server,
            care_map_folder,
            device: "panther".to_owned(),
            listener: Arc::new(RecordingListener(sent)),
        };
        work.run(
            REMOTE_URL.to_owned(),
            Ok(HostSelection::Host(host)),
            expected_file_hash,
            None,
            ends,
        )
        .await;
    });
    (payload, heard)
}

async fn fetch_from_payload_server(
    location: &PayloadLocation,
    range: Option<&str>,
) -> (StatusCode, Vec<u8>) {
    let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build_http();
    let mut builder = Request::builder()
        .uri(&location.url)
        .header(AUTHORIZATION, location.token.authorization());
    if let Some(range) = range {
        builder = builder.header(RANGE, range);
    }
    let response = client
        .request(builder.body(Empty::new()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

fn wait_for_ready(heard: &mpsc::Receiver<Heard>) -> PayloadLocation {
    loop {
        match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
            Heard::Ready(location) => return location,
            Heard::Progress(_) | Heard::Retrying(_) => {}
            Heard::Failed(problem) => panic!("expected Ready, got Failed({problem:?})"),
        }
    }
}

#[test]
fn streams_exact_payload_slice_and_ranges_and_writes_care_map_on_applied() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data: Vec<u8> = (0_u32..4096)
        .map(|index| u8::try_from(index % 251).unwrap())
        .collect();
    let (zip_bytes, file_hash, metadata_hash) = build_ota_zip(&payload_data, Some(CARE_MAP));
    let host: Arc<dyn Host> = Arc::new(ScriptedRangeHost::new(zip_bytes));

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    assert_eq!(location.sha256, file_hash);
    assert_eq!(location.metadata_hash, Some(metadata_hash));
    assert_eq!(location.size, i64::try_from(payload_data.len()).unwrap());

    let (status, full) = runtime.block_on(fetch_from_payload_server(&location, None));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full, payload_data);

    let (status, slice) =
        runtime.block_on(fetch_from_payload_server(&location, Some("bytes=100-599")));
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(slice, payload_data[100..600]);

    let mut reached_full = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !reached_full && std::time::Instant::now() < deadline {
        if let Ok(Heard::Progress(progress)) = heard.recv_timeout(Duration::from_millis(50))
            && progress.downloaded == u64::try_from(payload_data.len()).unwrap()
            && progress.total == u64::try_from(payload_data.len()).unwrap()
        {
            reached_full = true;
        }
    }
    assert!(reached_full, "expected full download progress report");

    open.applied().unwrap();
    assert_eq!(read_care_map_in(&care_map_folder).unwrap(), CARE_MAP);
}

#[test]
fn retries_mid_stream_drop_from_exact_offset_and_reports_retry() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data: Vec<u8> = (0_u32..2048)
        .map(|index| u8::try_from((index * 7) % 256).unwrap())
        .collect();
    let (zip_bytes, file_hash, _) = build_ota_zip(&payload_data, None);
    let mut scripted = ScriptedRangeHost::new(zip_bytes);
    scripted.drop_once_after_bytes = Some(777);
    let faults_armed = Arc::clone(&scripted.faults_armed);
    let host: Arc<dyn Host> = Arc::new(scripted);

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    faults_armed.store(true, Ordering::SeqCst);

    let (status, received) = runtime.block_on(fetch_from_payload_server(&location, None));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(received, payload_data);

    let mut saw_retry = false;
    while let Ok(event) = heard.try_recv() {
        if matches!(event, Heard::Retrying(1)) {
            saw_retry = true;
        }
    }
    assert!(saw_retry, "expected on_retrying after mid-stream drop");
    open.close();
}

#[test]
fn detects_changed_etag_during_streaming_and_fails_session() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data = vec![0x42_u8; 512];
    let (zip_bytes, file_hash, _) = build_ota_zip(&payload_data, None);
    let scripted = ScriptedRangeHost::new(zip_bytes);
    let etag = Arc::clone(&scripted.etag);
    let host: Arc<dyn Host> = Arc::new(scripted);

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);

    *etag.lock().unwrap() = Some("\"v2\"".to_owned());

    let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build_http();
    let request = Request::builder()
        .uri(&location.url)
        .header(AUTHORIZATION, location.token.authorization())
        .body(Empty::new())
        .unwrap();
    let response = runtime.block_on(client.request(request)).unwrap();
    let body_result = runtime.block_on(response.into_body().collect());
    assert!(body_result.is_err());

    let failed = loop {
        match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
            Heard::Failed(problem) => break problem,
            Heard::Progress(_) | Heard::Retrying(_) | Heard::Ready(_) => {}
        }
    };
    assert!(matches!(
        failed,
        Problem::HostDiffers(HostFault {
            ref address,
            answer: HostAnswer::OtherBytes,
        }) if address.to_string() == "https://ota.example.com"
    ));
    open.close();
}

#[test]
fn streams_shorter_206_chunks_immediately_without_retrying() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data: Vec<u8> = (0_u32..2048)
        .map(|index| u8::try_from((index * 13) % 256).unwrap())
        .collect();
    let (zip_bytes, file_hash, _) = build_ota_zip(&payload_data, None);
    let scripted = ScriptedRangeHost::new(zip_bytes);
    *scripted.max_chunk_bytes.lock().unwrap() = Some(300);
    let faults_armed = Arc::clone(&scripted.faults_armed);
    let host: Arc<dyn Host> = Arc::new(scripted);

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    faults_armed.store(true, Ordering::SeqCst);

    let (status, received) = runtime.block_on(fetch_from_payload_server(&location, None));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(received, payload_data);

    while let Ok(event) = heard.try_recv() {
        assert!(
            !matches!(event, Heard::Retrying(_)),
            "shorter 206 chunks must not report retries, got {event:?}"
        );
    }
    open.close();
}

#[test]
fn detects_changed_total_size_and_disappeared_or_late_changed_etag_during_streaming() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data = vec![0x55_u8; 1024];
    let (zip_bytes, file_hash, _) = build_ota_zip(&payload_data, None);

    // 1. Total size in Content-Range changes during streaming.
    let scripted = ScriptedRangeHost::new(zip_bytes.clone());
    let total_override = Arc::clone(&scripted.reported_total_override);
    let host: Arc<dyn Host> = Arc::new(scripted);
    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    *total_override.lock().unwrap() = Some(u64::try_from(zip_bytes.len()).unwrap() + 64);

    let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build_http();
    let req = Request::builder()
        .uri(&location.url)
        .header(AUTHORIZATION, location.token.authorization())
        .body(Empty::new())
        .unwrap();
    let resp = runtime.block_on(client.request(req)).unwrap();
    assert!(runtime.block_on(resp.into_body().collect()).is_err());
    let failed = loop {
        match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
            Heard::Failed(problem) => break problem,
            Heard::Progress(_) | Heard::Retrying(_) | Heard::Ready(_) => {}
        }
    };
    assert!(matches!(
        failed,
        Problem::HostDiffers(HostFault {
            ref address,
            answer: HostAnswer::OtherBytes,
        }) if address.to_string() == "https://ota.example.com"
    ));
    open.close();

    // 2. ETag disappears during streaming after being present on probe.
    let scripted = ScriptedRangeHost::new(zip_bytes.clone());
    let etag = Arc::clone(&scripted.etag);
    let host: Arc<dyn Host> = Arc::new(scripted);
    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    *etag.lock().unwrap() = None;

    let req = Request::builder()
        .uri(&location.url)
        .header(AUTHORIZATION, location.token.authorization())
        .body(Empty::new())
        .unwrap();
    let resp = runtime.block_on(client.request(req)).unwrap();
    assert!(runtime.block_on(resp.into_body().collect()).is_err());
    let failed = loop {
        match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
            Heard::Failed(problem) => break problem,
            Heard::Progress(_) | Heard::Retrying(_) | Heard::Ready(_) => {}
        }
    };
    assert!(matches!(
        failed,
        Problem::HostDiffers(HostFault {
            answer: HostAnswer::OtherBytes,
            ..
        })
    ));
    open.close();

    // 3. ETag absent on probe, appears on first chunk, changes on second chunk.
    let scripted = ScriptedRangeHost::new(zip_bytes);
    *scripted.etag.lock().unwrap() = None;
    *scripted.max_chunk_bytes.lock().unwrap() = Some(256);
    {
        let mut seq = scripted.etag_sequence.lock().unwrap();
        seq.push_back(Some("\"late-1\"".to_owned()));
        seq.push_back(Some("\"late-2\"".to_owned()));
    }
    let faults_armed = Arc::clone(&scripted.faults_armed);
    let host: Arc<dyn Host> = Arc::new(scripted);
    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    faults_armed.store(true, Ordering::SeqCst);

    let req = Request::builder()
        .uri(&location.url)
        .header(AUTHORIZATION, location.token.authorization())
        .body(Empty::new())
        .unwrap();
    let resp = runtime.block_on(client.request(req)).unwrap();
    assert!(runtime.block_on(resp.into_body().collect()).is_err());
    let failed = loop {
        match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
            Heard::Failed(problem) => break problem,
            Heard::Progress(_) | Heard::Retrying(_) | Heard::Ready(_) => {}
        }
    };
    assert!(matches!(
        failed,
        Problem::HostDiffers(HostFault {
            answer: HostAnswer::OtherBytes,
            ..
        })
    ));
    open.close();
}

#[test]
fn cancels_upstream_stream_promptly_when_client_disconnects() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let payload_data = vec![0xAB_u8; 4096];
    let (zip_bytes, file_hash, _) = build_ota_zip(&payload_data, None);
    let stall = Arc::new(Notify::new());
    let mut scripted = ScriptedRangeHost::new(zip_bytes);
    scripted.stall_after_first_chunk = Some(Arc::clone(&stall));
    let faults_armed = Arc::clone(&scripted.faults_armed);
    let stream_dropped = Arc::clone(&scripted.stream_dropped);
    let host: Arc<dyn Host> = Arc::new(scripted);

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, file_hash);
    let location = wait_for_ready(&heard);
    faults_armed.store(true, Ordering::SeqCst);

    runtime.block_on(async {
        let client: Client<_, Empty<Bytes>> = Client::builder(TokioExecutor::new()).build_http();
        let request = Request::builder()
            .uri(&location.url)
            .header(AUTHORIZATION, location.token.authorization())
            .body(Empty::new())
            .unwrap();
        let mut response = client.request(request).await.unwrap();
        let first_frame = response.body_mut().frame().await.unwrap().unwrap();
        assert_eq!(first_frame.into_data().unwrap().len(), 64);
        drop(response);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while !stream_dropped.load(Ordering::SeqCst) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "upstream stream was not dropped promptly after client disconnect"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    open.close();
}

#[test]
fn rejects_open_when_remote_file_hash_changed_since_inspection() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let folder = TempDir::new().unwrap();
    let care_map_folder = folder.path().join("care-map");
    std::fs::create_dir(&care_map_folder).unwrap();
    let server = Arc::new(runtime.block_on(PayloadServer::start()).unwrap());

    let (zip_bytes, _, _) = build_ota_zip(&vec![0x11_u8; 256], None);
    let host: Arc<dyn Host> = Arc::new(ScriptedRangeHost::new(zip_bytes));
    let stale_hash = Sha256Digest::of(b"different-payload");

    let (open, heard) = open_test_remote(&runtime, &server, &care_map_folder, host, stale_hash);
    let failed = heard.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        failed,
        Heard::Failed(Problem::HostDiffers(HostFault {
            ref address,
            answer: HostAnswer::OtherBytes,
        })) if address.to_string() == "https://ota.example.com"
    ));
    open.close();
}
