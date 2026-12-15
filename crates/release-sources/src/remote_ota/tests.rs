// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use byte_range::{ByteSpan, RequestedRange};
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::{FutureExt, stream};
use http::header::{CONTENT_RANGE, ETAG};
use http::{HeaderMap, HeaderValue, StatusCode};
use sha256::Sha256Digest;
use transfer_retry::TransferFailure;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::*;
use crate::HostResponse;

#[derive(Clone, Copy)]
enum EtagBehavior {
    Static(&'static str),
    ChangeAfterProbe,
    DropAfterProbe,
    AppearThenChange,
    None,
}

struct RangeArchiveHost {
    bytes: Arc<Vec<u8>>,
    etag: EtagBehavior,
    ignore_range: bool,
    change_total_after_probe: bool,
    requests: Arc<Mutex<usize>>,
}

impl RangeArchiveHost {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: Arc::new(bytes),
            etag: EtagBehavior::Static("\"v1\""),
            ignore_range: false,
            change_total_after_probe: false,
            requests: Arc::new(Mutex::new(0)),
        }
    }
}

impl Host for RangeArchiveHost {
    fn get<'a>(
        &'a self,
        request: HostRequest<'a>,
    ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
        let bytes = Arc::clone(&self.bytes);
        let etag = self.etag;
        let ignore_range = self.ignore_range;
        let change_total_after_probe = self.change_total_after_probe;
        let requests = Arc::clone(&self.requests);
        async move {
            let count = {
                let mut guard = requests.lock().unwrap();
                *guard += 1;
                *guard
            };
            let total = u64::try_from(bytes.len()).unwrap();
            let reported_total = if change_total_after_probe && count > 1 {
                total + 100
            } else {
                total
            };
            let mut headers = HeaderMap::new();
            let tag_value = match etag {
                EtagBehavior::Static(tag) => Some(tag),
                EtagBehavior::ChangeAfterProbe => Some(if count > 1 { "\"v2\"" } else { "\"v1\"" }),
                EtagBehavior::DropAfterProbe => (count == 1).then_some("\"v1\""),
                EtagBehavior::AppearThenChange => match count {
                    1 => None,
                    2 => Some("\"late-v1\""),
                    _ => Some("\"late-v2\""),
                },
                EtagBehavior::None => None,
            };
            if let Some(value) = tag_value {
                let _previous = headers.insert(ETAG, HeaderValue::from_str(value).unwrap());
            }
            if ignore_range {
                return Ok(HostResponse {
                    status: StatusCode::OK,
                    headers,
                    body: stream::once(async move { Ok(Bytes::from((*bytes).clone())) }).boxed(),
                });
            }
            let range_header = request
                .range
                .as_ref()
                .and_then(ByteSpan::of)
                .map(ByteSpan::build_range_field);
            match RequestedRange::of(range_header.as_ref(), total) {
                RequestedRange::Part(span) => {
                    let _previous = headers.insert(
                        CONTENT_RANGE,
                        span.build_content_range_field(reported_total),
                    );
                    let start = usize::try_from(span.range().start).unwrap();
                    let end = usize::try_from(span.range().end).unwrap();
                    let slice = bytes[start..end].to_vec();
                    Ok(HostResponse {
                        status: StatusCode::PARTIAL_CONTENT,
                        headers,
                        body: stream::once(async move { Ok(Bytes::from(slice)) }).boxed(),
                    })
                }
                RequestedRange::Whole => Ok(HostResponse {
                    status: StatusCode::OK,
                    headers,
                    body: stream::once(async move { Ok(Bytes::from((*bytes).clone())) }).boxed(),
                }),
                RequestedRange::Unsatisfiable => Ok(HostResponse {
                    status: StatusCode::RANGE_NOT_SATISFIABLE,
                    headers,
                    body: stream::empty().boxed(),
                }),
            }
        }
        .boxed()
    }
}

