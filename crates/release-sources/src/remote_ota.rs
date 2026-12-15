// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only
//! Inspection of remote A/B OTA ZIP archives over HTTPS using HTTP `Range` requests, reading only
//! the ZIP end records, central directory, local headers, and small metadata entries without
//! downloading `payload.bin`.

use std::collections::BTreeMap;
use std::ops::Range;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use byte_range::ByteSpan;
use chrono::DateTime;
use futures::StreamExt;
use http::StatusCode;
use http::header::{CONTENT_RANGE, ETAG};
use sha256::Sha256Digest;
use transfer_retry::TransferFailure;
use url::Url;
use zip_records::{
    CentralHeader, DEFLATED, LOCAL_HEADER, LOCAL_HEADER_LEN, LONGEST_END_RECORDS_LEN, STORED,
    ZIP64_MARK, central_directory_start, local_data_offset, read_central_directory,
};

use crate::address::RedactedAddress;
use crate::host::{DetailedRequestFailure, Host, HostRequest, RequestFailure};
use crate::tls::{UntrustedCertificate, normalize_origin_host};
use crate::transfer::HostProblem;

/// Minimum length of a ZIP End of Central Directory record (PKWARE APPNOTE 4.3.16, checked
/// 2026-12-13).
const MIN_ZIP_BYTES: u64 = 22;

/// Technical memory guard for central directory bytes fetched over the network from an untrusted
/// archive.
const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 4 * 1024 * 1024;

/// Technical memory guard for small metadata entries (`payload_properties.txt`,
/// `META-INF/com/android/metadata`, `care_map.pb`) read into memory.
const MAX_SMALL_ENTRY_UNCOMPRESSED: u64 = 64 * 1024;
const MAX_SMALL_ENTRY_COMPRESSED: u64 = 128 * 1024;

const FLAG_ENCRYPTED: u16 = 0x0001;
const FLAG_DATA_DESCRIPTOR: u16 = 0x0008;

const ENTRY_PAYLOAD: &[u8] = b"payload.bin";
const ENTRY_PROPERTIES: &[u8] = b"payload_properties.txt";
const ENTRY_METADATA: &[u8] = b"META-INF/com/android/metadata";
const ENTRY_CARE_MAP: &[u8] = b"care_map.pb";

const PROP_FILE_HASH: &str = "FILE_HASH";
const PROP_FILE_SIZE: &str = "FILE_SIZE";
const PROP_METADATA_HASH: &str = "METADATA_HASH";
const PROP_METADATA_SIZE: &str = "METADATA_SIZE";

const META_OTA_TYPE: &str = "ota-type";
const META_OTA_TYPE_AB: &str = "AB";
const META_PRE_DEVICE: &str = "pre-device";
const META_PRE_BUILD: &str = "pre-build";
const META_POST_BUILD: &str = "post-build";
const META_POST_TIMESTAMP: &str = "post-timestamp";
const META_POST_SECURITY_PATCH: &str = "post-security-patch-level";

/// Why a remote OTA package URL or archive cannot be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteOtaInvalid {
    /// The URL is malformed or does not use `https://`.
    InvalidUrl,
    /// The server does not support HTTP byte-range requests (`206 Partial Content`).
    RangeNotSupported,
    /// The remote file is not a valid ZIP archive or its entries/metadata are malformed.
    InvalidArchive,
    /// The ZIP archive does not contain `payload.bin`.
    MissingPayload,
    /// `payload.bin` is compressed instead of `STORED`.
    PayloadCompressed,
    /// The ZIP archive does not contain `payload_properties.txt`.
    MissingProperties,
    /// The ZIP archive does not contain `META-INF/com/android/metadata`.
    MissingMetadata,
    /// `META-INF/com/android/metadata` is missing required device or build fields.
    IncompleteMetadata,
    /// The package is not an A/B OTA update (`ota-type=AB`).
    NotAbPackage,
    /// The package `pre-device` does not match the running device.
    DeviceDiffers,
    /// The remote file changed while being inspected (for example its `ETag` changed).
    PackageChanged,
}

