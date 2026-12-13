// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use byte_range::ByteSpan;
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt, stream};
use http::header::{CONTENT_RANGE, ETAG, RETRY_AFTER};
use http::{HeaderMap, HeaderValue, StatusCode};
use openssl::asn1::Asn1Time;
use openssl::bn::BigNum;
use openssl::ec::{EcGroup, EcKey};
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkey::{PKey, Private};
use openssl::x509::extension::SubjectAlternativeName;
use openssl::x509::{X509, X509NameBuilder};
use release::{
    BuiltImage, ChunkOperation, ChunkOperationKind, Content, FormatVersion, GitRepository, Image,
    PackageFacts, PartitionName, Release, ReleaseParts, Source, SourceBlob, SourceIndex,
    WrittenImage,
};
use sha256::Sha256Digest;
use transfer_retry::TransferFailure;
use update_core::test_pieces::build_piece;
use update_core::{FetchFailure, PieceSink, PieceSource, RetryReport, fake_build};
use url::Url;

use crate::{Difference, Host, HostProblem, HostRequest, HostResponse, RequestFailure};

const CHUNK: usize = 1000;

#[derive(Clone, Default)]
pub(crate) struct HostedFile {
    pub(crate) bytes: Vec<u8>,
    pub(crate) entity_tag: Option<&'static str>,
    pub(crate) unavailable: u32,
    pub(crate) ignores_range: bool,
    pub(crate) breaks_after: Option<usize>,
}

impl HostedFile {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub(crate) struct MemoryHost {
    files: Mutex<BTreeMap<String, HostedFile>>,
    requests: Mutex<Vec<String>>,
}

impl MemoryHost {
    pub(crate) fn with<A: AsRef<str>>(
        files: impl IntoIterator<Item = (A, HostedFile)>,
    ) -> Arc<Self> {
        Arc::new(Self {
            files: Mutex::new(
                files
                    .into_iter()
                    .map(|(address, file)| (Url::parse(address.as_ref()).unwrap().into(), file))
                    .collect(),
            ),
            requests: Mutex::default(),
        })
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    fn answer(&self, request: &HostRequest<'_>) -> HostResponse {
        self.requests
            .lock()
            .unwrap()
            .push(request.address.to_string());
        let mut files = self.files.lock().unwrap();
        let Some(file) = files.get_mut(request.address.as_str()) else {
            return build_empty_response(StatusCode::NOT_FOUND);
        };
        if file.unavailable > 0 {
            file.unavailable -= 1;
            let mut response = build_empty_response(StatusCode::SERVICE_UNAVAILABLE);
            let _no_earlier = response
                .headers
                .insert(RETRY_AFTER, HeaderValue::from_static("0"));
            return response;
        }
        if file.entity_tag.is_some() && request.entity_tag == file.entity_tag {
            return build_empty_response(StatusCode::NOT_MODIFIED);
        }
        let len = byte_io::to_len(file.bytes.len());
        let (status, content_range, sent) = match request.range.clone() {
            Some(range) if !file.ignores_range => {
                if range.start >= len {
                    return build_empty_response(StatusCode::RANGE_NOT_SATISFIABLE);
                }
                let end = range.end.min(len);
                let at = |offset| byte_io::clamp_len(offset, usize::MAX);
                (
                    StatusCode::PARTIAL_CONTENT,
                    Some(
                        ByteSpan::of(&(range.start..end))
                            .unwrap()
                            .build_content_range_field(len),
                    ),
                    file.bytes[at(range.start)..at(end)].to_vec(),
                )
            }
            _ => (StatusCode::OK, None, file.bytes.clone()),
        };
        let mut chunks: Vec<Result<Bytes, TransferFailure>> = sent
            .chunks(CHUNK)
            .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
            .collect();
        if let Some(after) = file.breaks_after.take() {
            chunks = sent[..after.min(sent.len())]
                .chunks(CHUNK)
                .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
                .chain([Err(TransferFailure::Connection)])
                .collect();
        }
        let mut headers = HeaderMap::new();
        if let Some(content_range) = content_range {
            let _no_earlier = headers.insert(CONTENT_RANGE, content_range);
        }
        if let Some(tag) = file.entity_tag {
            let _no_earlier = headers.insert(ETAG, HeaderValue::from_static(tag));
        }
        HostResponse {
            status,
            headers,
            body: stream::iter(chunks).boxed(),
        }
    }
}

pub(crate) fn build_empty_response(status: StatusCode) -> HostResponse {
    HostResponse {
        status,
        headers: HeaderMap::new(),
        body: stream::empty().boxed(),
    }
}

impl Host for MemoryHost {
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        let response = self.answer(&request);
        async move { Ok(response) }.boxed()
    }
}

#[derive(Default)]
pub(crate) struct CountedRetries(Mutex<Vec<u32>>);

impl CountedRetries {
    pub(crate) fn tries(&self) -> Vec<u32> {
        self.0.lock().unwrap().clone()
    }
}

impl RetryReport<HostProblem> for CountedRetries {
    fn report_failed_try(&self, _problem: &HostProblem, failed_tries: u32) {
        self.0.lock().unwrap().push(failed_tries);
    }
}

pub(crate) async fn fetch_piece(
    source: &dyn PieceSource<HostProblem, Difference>,
    file: &[u8],
    received_before: usize,
) -> Result<Vec<u8>, FetchFailure<HostProblem, Difference>> {
    let piece = build_piece(file);
    let (sink, mut written) = PieceSink::for_tests(byte_io::to_len(received_before));
    let retries = CountedRetries::default();
    let collected = async {
        let mut bytes = file[..received_before].to_vec();
        while let Some(chunk) = written.recv().await {
            bytes.extend_from_slice(&chunk);
        }
        bytes
    };
    let (fetch, bytes) = futures::join!(source.fetch(&piece, sink, &retries), collected);
    fetch.map(|()| bytes)
}

pub(crate) fn build_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 251).unwrap() ^ seed)
        .collect()
}