struct ZipSpec<'a> {
    payload: Option<(&'a [u8], CompressionMethod)>,
    properties: Option<(String, CompressionMethod)>,
    metadata: Option<(String, CompressionMethod)>,
    care_map: Option<(&'a [u8], CompressionMethod)>,
    force_zip64: bool,
}

impl<'a> ZipSpec<'a> {
    fn valid(payload: &'a [u8]) -> Self {
        let file_hash = STANDARD.encode(Sha256Digest::of(payload).as_bytes());
        let metadata_hash = STANDARD.encode(Sha256Digest::of(b"meta-header").as_bytes());
        let properties = format!(
            "FILE_HASH={file_hash}\nFILE_SIZE={}\nMETADATA_HASH={metadata_hash}\nMETADATA_SIZE=16\n",
            payload.len()
        );
        let metadata = "ota-type=AB\npre-device=panther|cheetah\npre-build=vendor/base/1\npost-build=vendor/new/2\npost-timestamp=1760000000\npost-security-patch-level=2026-12-05\n".to_owned();
        Self {
            payload: Some((payload, CompressionMethod::Stored)),
            properties: Some((properties, CompressionMethod::Deflated)),
            metadata: Some((metadata, CompressionMethod::Deflated)),
            care_map: Some((b"care-map-bytes", CompressionMethod::Deflated)),
            force_zip64: false,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            if let Some((data, method)) = self.payload {
                let options = SimpleFileOptions::default()
                    .compression_method(method)
                    .large_file(self.force_zip64);
                writer.start_file("payload.bin", options).unwrap();
                writer.write_all(data).unwrap();
            }
            if let Some((text, method)) = &self.properties {
                let options = SimpleFileOptions::default()
                    .compression_method(*method)
                    .large_file(self.force_zip64);
                writer
                    .start_file("payload_properties.txt", options)
                    .unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
            if let Some((text, method)) = &self.metadata {
                let options = SimpleFileOptions::default()
                    .compression_method(*method)
                    .large_file(self.force_zip64);
                writer
                    .start_file("META-INF/com/android/metadata", options)
                    .unwrap();
                writer.write_all(text.as_bytes()).unwrap();
            }
            if let Some((data, method)) = self.care_map {
                let options = SimpleFileOptions::default()
                    .compression_method(method)
                    .large_file(self.force_zip64);
                writer.start_file("care_map.pb", options).unwrap();
                writer.write_all(data).unwrap();
            }
            let _finished = writer.finish().unwrap();
        }
        cursor.into_inner()
    }
}

#[tokio::test]
async fn valid_remote_ota_zip_with_deflated_metadata_is_inspected_via_range() {
    let payload = b"synthetic-payload-bytes-0123456789";
    let zip_bytes = ZipSpec::valid(payload).build();
    let host = RangeArchiveHost::new(zip_bytes.clone());

    let result = inspect_remote_ota_zip(
        &host,
        "https://builds.example.com/d/secret-token-path/My%20Build.zip?token=secret",
        "panther",
    )
    .await;

    let RemoteOtaInspection::Ready(pkg) = result else {
        panic!("expected Ready, got {result:?}");
    };
    assert_eq!(pkg.display_name, "My Build");
    assert!(!pkg.display_name.contains("secret-token"));
    assert!(!pkg.display_name.contains("token=secret"));
    assert_eq!(pkg.host, "builds.example.com");
    assert_eq!(pkg.device, "panther");
    assert_eq!(pkg.pre_build.as_deref(), Some("vendor/base/1"));
    assert_eq!(pkg.post_build.as_deref(), Some("vendor/new/2"));
    assert_eq!(pkg.built_at_seconds, Some(1_760_000_000));
    assert_eq!(pkg.security_patch.as_deref(), Some("2026-12-05"));
    assert_eq!(pkg.archive_size, u64::try_from(zip_bytes.len()).unwrap());
    assert_eq!(pkg.payload_size, u64::try_from(payload.len()).unwrap());
    assert_eq!(pkg.file_hash, Sha256Digest::of(payload));
    assert_eq!(pkg.metadata_hash, Sha256Digest::of(b"meta-header"));
    assert_eq!(pkg.metadata_size, 16);
    assert_eq!(pkg.care_map.as_deref(), Some(b"care-map-bytes".as_slice()));
    assert_eq!(pkg.etag.as_deref(), Some("\"v1\""));

    let start = usize::try_from(pkg.payload_offset).unwrap();
    let end = start + usize::try_from(pkg.payload_size).unwrap();
    assert_eq!(&zip_bytes[start..end], payload);
}

#[tokio::test]
async fn valid_remote_ota_zip_with_stored_metadata_and_zip64_succeeds() {
    let payload = b"stored-zip64-payload-data-9876543210";
    let mut spec = ZipSpec::valid(payload);
    spec.properties.as_mut().unwrap().1 = CompressionMethod::Stored;
    spec.metadata.as_mut().unwrap().1 = CompressionMethod::Stored;
    spec.care_map = None;
    spec.force_zip64 = true;
    let zip_bytes = spec.build();
    let host = RangeArchiveHost::new(zip_bytes.clone());

    let result = inspect_remote_ota_zip(
        &host,
        "https://ota.example.com:8443/d/secret/update.ZIP",
        "cheetah",
    )
    .await;
    let RemoteOtaInspection::Ready(pkg) = result else {
        panic!("expected Ready, got {result:?}");
    };
    assert_eq!(pkg.display_name, "update");
    assert_eq!(pkg.post_build.as_deref(), Some("vendor/new/2"));
    assert_eq!(pkg.host, "ota.example.com:8443");
    assert_eq!(pkg.care_map, None);
    let start = usize::try_from(pkg.payload_offset).unwrap();
    let end = start + usize::try_from(pkg.payload_size).unwrap();
    assert_eq!(&zip_bytes[start..end], payload);
}

#[tokio::test]
async fn non_https_and_malformed_urls_are_rejected() {
    let host = RangeArchiveHost::new(Vec::new());
    for bad in [
        "http://example.com/ota.zip",
        "file:///sdcard/ota.zip",
        "not a url",
        "",
    ] {
        let result = inspect_remote_ota_zip(&host, bad, "panther").await;
        assert!(
            matches!(
                result,
                RemoteOtaInspection::Invalid(RemoteOtaInvalid::InvalidUrl)
            ),
            "expected InvalidUrl for {bad}, got {result:?}"
        );
    }
}

#[tokio::test]
async fn server_returning_200_ok_for_range_reports_range_not_supported() {
    let mut host = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    host.ignore_range = true;

    let result = inspect_remote_ota_zip(&host, "https://ota.example.com/ota.zip", "panther").await;
    assert!(matches!(
        result,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::RangeNotSupported)
    ));
}

#[tokio::test]
async fn compressed_payload_bin_is_rejected() {
    let mut spec = ZipSpec::valid(b"0123456789abcdef");
    spec.payload.as_mut().unwrap().1 = CompressionMethod::Deflated;
    let host = RangeArchiveHost::new(spec.build());

    let result = inspect_remote_ota_zip(&host, "https://ota.example.com/ota.zip", "panther").await;
    assert!(matches!(
        result,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::PayloadCompressed)
    ));
}