/// Verified facts extracted from a remote A/B OTA ZIP archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteOtaPackage {
    /// Human-friendly package display name derived from the URL archive filename, build date, or
    /// host.
    pub display_name: String,
    /// Canonical host name (with `:port` when non-443) serving the package.
    pub host: String,
    /// Target device codename validated against the running build.
    pub device: String,
    /// Required base build fingerprint(s) from `pre-build` for incremental OTAs, if present.
    pub pre_build: Option<String>,
    /// Target build fingerprint from `post-build`, if present.
    pub post_build: Option<String>,
    /// Build timestamp in epoch seconds from `post-timestamp`, if present.
    pub built_at_seconds: Option<i64>,
    /// Security patch level string from `post-security-patch-level`, if present.
    pub security_patch: Option<String>,
    /// Total byte size of the remote ZIP archive observed during inspection.
    pub archive_size: u64,
    /// Byte offset of `payload.bin` inside the remote ZIP archive.
    pub payload_offset: u64,
    /// Exact byte size of `payload.bin`.
    pub payload_size: u64,
    /// SHA-256 digest of `payload.bin` from `payload_properties.txt`.
    pub file_hash: Sha256Digest,
    /// SHA-256 digest of the payload metadata from `payload_properties.txt`.
    pub metadata_hash: Sha256Digest,
    /// Byte size of the payload metadata from `payload_properties.txt`.
    pub metadata_size: u64,
    /// Optional `care_map.pb` contents from the archive.
    pub care_map: Option<Vec<u8>>,
    /// Optional HTTP `ETag` observed during inspection.
    pub etag: Option<String>,
}

/// Outcome of inspecting a remote OTA ZIP URL.
#[derive(Debug)]
pub enum RemoteOtaInspection {
    /// The remote archive is a valid A/B OTA ZIP compatible with the running device.
    Ready(Box<RemoteOtaPackage>),
    /// The origin server presented a TLS certificate not trusted by the platform trust store.
    UntrustedCertificate {
        /// The host that presented the untrusted certificate.
        host: String,
        /// The TCP port of the origin that presented the untrusted certificate.
        port: u16,
        /// Details of the untrusted certificate.
        certificate: Box<UntrustedCertificate>,
    },
    /// The URL or remote package is invalid or incompatible.
    Invalid(RemoteOtaInvalid),
    /// A network or HTTP problem prevented inspecting the URL.
    Problem(HostProblem),
}

enum InspectStop {
    UntrustedCertificate {
        host: String,
        port: u16,
        certificate: Box<UntrustedCertificate>,
    },
    Invalid(RemoteOtaInvalid),
    Problem(HostProblem),
}

struct RemoteReader<'a> {
    host: &'a dyn Host,
    url: Url,
    origin_host: String,
    origin_port: u16,
    total_size: Option<u64>,
    etag: Option<String>,
}

struct ProbeResult {
    total_size: u64,
    etag: Option<String>,
}

struct TargetEntries<'a> {
    payload: CentralHeader<'a>,
    properties: CentralHeader<'a>,
    metadata: CentralHeader<'a>,
    care_map: Option<CentralHeader<'a>>,
}

struct ParsedProperties {
    file_hash: Sha256Digest,
    metadata_hash: Sha256Digest,
    metadata_size: u64,
}

struct ParsedMetadata {
    pre_build: Option<String>,
    post_build: Option<String>,
    built_at_seconds: Option<i64>,
    security_patch: Option<String>,
}

/// Parses and validates `raw_url` as an `https://` URL with a host.
///
/// # Errors
///
/// Fails with [`RemoteOtaInvalid::InvalidUrl`] when `raw_url` is malformed, lacks a host, or uses
/// a scheme other than `https`.
pub fn parse_https_url(raw_url: &str) -> Result<Url, RemoteOtaInvalid> {
    let url = Url::parse(raw_url.trim()).map_err(|_| RemoteOtaInvalid::InvalidUrl)?;
    if url.scheme() != "https" || url.host_str().is_none() || url.port_or_known_default().is_none()
    {
        return Err(RemoteOtaInvalid::InvalidUrl);
    }
    Ok(url)
}