pub(crate) const GIT_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

pub(crate) struct TestRelease {
    pub(crate) release: Release,
    pub(crate) boot: Vec<u8>,
    pub(crate) dtbo: Vec<u8>,
    pub(crate) free_bytes: Vec<u8>,
    pub(crate) small_file: Vec<u8>,
    pub(crate) lfs_file: Vec<u8>,
}

pub(crate) fn build_test_release() -> TestRelease {
    let boot = build_bytes(3000, 11);
    let dtbo = build_bytes(4000, 12);
    let free_bytes = build_bytes(2000, 13);
    let small_file = build_bytes(40, 14);
    let lfs_file = build_bytes(5000, 15);
    let blob = |path: &str, file: &[u8]| SourceBlob {
        source: SourceIndex(0),
        path: path.parse().unwrap(),
        sha256: Sha256Digest::of(file),
        size: byte_io::to_len(file.len()),
    };
    let unfree_files = [("lib/small.so", &small_file), ("lib/large.so", &lfs_file)]
        .into_iter()
        .map(|(path, file)| {
            let content = Content::Fetched {
                blob: blob(path, file),
                edit: None,
            };
            (path.parse().unwrap(), content)
        })
        .collect();
    let images = [
        (
            "boot",
            Image::Shipped {
                sha256: Sha256Digest::of(&boot),
                size: byte_io::to_len(boot.len()),
            },
        ),
        (
            "dtbo",
            Image::Fetched {
                blob: blob("images/dtbo.img", &dtbo),
            },
        ),
        (
            "vendor",
            Image::Built(BuiltImage {
                size: 8192,
                sha256: Sha256Digest::of(b"vendor"),
                free_bytes: WrittenImage {
                    sha256: Sha256Digest::of(&free_bytes),
                    size: byte_io::to_len(free_bytes.len()),
                },
                unfree_files,
            }),
        ),
    ]
    .into_iter()
    .map(|(name, image)| (name.parse().unwrap(), image))
    .collect();
    let sources = vec![Source::Git(GitRepository {
        repository: "maker/vendor".parse().unwrap(),
        commit: GIT_COMMIT.parse().unwrap(),
    })];
    TestRelease {
        release: build_release_with(sources, images),
        boot,
        dtbo,
        free_bytes,
        small_file,
        lfs_file,
    }
}

pub(crate) fn build_release_with(
    sources: Vec<Source>,
    images: BTreeMap<PartitionName, Image>,
) -> Release {
    let partitions = images
        .iter()
        .map(|(partition, image)| {
            let operation = ChunkOperation {
                kind: ChunkOperationKind::Replace,
                size: image.size(),
                sha256: image.sha256(),
            };
            (partition.clone(), vec![operation])
        })
        .collect();
    let facts = PackageFacts {
        care_map: None,
        partition_builds: BTreeMap::new(),
        ..fake_build::build_package_facts()
    };
    Release::new(ReleaseParts {
        format: FormatVersion::V2,
        device: fake_build::DEVICE.parse().unwrap(),
        build: "build1".parse().unwrap(),
        requirements: Vec::new(),
        sources,
        images,
        install: Vec::new(),
        package: fake_build::build_package(facts, partitions, None),
    })
    .unwrap()
}

pub(crate) fn build_self_signed_certificate(name: &str) -> (PKey<Private>, X509) {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let key = PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap();
    let mut subject = X509NameBuilder::new().unwrap();
    subject.append_entry_by_nid(Nid::COMMONNAME, name).unwrap();
    let subject = subject.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_version(2).unwrap();
    let serial = BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap();
    certificate.set_serial_number(&serial).unwrap();
    certificate.set_subject_name(&subject).unwrap();
    certificate.set_issuer_name(&subject).unwrap();
    certificate.set_pubkey(&key).unwrap();
    certificate
        .set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    certificate
        .set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    let alternative_name = SubjectAlternativeName::new()
        .dns(name)
        .build(&certificate.x509v3_context(None, None))
        .unwrap();
    certificate.append_extension(alternative_name).unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    (key, certificate.build())
}