#[tokio::test]
async fn wrong_device_reports_device_differs() {
    let host = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());

    let result = inspect_remote_ota_zip(&host, "https://ota.example.com/ota.zip", "husky").await;
    assert!(matches!(
        result,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::DeviceDiffers)
    ));
}

#[tokio::test]
async fn missing_required_entries_report_specific_reasons() {
    let mut no_payload = ZipSpec::valid(b"0123456789abcdef");
    no_payload.payload = None;
    assert!(matches!(
        inspect_remote_ota_zip(
            &RangeArchiveHost::new(no_payload.build()),
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::MissingPayload)
    ));

    let mut no_props = ZipSpec::valid(b"0123456789abcdef");
    no_props.properties = None;
    assert!(matches!(
        inspect_remote_ota_zip(
            &RangeArchiveHost::new(no_props.build()),
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::MissingProperties)
    ));

    let mut no_meta = ZipSpec::valid(b"0123456789abcdef");
    no_meta.metadata = None;
    assert!(matches!(
        inspect_remote_ota_zip(
            &RangeArchiveHost::new(no_meta.build()),
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::MissingMetadata)
    ));
}

#[tokio::test]
async fn invalid_payload_properties_and_changed_etag_are_rejected() {
    let mut bad_props = ZipSpec::valid(b"0123456789abcdef");
    bad_props.properties.as_mut().unwrap().0 =
        "FILE_HASH=not-valid-base64\nFILE_SIZE=16\nMETADATA_HASH=abc\nMETADATA_SIZE=8\n".to_owned();
    assert!(matches!(
        inspect_remote_ota_zip(
            &RangeArchiveHost::new(bad_props.build()),
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::InvalidArchive)
    ));

    let mut changing = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    changing.etag = EtagBehavior::ChangeAfterProbe;
    assert!(matches!(
        inspect_remote_ota_zip(&changing, "https://ota.example.com/ota.zip", "panther").await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::PackageChanged)
    ));

    let mut disappearing_etag = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    disappearing_etag.etag = EtagBehavior::DropAfterProbe;
    assert!(matches!(
        inspect_remote_ota_zip(
            &disappearing_etag,
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::PackageChanged)
    ));

    let mut late_changing_etag = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    late_changing_etag.etag = EtagBehavior::AppearThenChange;
    assert!(matches!(
        inspect_remote_ota_zip(
            &late_changing_etag,
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::PackageChanged)
    ));

    let mut no_etag = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    no_etag.etag = EtagBehavior::None;
    let RemoteOtaInspection::Ready(pkg_no_etag) =
        inspect_remote_ota_zip(&no_etag, "https://ota.example.com/ota.zip", "panther").await
    else {
        panic!("expected Ready when server sends no ETag");
    };
    assert_eq!(pkg_no_etag.etag, None);

    let mut changing_total = RangeArchiveHost::new(ZipSpec::valid(b"0123456789abcdef").build());
    changing_total.change_total_after_probe = true;
    assert!(matches!(
        inspect_remote_ota_zip(
            &changing_total,
            "https://ota.example.com/ota.zip",
            "panther"
        )
        .await,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::PackageChanged)
    ));
}