/// Inspects a remote OTA ZIP archive at `raw_url` using HTTP `Range` requests via `host` and
/// validates its `pre-device` metadata against `running_device`.
pub async fn inspect_remote_ota_zip(
    host: &dyn Host,
    raw_url: &str,
    running_device: &str,
) -> RemoteOtaInspection {
    let url = match parse_https_url(raw_url) {
        Ok(url) => url,
        Err(reason) => return RemoteOtaInspection::Invalid(reason),
    };
    let origin_host = normalize_origin_host(url.host_str().unwrap_or_default());
    let origin_port = url.port_or_known_default().unwrap_or(443);
    let mut reader = RemoteReader {
        host,
        url,
        origin_host,
        origin_port,
        total_size: None,
        etag: None,
    };
    match inspect_with_reader(&mut reader, running_device).await {
        Ok(package) => RemoteOtaInspection::Ready(Box::new(package)),
        Err(InspectStop::UntrustedCertificate {
            host,
            port,
            certificate,
        }) => RemoteOtaInspection::UntrustedCertificate {
            host,
            port,
            certificate,
        },
        Err(InspectStop::Invalid(reason)) => RemoteOtaInspection::Invalid(reason),
        Err(InspectStop::Problem(problem)) => RemoteOtaInspection::Problem(problem),
    }
}

async fn inspect_with_reader(
    reader: &mut RemoteReader<'_>,
    running_device: &str,
) -> Result<RemoteOtaPackage, InspectStop> {
    let probe = reader.probe().await?;
    reader.total_size = Some(probe.total_size);
    reader.etag = probe.etag;

    let (cd_buf, cd_buf_start, cd_start) =
        fetch_central_directory_tail(reader, probe.total_size).await?;
    let directory = read_central_directory(&cd_buf, cd_buf_start)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let targets = locate_target_entries(&directory.entries)?;

    let payload_size = targets.payload.uncompressed_size;
    if targets.payload.method != STORED {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::PayloadCompressed));
    }
    if payload_size == 0 || targets.payload.compressed_size != payload_size {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let payload_offset = resolve_local_data_offset(reader, &targets.payload, cd_start).await?;

    let properties_bytes = read_small_entry(reader, &targets.properties, cd_start).await?;
    let properties_text = std::str::from_utf8(&properties_bytes)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let properties = parse_payload_properties(properties_text, payload_size)?;

    let metadata_bytes = read_small_entry(reader, &targets.metadata, cd_start).await?;
    let metadata_text = std::str::from_utf8(&metadata_bytes)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let metadata = parse_ota_metadata(metadata_text, running_device)?;

    let care_map = match &targets.care_map {
        Some(entry) => Some(read_small_entry(reader, entry, cd_start).await?),
        None => None,
    };

    let display_host = format_display_host(&reader.origin_host, reader.origin_port);
    let display_name = derive_display_name(
        &reader.url,
        running_device,
        metadata.built_at_seconds,
        &display_host,
    );
    Ok(RemoteOtaPackage {
        display_name,
        host: display_host,
        device: running_device.to_owned(),
        pre_build: metadata.pre_build,
        post_build: metadata.post_build,
        built_at_seconds: metadata.built_at_seconds,
        security_patch: metadata.security_patch,
        archive_size: probe.total_size,
        payload_offset,
        payload_size,
        file_hash: properties.file_hash,
        metadata_hash: properties.metadata_hash,
        metadata_size: properties.metadata_size,
        care_map,
        etag: reader.etag.clone(),
    })
}