#[tokio::test]
async fn display_name_uses_decoded_url_zip_filename_instead_of_post_build() {
    let fingerprint = "Vendor/panther/panther:15/AQ3A.240929.001/2604161140:user/release-keys";
    let mut spec = ZipSpec::valid(b"0123456789abcdef");
    spec.metadata.as_mut().unwrap().0 =
        format!("ota-type=AB\npre-device=panther\npost-build={fingerprint}\npost-timestamp=1760000000\n");
    let zip_bytes = spec.build();

    for (url, expected) in [
        (
            "https://builds.example.com/releases/custom_panther-17.0-20261215-105900-UNOFFICIAL.zip",
            "custom_panther-17.0-20261215-105900-UNOFFICIAL",
        ),
        (
            "https://builds.example.com/d/secret/Release%2017.0%2B2026.ZIP///?token=secret",
            "Release 17.0+2026",
        ),
        (
            "https://builds.example.com/d/secret%2FRelease%201.zip?token=secret#frag",
            "Release 1",
        ),
    ] {
        let RemoteOtaInspection::Ready(pkg) = inspect_remote_ota_zip(
            &RangeArchiveHost::new(zip_bytes.clone()),
            url,
            "panther",
        )
        .await
        else {
            panic!("expected Ready for {url}");
        };
        assert_eq!(pkg.display_name, expected, "url={url}");
        assert_ne!(pkg.display_name, fingerprint);
        assert_eq!(pkg.post_build.as_deref(), Some(fingerprint));
    }
}

#[tokio::test]
async fn display_name_falls_back_when_url_has_no_zip_filename_never_post_build() {
    let fingerprint = "Vendor/panther/panther:15/AQ3A.240929.001/2604161140:user/release-keys";
    let mut with_date = ZipSpec::valid(b"0123456789abcdef");
    with_date.metadata.as_mut().unwrap().0 =
        format!("ota-type=AB\npre-device=panther\npost-build={fingerprint}\npost-timestamp=1760000000\n");
    let dated_zip = with_date.build();

    for url in [
        "https://ota.example.com/download",
        "https://ota.example.com/",
        "https://ota.example.com/d/top-secret-token",
        "https://ota.example.com/%E2%80%8B.zip",
        "https://ota.example.com/%E2%80%AEfoo.zip",
    ] {
        let RemoteOtaInspection::Ready(pkg) = inspect_remote_ota_zip(
            &RangeArchiveHost::new(dated_zip.clone()),
            url,
            "panther",
        )
        .await
        else {
            panic!("expected Ready for {url}");
        };
        assert_eq!(pkg.display_name, "panther (2025-10-09)", "url={url}");
        assert_ne!(pkg.display_name, fingerprint);
        assert!(!pkg.display_name.contains("top-secret"));
        assert_eq!(pkg.post_build.as_deref(), Some(fingerprint));
    }

    let mut without_date = ZipSpec::valid(b"0123456789abcdef");
    without_date.metadata.as_mut().unwrap().0 =
        format!("ota-type=AB\npre-device=panther\npost-build={fingerprint}\n");
    let undated_zip = without_date.build();

    for (url, expected) in [
        ("https://ota.example.com/download", "ota.example.com"),
        ("https://ota.example.com:8443/", "ota.example.com:8443"),
        (
            "https://ota.example.com:8443/d/top-secret-token",
            "ota.example.com:8443",
        ),
        ("https://ota.example.com/.zip", "ota.example.com"),
        ("https://ota.example.com/%20.zip", "ota.example.com"),
        ("https://ota.example.com/%E2%80%8B.zip", "ota.example.com"),
        ("https://ota.example.com/%E2%80%AEfoo.zip", "ota.example.com"),
    ] {
        let RemoteOtaInspection::Ready(pkg) = inspect_remote_ota_zip(
            &RangeArchiveHost::new(undated_zip.clone()),
            url,
            "panther",
        )
        .await
        else {
            panic!("expected Ready for {url}");
        };
        assert_eq!(pkg.display_name, expected, "url={url}");
        assert_ne!(pkg.display_name, fingerprint);
        assert!(!pkg.display_name.contains("top-secret"));
        assert_eq!(pkg.post_build.as_deref(), Some(fingerprint));
    }
}