impl RemoteReader<'_> {
    async fn probe(&self) -> Result<ProbeResult, InspectStop> {
        let response = self.send_range(0..1).await?;
        let (span, total) = response
            .headers
            .get(CONTENT_RANGE)
            .and_then(ByteSpan::parse_content_range_with_length)
            .ok_or(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported))?;
        let Some(total_size) = total else {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported));
        };
        if span.range() != (0..1) {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported));
        }
        if total_size < MIN_ZIP_BYTES {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
        let etag = extract_etag(&response.headers);
        let _one_byte = read_exact_body(&self.url, response.body, 1).await?;
        Ok(ProbeResult { total_size, etag })
    }

    async fn fetch_range(&mut self, range: Range<u64>) -> Result<Vec<u8>, InspectStop> {
        let expected_len = range.end.saturating_sub(range.start);
        if expected_len == 0 {
            return Ok(Vec::new());
        }
        let response = self.send_range(range.clone()).await?;
        let (span, total) = response
            .headers
            .get(CONTENT_RANGE)
            .and_then(ByteSpan::parse_content_range_with_length)
            .ok_or(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported))?;
        if span.range() != range {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported));
        }
        if let Some(expected_total) = self.total_size
            && total != Some(expected_total)
        {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::PackageChanged));
        }
        let actual_etag = extract_etag(&response.headers);
        match (&self.etag, actual_etag) {
            (Some(expected), Some(actual)) if actual == *expected => {}
            (Some(_), _) => {
                return Err(InspectStop::Invalid(RemoteOtaInvalid::PackageChanged));
            }
            (None, Some(appeared)) => {
                self.etag = Some(appeared);
            }
            (None, None) => {}
        }
        read_exact_body(&self.url, response.body, expected_len).await
    }

    async fn send_range(&self, range: Range<u64>) -> Result<crate::HostResponse, InspectStop> {
        let response = self
            .host
            .get_detailed(HostRequest {
                range: Some(range),
                ..HostRequest::remote_file(&self.url)
            })
            .await
            .map_err(|failure| self.map_request_failure(failure))?;
        match response.status {
            StatusCode::PARTIAL_CONTENT => Ok(response),
            StatusCode::OK => Err(InspectStop::Invalid(RemoteOtaInvalid::RangeNotSupported)),
            status => Err(InspectStop::Problem(HostProblem::origin_only(
                &self.url,
                TransferFailure::of_response(status, &response.headers),
            ))),
        }
    }

    fn map_request_failure(&self, failure: DetailedRequestFailure) -> InspectStop {
        match failure {
            DetailedRequestFailure::UntrustedCertificate {
                host,
                port,
                certificate,
            } if host == self.origin_host && port == self.origin_port => {
                InspectStop::UntrustedCertificate {
                    host,
                    port,
                    certificate,
                }
            }
            DetailedRequestFailure::UntrustedCertificate { .. } => {
                log::warn!(
                    "refusing untrusted certificate from redirect target of {}",
                    RedactedAddress::origin_of(&self.url)
                );
                InspectStop::Problem(HostProblem::origin_only(
                    &self.url,
                    TransferFailure::ClientRefused,
                ))
            }
            DetailedRequestFailure::Request(RequestFailure::Transfer(transfer)) => {
                InspectStop::Problem(HostProblem::origin_only(&self.url, transfer))
            }
            DetailedRequestFailure::Request(RequestFailure::HostNotAllowed(_)) => {
                InspectStop::Problem(HostProblem::origin_only(
                    &self.url,
                    TransferFailure::ClientRefused,
                ))
            }
        }
    }
}

async fn read_exact_body(
    url: &Url,
    mut body: futures::stream::BoxStream<'static, Result<bytes::Bytes, TransferFailure>>,
    expected_len: u64,
) -> Result<Vec<u8>, InspectStop> {
    let expected_usize = usize::try_from(expected_len)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let mut out = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk
            .map_err(|failure| InspectStop::Problem(HostProblem::origin_only(url, failure)))?;
        if out.len().saturating_add(chunk.len()) > expected_usize {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
        out.extend_from_slice(&chunk);
    }
    if out.len() != expected_usize {
        return Err(InspectStop::Problem(HostProblem::origin_only(
            url,
            TransferFailure::Connection,
        )));
    }
    Ok(out)
}