#[tokio::test]
async fn missing_pre_device_reports_incomplete_metadata() {
    let mut spec = ZipSpec::valid(b"0123456789abcdef");
    spec.metadata.as_mut().unwrap().0 = "ota-type=AB\npost-build=vendor/new/2\n".to_owned();
    let result = inspect_remote_ota_zip(
        &RangeArchiveHost::new(spec.build()),
        "https://ota.example.com/ota.zip",
        "panther",
    )
    .await;
    assert!(matches!(
        result,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::IncompleteMetadata)
    ));
}

#[tokio::test]
async fn non_ab_package_is_rejected() {
    let mut spec = ZipSpec::valid(b"0123456789abcdef");
    spec.metadata.as_mut().unwrap().0 = "ota-type=BLOCK\npre-device=panther\n".to_owned();
    let host = RangeArchiveHost::new(spec.build());

    let result = inspect_remote_ota_zip(&host, "https://ota.example.com/ota.zip", "panther").await;
    assert!(matches!(
        result,
        RemoteOtaInspection::Invalid(RemoteOtaInvalid::NotAbPackage)
    ));
}

#[tokio::test]
async fn untrusted_cert_from_different_redirect_origin_is_not_offered_for_approval() {
    struct RedirectUntrustedHost;

    impl Host for RedirectUntrustedHost {
        fn get<'a>(
            &'a self,
            _request: HostRequest<'a>,
        ) -> BoxFuture<'a, Result<HostResponse, RequestFailure>> {
            async { Err(RequestFailure::Transfer(TransferFailure::ClientRefused)) }.boxed()
        }

        fn get_detailed<'a>(
            &'a self,
            _request: HostRequest<'a>,
        ) -> BoxFuture<'a, Result<HostResponse, DetailedRequestFailure>> {
            async {
                Err(DetailedRequestFailure::UntrustedCertificate {
                    host: "other.example.com".to_owned(),
                    port: 443,
                    certificate: Box::new(UntrustedCertificate {
                        der: vec![1, 2, 3],
                        sha256: Sha256Digest::of(&[1, 2, 3]),
                        subject: "CN=other.example.com".to_owned(),
                        issuer: "CN=other.example.com".to_owned(),
                        sans: vec![],
                        not_before: "now".to_owned(),
                        not_after: "later".to_owned(),
                        is_self_signed: true,
                        verify_error: "self-signed certificate".to_owned(),
                    }),
                })
            }
            .boxed()
        }
    }

    let result = inspect_remote_ota_zip(
        &RedirectUntrustedHost,
        "https://ota.example.com/d/secret-token/ota.zip",
        "panther",
    )
    .await;
    match result {
        RemoteOtaInspection::Problem(problem) => {
            assert_eq!(problem.failure, TransferFailure::ClientRefused);
            assert_eq!(problem.address.to_string(), "https://ota.example.com");
            assert!(!problem.address.to_string().contains("secret-token"));
        }
        other => panic!("expected Problem(ClientRefused), got {other:?}"),
    }
}