async fn fetch_central_directory_tail(
    reader: &mut RemoteReader<'_>,
    total_size: u64,
) -> Result<(Vec<u8>, u64, u64), InspectStop> {
    let max_tail = u64::try_from(LONGEST_END_RECORDS_LEN).unwrap_or(u64::MAX);
    let tail_len = total_size.min(max_tail);
    let tail_start = total_size - tail_len;
    let tail = reader.fetch_range(tail_start..total_size).await?;

    let cd_start = central_directory_start(&tail, tail_start)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    if cd_start >= total_size {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let cd_span = total_size - cd_start;
    if cd_span > MAX_CENTRAL_DIRECTORY_BYTES.saturating_add(max_tail) {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    if cd_start >= tail_start {
        return Ok((tail, tail_start, cd_start));
    }
    if tail_start - cd_start > MAX_CENTRAL_DIRECTORY_BYTES {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let mut full = reader.fetch_range(cd_start..tail_start).await?;
    full.extend_from_slice(&tail);
    Ok((full, cd_start, cd_start))
}

fn locate_target_entries<'a>(
    entries: &[zip_records::DirectoryEntry<'a>],
) -> Result<TargetEntries<'a>, InspectStop> {
    let mut payload = None;
    let mut properties = None;
    let mut metadata = None;
    let mut care_map = None;
    for entry in entries {
        let header = entry
            .header()
            .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
        let slot = match header.name {
            ENTRY_PAYLOAD => &mut payload,
            ENTRY_PROPERTIES => &mut properties,
            ENTRY_METADATA => &mut metadata,
            ENTRY_CARE_MAP => &mut care_map,
            _ => continue,
        };
        if (header.flags & FLAG_ENCRYPTED) != 0 || slot.is_some() {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
        *slot = Some(header);
    }
    Ok(TargetEntries {
        payload: payload.ok_or(InspectStop::Invalid(RemoteOtaInvalid::MissingPayload))?,
        properties: properties.ok_or(InspectStop::Invalid(RemoteOtaInvalid::MissingProperties))?,
        metadata: metadata.ok_or(InspectStop::Invalid(RemoteOtaInvalid::MissingMetadata))?,
        care_map,
    })
}

async fn resolve_local_data_offset(
    reader: &mut RemoteReader<'_>,
    header: &CentralHeader<'_>,
    cd_start: u64,
) -> Result<u64, InspectStop> {
    let fixed_len = u64::try_from(LOCAL_HEADER_LEN)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let name_len = u64::from(header.name_len);
    let probe_end = header
        .local_offset
        .checked_add(fixed_len)
        .and_then(|offset| offset.checked_add(name_len))
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    if probe_end > cd_start {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let local = reader.fetch_range(header.local_offset..probe_end).await?;
    validate_local_header(&local, header)?;
    let relative_data = local_data_offset(&local)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let relative_data = u64::try_from(relative_data)
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let data_offset = header
        .local_offset
        .checked_add(relative_data)
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let data_end = data_offset
        .checked_add(header.compressed_size)
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    if data_end > cd_start {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    Ok(data_offset)
}

fn validate_local_header(local: &[u8], header: &CentralHeader<'_>) -> Result<(), InspectStop> {
    if local.len() < LOCAL_HEADER_LEN || local[0..4] != LOCAL_HEADER.to_le_bytes() {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let local_flags = u16::from_le_bytes([local[6], local[7]]);
    if (local_flags & FLAG_ENCRYPTED) != 0 {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let local_method = u16::from_le_bytes([local[8], local[9]]);
    if local_method != header.method {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    if (local_flags & FLAG_DATA_DESCRIPTOR) == 0 {
        let local_compressed = u32::from_le_bytes([local[18], local[19], local[20], local[21]]);
        let local_uncompressed = u32::from_le_bytes([local[22], local[23], local[24], local[25]]);
        if (local_compressed != ZIP64_MARK && u64::from(local_compressed) != header.compressed_size)
            || (local_uncompressed != ZIP64_MARK
                && u64::from(local_uncompressed) != header.uncompressed_size)
        {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
    }
    let local_name_len = u16::from_le_bytes([local[26], local[27]]);
    if local_name_len != header.name_len {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    let name_end = LOCAL_HEADER_LEN + usize::from(local_name_len);
    if local.get(LOCAL_HEADER_LEN..name_end) != Some(header.name) {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    Ok(())
}

async fn read_small_entry(
    reader: &mut RemoteReader<'_>,
    header: &CentralHeader<'_>,
    cd_start: u64,
) -> Result<Vec<u8>, InspectStop> {
    if header.uncompressed_size > MAX_SMALL_ENTRY_UNCOMPRESSED
        || header.compressed_size > MAX_SMALL_ENTRY_COMPRESSED
    {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    match header.method {
        STORED if header.compressed_size != header.uncompressed_size => {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
        STORED | DEFLATED => {}
        _ => return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive)),
    }
    let data_offset = resolve_local_data_offset(reader, header, cd_start).await?;
    let raw = reader
        .fetch_range(data_offset..data_offset + header.compressed_size)
        .await?;
    let contents = header
        .entry(&raw)
        .contents()
        .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    Ok(contents.as_bytes().to_vec())
}

fn parse_payload_properties(
    text: &str,
    expected_payload_size: u64,
) -> Result<ParsedProperties, InspectStop> {
    let mut map = BTreeMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        };
        if !matches!(
            key,
            PROP_FILE_HASH | PROP_FILE_SIZE | PROP_METADATA_HASH | PROP_METADATA_SIZE
        ) || map.insert(key, value).is_some()
        {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
    }
    let file_hash = map
        .get(PROP_FILE_HASH)
        .copied()
        .and_then(parse_sha256_base64)
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let file_size = map
        .get(PROP_FILE_SIZE)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let metadata_hash = map
        .get(PROP_METADATA_HASH)
        .copied()
        .and_then(parse_sha256_base64)
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    let metadata_size = map
        .get(PROP_METADATA_SIZE)
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?;
    if file_size != expected_payload_size || metadata_size == 0 || metadata_size > file_size {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
    }
    Ok(ParsedProperties {
        file_hash,
        metadata_hash,
        metadata_size,
    })
}

fn parse_sha256_base64(text: &str) -> Option<Sha256Digest> {
    let decoded = STANDARD.decode(text).ok()?;
    let bytes: [u8; 32] = decoded.try_into().ok()?;
    if STANDARD.encode(bytes) != text {
        return None;
    }
    Some(Sha256Digest::from(bytes))
}

fn parse_ota_metadata(text: &str, running_device: &str) -> Result<ParsedMetadata, InspectStop> {
    let mut props = BTreeMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        };
        if key.is_empty() || props.insert(key, value).is_some() {
            return Err(InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive));
        }
    }
    if props.get(META_OTA_TYPE).copied() != Some(META_OTA_TYPE_AB) {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::NotAbPackage));
    }
    let pre_device = props
        .get(META_PRE_DEVICE)
        .copied()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(InspectStop::Invalid(RemoteOtaInvalid::IncompleteMetadata))?;
    if !pre_device
        .split(['|', ','])
        .any(|device| device.trim() == running_device)
    {
        return Err(InspectStop::Invalid(RemoteOtaInvalid::DeviceDiffers));
    }
    let pre_build = non_blank_prop(&props, META_PRE_BUILD);
    let post_build = non_blank_prop(&props, META_POST_BUILD);
    let built_at_seconds = match props.get(META_POST_TIMESTAMP).copied() {
        Some(raw) => Some(
            raw.trim()
                .parse::<i64>()
                .map_err(|_| InspectStop::Invalid(RemoteOtaInvalid::InvalidArchive))?,
        ),
        None => None,
    };
    let security_patch = non_blank_prop(&props, META_POST_SECURITY_PATCH);
    Ok(ParsedMetadata {
        pre_build,
        post_build,
        built_at_seconds,
        security_patch,
    })
}

fn non_blank_prop(props: &BTreeMap<&str, &str>, key: &str) -> Option<String> {
    props
        .get(key)
        .copied()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn extract_etag(headers: &http::HeaderMap) -> Option<String> {
    headers
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn format_display_host(host: &str, port: u16) -> String {
    let bracketed = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    if port == 443 {
        bracketed
    } else {
        format!("{bracketed}:{port}")
    }
}

fn derive_display_name(
    url: &Url,
    device: &str,
    built_at_seconds: Option<i64>,
    display_host: &str,
) -> String {
    if let Some(filename) = url_zip_filename(url) {
        return filename;
    }
    if let Some(seconds) = built_at_seconds
        && let Some(built_at) = DateTime::from_timestamp(seconds, 0)
    {
        return format!("{device} ({})", built_at.format("%Y-%m-%d"));
    }
    display_host.to_owned()
}

fn url_zip_filename(url: &Url) -> Option<String> {
    let raw_segment = url
        .path_segments()?
        .rev()
        .find(|segment| !segment.is_empty())?;
    let decoded = percent_decode_utf8(raw_segment)?;
    let leaf = decoded.rsplit(['/', '\\']).next()?.trim();
    let stem = strip_zip_suffix(leaf)?.trim();
    if stem.is_empty() || stem.chars().any(is_disallowed_display_char) {
        return None;
    }
    Some(stem.to_owned())
}

fn is_disallowed_display_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
        )
}

fn strip_zip_suffix(name: &str) -> Option<&str> {
    let suffix_start = name.len().checked_sub(4)?;
    if name.is_char_boundary(suffix_start) && name[suffix_start..].eq_ignore_ascii_case(".zip") {
        Some(&name[..suffix_start])
    } else {
        None
    }
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
#[path = "remote_ota/tests.rs"]
mod tests;
